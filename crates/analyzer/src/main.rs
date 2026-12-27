mod cli;
mod mcp;
mod mermaid;
mod output;
use codebasecanvas_analyzer::{discovery::RepositoryRoot, pipeline};
use std::io::Write;

use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments = cli::command().get_matches();
    let Some((command, arguments)) = arguments.subcommand() else {
        return ExitCode::FAILURE;
    };
    let Some(path) = arguments.get_one::<std::path::PathBuf>("repository") else {
        return ExitCode::FAILURE;
    };
    if command == "mermaid" || command == "mcp" {
        let result = RepositoryRoot::open(path).and_then(|root| {
            let graph = pipeline::analyze(&root, &pipeline::utc_now()?)?.graph;
            if command == "mcp" {
                return mcp::serve(&graph).map_err(|e| e.to_string());
            }
            let diagram = mermaid::render(
                &graph,
                arguments.get_one::<String>("focus").map(String::as_str),
            )?;
            std::io::stdout()
                .lock()
                .write_all(diagram.as_bytes())
                .map_err(|e| e.to_string())
        });
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("CodebaseCanvas: {error}");
                ExitCode::FAILURE
            }
        };
    }
    match cli::analyze(path, |root| {
        let analyzed_at = codebasecanvas_analyzer::pipeline::utc_now()?;
        codebasecanvas_analyzer::pipeline::analyze(root, &analyzed_at)
    }) {
        Ok(summary) => {
            println!(
                "Read {} TypeScript/TSX source files (including parse failures)",
                summary.typescript_sources
            );
            println!(
                "Analyzed {} selected Prisma schemas",
                summary.prisma_schemas
            );
            println!(
                "Generated {} nodes / {} edges",
                summary.nodes, summary.edges
            );
            println!(
                "Diagnostics: {} info / {} warnings / {} errors",
                summary.info, summary.warnings, summary.errors
            );
            if summary.errors > 0 {
                println!("Partial analysis: error diagnostics are present; see graph.json");
            }
            println!("Output: {}", summary.path.display());
            println!(
                "Keep .codebasecanvas/ out of Git. The graph includes project names, relationships and source fingerprints."
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("CodebaseCanvas: {error}");
            ExitCode::FAILURE
        }
    }
}
