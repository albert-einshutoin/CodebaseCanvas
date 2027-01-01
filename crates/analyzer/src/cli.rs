use clap::{Arg, Command, value_parser};
use codebasecanvas_analyzer::{Severity, discovery::RepositoryRoot, pipeline::Analysis};
use std::path::PathBuf;

pub fn command() -> Command {
    let auto = Arg::new("auto").long("auto").action(clap::ArgAction::SetTrue)
        .help("Add project metadata to every matching prompt, except detected translation and proofreading requests. Default: only prompts starting with 'cbc '");
    let client = Arg::new("client")
        .long("client")
        .value_parser(["codex", "claude", "both"]);
    Command::new("codebasecanvas")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Analyze a local repository into a validated SystemGraph")
        .subcommand_required(true)
        .subcommand(Command::new("cycle-diff")
            .about("Compare a trusted --cycles graph on stdin with the current local sources")
            .arg(Arg::new("repository").default_value(".").value_parser(value_parser!(PathBuf))))
        .subcommand(Command::new("changes")
            .arg(Arg::new("cycles").long("cycles").action(clap::ArgAction::SetTrue).help("Include full reverse reachability by dependency kind"))
            .arg(Arg::new("trace").long("trace").action(clap::ArgAction::SetTrue).help("Include cross-file calls and SQL/Rails migration columns"))
            .about("Read changed files (git diff --no-renames --name-only -z HEAD) on stdin and show direct and indirect dependents")
            .arg(Arg::new("repository").default_value(".").value_parser(value_parser!(PathBuf))))
        .subcommand(Command::new("mermaid")
            .about("Print static module imports or a focused Mermaid diagram without writing files")
            .arg(Arg::new("view").long("view").value_parser(["summary","signature","routes","graph","impact","transitive","catalog","trace","direct","calls","columns","cycles","condensed","cuts","cycle-impact"]).help("Class summary, controller signature or routes, full graph neighborhood (default), direct or transitive incoming edges, TypeScript/Next.js/Rails catalog, trace for paths, direct for immediate sites, calls/columns, cycles, condensed, cuts or cycle-impact (focus: changed -> dependent)"))
            .arg(Arg::new("repository").required(true).value_parser(value_parser!(PathBuf)))
            .arg(Arg::new("focus").long("focus").value_name("SYMBOL").help("Exact name, qualified name, file:line::name or canonical ID")))
        .subcommand(Command::new("init")
            .about("Preview a project prompt hook for a trusted repository. Matching prompts add local MCP evidence to your AI client's input")
            .arg(auto.clone())
            .arg(Arg::new("repository").required(true).value_parser(value_parser!(PathBuf)))
            .arg(client.clone().required(true))
            .arg(Arg::new("write").long("write").action(clap::ArgAction::SetTrue).help("Create new project settings only. Authorizes automatic sharing of matching dependency metadata with this client")))
        .subcommand(Command::new("doctor")
            .about("Check installed project hooks against this CLI without executing client settings")
            .arg(Arg::new("repository").default_value(".").value_parser(value_parser!(PathBuf)))
            .arg(client.default_value("both")))
        .subcommand(Command::new("hook")
            .about("Read a UserPromptSubmit event on stdin and return local MCP context for this trusted repository")
            .arg(auto)
            .arg(Arg::new("repository").required(true).value_parser(value_parser!(PathBuf))))
        .subcommand(Command::new("brief")
            .about("Read a question on stdin and print it with local MCP evidence for up to four classes, methods or HTTP routes")
            .arg(Arg::new("repository").required(true).value_parser(value_parser!(PathBuf)))
            .arg(Arg::new("focus").long("focus").value_name("SYMBOL").help("Specify the exact symbol if the question does not name a single class")))
        .subcommand(Command::new("mcp")
            .about("Serve dependency_diagram over stdio for a fixed repository. Refresh on each request on Unix")
            .arg(Arg::new("repository").required(true).value_parser(value_parser!(PathBuf))))
        .arg_required_else_help(true)
        .subcommand(
            Command::new("analyze")
                .arg(Arg::new("cycles").long("cycles").conflicts_with("catalog").action(clap::ArgAction::SetTrue).help("Include trace and directed dependency components in schema 0.1.4"))
                .about("Write .codebasecanvas/graph.json after successful analysis")
                .arg(Arg::new("trace").long("trace").conflicts_with("catalog").action(clap::ArgAction::SetTrue).help("Include static calls, column use and unresolved sites in schema 0.1.3"))
                .arg(Arg::new("catalog").long("catalog").action(clap::ArgAction::SetTrue).help("Include TypeScript, Next.js and Rails declarations in schema 0.1.2"))
                .arg(
                    Arg::new("repository")
                        .required(true)
                        .value_parser(value_parser!(PathBuf)),
                ),
        )
}

pub struct Summary {
    pub path: PathBuf,
    pub typescript_sources: usize,
    pub prisma_schemas: usize,
    pub nodes: usize,
    pub edges: usize,
    pub info: usize,
    pub warnings: usize,
    pub errors: usize,
    pub rails_unknown: bool,
    pub catalog: Option<(usize, usize)>,
}

pub fn analyze(
    path: &std::path::Path,
    pipeline: impl FnOnce(&RepositoryRoot) -> Result<Analysis, String>,
) -> Result<Summary, String> {
    let root = crate::output::Repository::open(path)?;
    let analysis = pipeline(&root.root)?;
    let graph = &analysis.graph;
    let path = root.save(graph)?;
    Ok(Summary {
        path,
        typescript_sources: analysis.typescript_sources,
        prisma_schemas: analysis.prisma_schemas,
        nodes: graph.nodes.len(),
        edges: graph.edges.len(),
        catalog: graph
            .metadata
            .source_index
            .as_ref()
            .and_then(|i| i.catalog.as_ref())
            .map(|c| {
                (
                    c.len(),
                    c.iter()
                        .filter(|f| f.kind == codebasecanvas_analyzer::catalog::Kind::Unknown)
                        .count(),
                )
            }),
        rails_unknown: graph
            .diagnostics
            .iter()
            .any(|d| d.code == codebasecanvas_analyzer::discovery::RAILS_UNKNOWN),
        info: graph
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Info)
            .count(),
        warnings: graph
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count(),
        errors: graph
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count(),
    })
}
