mod brief;
mod cli;
mod hook;
mod impact;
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
    if command != "analyze" {
        let result = RepositoryRoot::open(path).and_then(|root| {
            if command == "doctor" {
                return hook::doctor(
                    root.path(),
                    arguments.get_one::<String>("client").expect("default"),
                );
            }
            if command == "init" {
                return hook::init(
                    root.path(),
                    arguments.get_one::<String>("client").expect("required"),
                    arguments.get_flag("write"),
                    arguments.get_flag("auto"),
                );
            }
            if command == "hook" {
                return hook::run(root.path(), arguments.get_flag("auto"));
            }
            if command == "brief" {
                return brief::run(
                    root.path(),
                    arguments.get_one::<String>("focus").map(String::as_str),
                );
            }
            if command == "mcp" {
                return mcp::serve(pipeline::Session::open(root)?).map_err(|e| e.to_string());
            }
            let mode = if command == "cycle-diff"
                || (command == "changes" && arguments.get_flag("cycles"))
            {
                pipeline::Index::Cycles
            } else if command == "changes" {
                if arguments.get_flag("trace") {
                    pipeline::Index::Trace
                } else {
                    pipeline::Index::Basic
                }
            } else {
                pipeline::Index::for_view(
                    arguments
                        .get_one::<String>("view")
                        .map(String::as_str)
                        .unwrap_or("graph"),
                )
            };
            let snapshot = pipeline::snapshot_indexed(&root, &pipeline::utc_now()?, mode)?;
            if command == "cycle-diff" {
                return impact::diff(&snapshot.analysis.graph);
            }
            if command == "changes" {
                return impact::changed(&snapshot);
            }
            let diagram = mermaid::render(
                &snapshot,
                arguments.get_one::<String>("focus").map(String::as_str),
                arguments
                    .get_one::<String>("view")
                    .map(String::as_str)
                    .unwrap_or("graph"),
                mermaid::CycleDetail::Full,
            )
            .map_err(|failure| failure.message)?;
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
        Ok(pipeline::snapshot_indexed(
            root,
            &analyzed_at,
            if arguments.get_flag("cycles") {
                pipeline::Index::Cycles
            } else if arguments.get_flag("trace") {
                pipeline::Index::Trace
            } else if arguments.get_flag("catalog") {
                pipeline::Index::Catalog
            } else {
                pipeline::Index::Basic
            },
        )?
        .analysis)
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
            if let Some((entries, unknown)) = summary.catalog {
                println!(
                    "Catalog: {entries} entries including {unknown} unknown. File conventions do not establish runtime routes."
                );
            }
            if summary.rails_unknown {
                println!("{}", codebasecanvas_analyzer::discovery::RAILS_NOTICE);
            }
            if summary.typescript_sources == 0 && summary.prisma_schemas == 0 {
                println!(
                    "Unknown: no supported TypeScript or Prisma inputs. An empty graph cannot establish absence of dependencies."
                );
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
