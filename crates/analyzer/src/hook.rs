//! Project opt-in only. Never install globally or echo the user's prompt.
use crate::brief;
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    path::Path,
};

pub fn init(root: &Path, client: &str, write: bool, auto: bool) -> Result<(), String> {
    // Both clients launch a shell command. Neither the event nor environment
    // interpolation is a command argument. Require literal Unix paths.
    fn literal(path: &Path) -> Result<&str, String> {
        path.to_str()
            .filter(|s| {
                s.starts_with('/')
                    && s.chars()
                        .all(|c| c.is_alphanumeric() || "/._- +@".contains(c))
            })
            .ok_or_else(|| {
                "Unsupported path for a Unix project hook. Use a plain absolute path.".into()
            })
    }
    let binary = std::env::current_exe().map_err(|_| "Cannot locate the executable")?;
    let mode = if auto { " --auto" } else { "" };
    let command = format!("'{}' hook '{}'{}", literal(&binary)?, literal(root)?, mode);
    let config = json!({"hooks":{"UserPromptSubmit":[{"hooks":[
        {"type":"command", "command":command, "timeout":10}
    ]}]}});
    let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())? + "\n";
    if write {
        #[cfg(unix)]
        return crate::output::Repository::open(root)?.create_hook(client, text.as_bytes());
        #[cfg(not(unix))]
        return Err("Project hook installation requires Unix".into());
    }
    eprintln!(
        "Preview only. On trusted projects --write adds dependency metadata to matching {client} prompts. The client may send it to an external model."
    );
    io::stdout()
        .lock()
        .write_all(text.as_bytes())
        .map_err(|e| e.to_string())
}

pub fn run(root: &Path, auto: bool) -> Result<(), String> {
    let mut bytes = Vec::new();
    io::stdin()
        .take(65537)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read hook event")?;
    if bytes.len() > 65536 {
        return Err("Hook event exceeds 64 KiB".into());
    }
    let event: Value = serde_json::from_slice(&bytes).map_err(|_| "Invalid hook JSON")?;
    let cwd = Path::new(event["cwd"].as_str().ok_or("Missing hook cwd")?);
    if event["hook_event_name"] != "UserPromptSubmit"
        || !cwd.is_absolute()
        || !cwd.canonicalize().is_ok_and(|p| p.starts_with(root))
        || !std::env::current_dir().is_ok_and(|p| p.starts_with(root))
    {
        return Err("Expected a UserPromptSubmit event inside the configured repository".into());
    }
    let question = event["prompt"]
        .as_str()
        .filter(|q| !q.trim().is_empty() && q.len() <= 16384 && !q.contains('\0'))
        .ok_or("Expected a nonempty prompt up to 16 KiB")?;
    let explicit = question.trim_start().strip_prefix("cbc ");
    if !auto && explicit.is_none() {
        return Ok(());
    }
    let context = match brief::infer(explicit.unwrap_or(question)) {
        Ok(None) if explicit.is_none() => return Ok(()),
        Ok(Some(focus)) if focus.len() <= 4096 => match brief::fetch(root, &focus) {
            Ok(brief::Lookup::Diagram(diagram)) => {
                format!("{}\n{}", brief::GUIDANCE, json!({"diagram": diagram}))
            }
            // Do not inject arbitrary server errors or ambiguous candidate names.
            Ok(brief::Lookup::Unknown { reason, .. }) => {
                format!("CodebaseCanvas: unknown. {reason}")
            }
            Err(_) => "CodebaseCanvas: unknown. Local MCP lookup failed.".into(),
        },
        _ => "CodebaseCanvas: unknown or multiple targets. Verify each exact selector separately."
            .into(),
    };
    let result = json!({"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":context}});
    writeln!(io::stdout().lock(), "{result}").map_err(|e| e.to_string())
}
