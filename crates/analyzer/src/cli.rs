use clap::{Arg, Command, value_parser};
use codebasecanvas_analyzer::{Severity, discovery::RepositoryRoot, pipeline::Analysis};
use std::path::PathBuf;

pub fn command() -> Command {
    Command::new("codebasecanvas")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Analyze a local repository into a validated SystemGraph")
        .subcommand_required(true)
        .subcommand(Command::new("mermaid")
            .about("Print static module imports or a focused Mermaid diagram without writing files")
            .arg(Arg::new("view").long("view").value_parser(["summary","graph","impact"]).help("Class summary, full graph neighborhood (default), or direct incoming edges"))
            .arg(Arg::new("repository").required(true).value_parser(value_parser!(PathBuf)))
            .arg(Arg::new("focus").long("focus").value_name("SYMBOL").help("Exact name, qualified name, file:line::name or canonical ID")))
        .subcommand(Command::new("brief")
            .about("Read a question on stdin and print it with local MCP evidence for one named class")
            .arg(Arg::new("repository").required(true).value_parser(value_parser!(PathBuf)))
            .arg(Arg::new("focus").long("focus").value_name("SYMBOL").help("Specify the exact symbol if the question does not name a single class")))
        .subcommand(Command::new("mcp")
            .about("Serve dependency_diagram over stdio for a fixed, read-only snapshot")
            .arg(Arg::new("repository").required(true).value_parser(value_parser!(PathBuf))))
        .arg_required_else_help(true)
        .subcommand(
            Command::new("analyze")
                .about("Write .codebasecanvas/graph.json after successful analysis")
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
