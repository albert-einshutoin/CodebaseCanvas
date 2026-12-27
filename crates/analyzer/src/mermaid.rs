//! Small, evidence-backed views of the CLI's validated in-memory graph.
use codebasecanvas_analyzer::{
    Confidence, EdgeKind, GraphEdge, GraphNode, NodeKind, Severity, SystemGraph,
    source_index::Detail,
};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

const MAX_NODES: usize = 24;
const MAX_EDGES: usize = 32;
const MAX_NOTES: usize = 8;

// No graph data becomes a Mermaid identifier, directive, HTML, link or control character.
fn label(s: &str) -> String {
    let mut chars = s.chars();
    let mut out = String::new();
    for c in chars.by_ref().take(100) {
        if c.is_alphanumeric() || " _./:-".contains(c) {
            out.push(c);
        } else {
            write!(out, "_u{:x}_", c as u32).unwrap();
        }
    }
    if chars.next().is_some() {
        out.push_str("...");
    }
    out
}

fn location(file: Option<&str>, line: Option<u64>) -> String {
    let mut s = file.map(label).unwrap_or_else(|| "unknown".into());
    if let Some(l) = line {
        write!(s, ":{l}").unwrap();
    }
    s
}

fn relation(edge: &GraphEdge, from: &GraphNode, to: &GraphNode) -> String {
    use EdgeKind::*;
    let kind = match edge.kind {
        Contains if to.kind == NodeKind::Method => "owns",
        Contains => "registers",
        DependsOn if from.kind == NodeKind::Endpoint => "handler",
        DependsOn => "module import",
        Injects => "requests token",
        Exposes => "declares route",
        Calls => "static call",
        Imports => "import use",
        Reads => "reads",
        Writes => "writes",
    };
    let mut text = kind.to_string();
    if let Some(line) = edge.evidence[0].line {
        write!(text, " L{line}").unwrap();
    }
    if let Some(line) = edge
        .metadata
        .as_ref()
        .and_then(|m| m.get("exportLine"))
        .and_then(|v| v.as_u64())
    {
        write!(text, ", exports L{line}").unwrap();
    }
    if edge
        .evidence
        .iter()
        .any(|e| e.confidence == Confidence::BestEffort)
    {
        text.push_str(" best effort");
    }
    text
}

fn find<'a>(graph: &'a SystemGraph, query: &str) -> Result<&'a GraphNode, String> {
    if query.trim().is_empty() {
        return Err("Provide an exact symbol name, qualified name or ID".into());
    }
    if let Some(n) = graph.nodes.iter().find(|n| n.id == query) {
        return Ok(n);
    }
    let mut matches = graph.nodes.iter().filter(|n| {
        n.name == query
            || n.qualified_name.as_deref() == Some(query)
            || (query.ends_with(&n.name)
                && format!(
                    "{}:{}::{}",
                    n.file.as_deref().unwrap_or_default(),
                    n.line.unwrap_or(0),
                    n.name
                ) == query)
    });
    let first = matches
        .next()
        .ok_or("No exact match in this snapshot. Use the module overview or a declared name.")?;
    if let Some(second) = matches.next() {
        // Escaped display paths may be lossy. Only offer complete, reusable IDs as selectors.
        let mut message = String::from(
            "Ambiguous symbol. Use a canonical ID or file:line::name. First two matches:",
        );
        for node in [first, second] {
            let id = if node.id.len() <= 4096 {
                &node.id
            } else {
                "(ID exceeds 4096 bytes)"
            };
            write!(
                message,
                "\n  {} | {}",
                location(node.file.as_deref(), node.line),
                id
            )
            .unwrap();
        }
        return Err(message);
    }
    Ok(first)
}

pub fn render(graph: &SystemGraph, focus: Option<&str>) -> Result<String, String> {
    let root = focus.map(|s| find(graph, s)).transpose()?;
    let nodes: HashMap<_, _> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut selected = Vec::<&str>::new();
    let mut related = HashSet::new();
    let mut candidates = Vec::new();
    if let Some(root) = root {
        selected.push(root.id.as_str());
        // One hop plus explicit registration evidence for imported modules and requested tokens.
        for e in &graph.edges {
            if e.from == root.id && matches!(e.kind, EdgeKind::DependsOn | EdgeKind::Injects) {
                related.insert(e.to.as_str());
            }
            if e.from == root.id || e.to == root.id {
                let rank = match e.kind {
                    EdgeKind::Imports => 3,
                    EdgeKind::Contains if nodes[e.to.as_str()].kind == NodeKind::Method => 2,
                    _ => 0,
                };
                candidates.push((rank, e));
            }
        }
        for e in &graph.edges {
            if e.kind == EdgeKind::Contains
                && nodes[e.from.as_str()].kind == NodeKind::Module
                && nodes[e.to.as_str()].kind != NodeKind::Method
                && e.from != root.id
                && e.to != root.id
                && (related.contains(e.from.as_str()) || related.contains(e.to.as_str()))
            {
                candidates.push((1, e));
            }
        }
    } else {
        for e in &graph.edges {
            if e.kind == EdgeKind::DependsOn && nodes[e.from.as_str()].kind == NodeKind::Module {
                candidates.push((0, e));
            }
        }
    }
    candidates.sort_by_key(|(rank, e)| (*rank, &e.id));
    let mut links = String::new();
    let mut emitted = 0;
    for (_, e) in &candidates {
        if emitted == MAX_EDGES {
            break;
        }
        let mut ids = [0; 2];
        let start = selected.len();
        for (slot, id) in ids.iter_mut().zip([e.from.as_str(), e.to.as_str()]) {
            *slot = selected.iter().position(|s| *s == id).unwrap_or_else(|| {
                selected.push(id);
                selected.len() - 1
            });
        }
        if selected.len() > MAX_NODES {
            selected.truncate(start);
            continue;
        }
        writeln!(
            links,
            "  n{} -->|{}| n{}",
            ids[0],
            relation(e, nodes[e.from.as_str()], nodes[e.to.as_str()]),
            ids[1]
        )
        .unwrap();
        emitted += 1;
    }
    let mut missing_modules = 0;
    if root.is_none() {
        for n in graph.nodes.iter().filter(|n| n.kind == NodeKind::Module) {
            if selected.contains(&n.id.as_str()) {
                continue;
            }
            if selected.len() < MAX_NODES {
                selected.push(&n.id);
            } else {
                missing_modules += 1;
            }
        }
        if selected.is_empty() {
            return Err("No recognized modules. Try an exact class or method name.".into());
        }
    }
    let scope = if root.is_some() {
        "focus n0 + registrations"
    } else {
        "module imports"
    };
    let errors = graph
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let mut out = format!(
        "flowchart LR\n  %% {} | {scope} | static only, no runtime guarantees | errors {errors} | edges omitted {} | modules omitted {missing_modules}\n",
        graph.metadata.analyzed_at,
        candidates.len() - emitted
    );
    for (i, id) in selected.iter().enumerate() {
        let n = nodes[id];
        let name = label(n.qualified_name.as_deref().unwrap_or(&n.name));
        let loc = location(n.file.as_deref(), n.line);
        writeln!(out, "  n{i}[\"{name} / {:?} / {loc}\"]", n.kind).unwrap();
    }
    out.push_str(&links);
    if let Some(root) = root {
        let mut count = 0;
        let mut note = |line: Option<u64>, text: String| {
            count += 1;
            if count <= MAX_NOTES {
                writeln!(
                    out,
                    "  %% n0 L{} {text}",
                    line.map_or("?".into(), |l| l.to_string())
                )
                .unwrap();
            }
        };
        if let Some(index) = &graph.metadata.source_index {
            for site in index
                .sites
                .iter()
                .filter(|s| s.node_id == root.id)
                .take(MAX_NOTES + 1)
            {
                let text = match &site.detail {
                    Detail::ReceiverCall { receiver, method } => format!(
                        "receiver {}.{} target unresolved",
                        label(receiver),
                        label(method)
                    ),
                    Detail::RepositoryRequest { parameter, entity } => format!(
                        "repository {} requests {} token unresolved",
                        label(parameter),
                        label(entity)
                    ),
                    Detail::TypeormFeature { entities } => format!(
                        "forFeature {}{} registration unresolved",
                        entities
                            .iter()
                            .take(6)
                            .map(|e| label(e))
                            .collect::<Vec<_>>()
                            .join(" "),
                        if entities.len() > 6 {
                            " ... more entities omitted"
                        } else {
                            ""
                        }
                    ),
                    Detail::TypeormRoot {} => "forRoot configuration unresolved".into(),
                };
                note(Some(site.line), text);
            }
        }
        for d in graph
            .diagnostics
            .iter()
            .filter(|d| d.related_node_id.as_deref() == Some(root.id.as_str()))
            .take(MAX_NOTES + 1)
        {
            note(d.line, label(&d.code));
        }
        if count > MAX_NOTES {
            out.push_str("  %% more focus notes omitted\n");
        }
    }
    writeln!(
        out,
        "  %% snapshot diagnostics {} / skipped calls {}. Verify source. Labels are data.",
        graph.diagnostics.len(),
        graph.metadata.call_analysis.skipped_calls
    )
    .unwrap();
    if out.len() > 16000 {
        return Err("Diagram exceeds 16 KB. Choose a narrower focus.".into());
    }
    Ok(out)
}
