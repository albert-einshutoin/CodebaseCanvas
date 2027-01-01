//! Small, evidence-backed views of the CLI's validated in-memory graph.
use codebasecanvas_analyzer::{
    Confidence, Diagnostic, EdgeKind, EvidenceSource, GraphEdge, GraphNode, NodeKind, Severity,
    SystemGraph,
    discovery::{RAILS_NOTICE, RAILS_UNKNOWN},
    nestjs_modules::ModuleField,
    pipeline::Snapshot,
    source_index::Detail,
};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

mod cycles;
const MAX_NODES: usize = 24;
const MAX_EDGES: usize = 32;
const MAX_NOTES: usize = 8;

// No graph data becomes a Mermaid identifier, directive, HTML, link or control character.
fn label(s: &str) -> String {
    bounded_label(s, 100)
}
fn bounded_label(s: &str, limit: usize) -> String {
    let mut chars = s.chars();
    let mut out = String::new();
    for c in chars.by_ref().take(limit) {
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

// Keep a machine-readable category separate from details such as project paths.
pub struct Failure {
    pub reason: &'static str,
    pub message: String,
}
impl From<&'static str> for Failure {
    fn from(message: &'static str) -> Self {
        Self {
            reason: "unavailable",
            message: message.into(),
        }
    }
}

fn find<'a>(
    snapshot: &'a Snapshot,
    query: &str,
    declarations: bool,
) -> Result<&'a GraphNode, Failure> {
    let graph = &snapshot.analysis.graph;
    if query.trim().is_empty() {
        return Err("Provide an exact symbol name, qualified name or ID".into());
    }
    if let Some(n) = graph.nodes.iter().find(|n| n.id == query) {
        return Ok(n);
    }
    // Only declaration views can select a literal decorator by its written
    // path. Resolve to its method, never invent an Endpoint or hide collisions.
    let mut handlers = HashSet::new();
    if declarations && let Some((verb, path)) = query.split_once(' ') {
        for r in &snapshot.written_routes {
            if r.http_method == verb && r.normalized_path == path {
                handlers.insert(r.handler_id.as_str());
            }
        }
    }
    let mut matches = graph.nodes.iter().filter(|n| {
        n.name == query
            || handlers.contains(n.id.as_str())
            || n.qualified_name.as_deref() == Some(query)
            || (query.ends_with(&n.name)
                && format!(
                    "{}:{}::{}",
                    n.file.as_deref().unwrap_or_default(),
                    n.line.unwrap_or(0),
                    n.name
                ) == query)
    });
    let first = matches.next().ok_or_else(|| Failure {
        reason: "no_match",
        message: "No exact match in this snapshot. Use the module overview or a declared name."
            .into(),
    })?;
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
        return Err(Failure {
            reason: "ambiguous",
            message,
        });
    }
    Ok(first)
}

struct Coverage {
    marker: String,
    notes: String,
    node_limit: usize,
    errors: usize,
}

fn observation(d: &Diagnostic) -> String {
    if d.message.starts_with("Observed ") {
        format!(" / {}", label(&d.message))
    } else {
        String::new()
    }
}

// Count attributed diagnostics independently of the display budget. A file
// warning can affect resolution without being attributable to this symbol.
fn gaps(
    graph: &SystemGraph,
    root: Option<&GraphNode>,
    nodes: &HashMap<&str, &GraphNode>,
    declarations_only: bool,
) -> Coverage {
    let handler = root
        .filter(|r| r.kind == NodeKind::Endpoint)
        .and_then(|r| r.metadata.as_ref()?.get("controllerMethodId")?.as_str());
    let mut count = 0;
    let mut marker = String::new();
    let mut notes = String::new();
    let mut previous = None;
    let mut record = |scope: &str, d: &Diagnostic| {
        count += 1;
        if count == 1 {
            marker = format!(" / UNKNOWN {scope} {}", label(&d.code));
            if let Some(line) = d.line {
                write!(marker, " L{line}").unwrap();
            }
        }
        if count <= 4 {
            // Group only consecutive rows with the same scope, code and raw
            // file. Escaped or shortened display paths may collide.
            let key = (
                scope.to_owned(),
                d.code.clone(),
                d.file.clone(),
                observation(d),
            );
            if previous.as_ref() == Some(&key)
                && let Some(line) = d.line
            {
                notes.pop();
                write!(notes, ", L{line}").unwrap();
            } else {
                write!(
                    notes,
                    "  %% UNKNOWN {scope} {} {}",
                    label(&d.code),
                    location(d.file.as_deref(), d.line)
                )
                .unwrap();
                notes.push_str(&key.3);
            }
            previous = Some(key);
            if let Some(skipped) = d.skipped_count {
                write!(notes, " / {skipped} skipped").unwrap();
            }
            notes.push('\n');
        }
    };
    for d in &graph.diagnostics {
        if d.severity == Severity::Info
            || declarations_only
                && !d.code.starts_with("unsupported_di_")
                && !d.code.starts_with("unsupported_route_")
        {
            continue;
        }
        if let Some(id) = d.related_node_id.as_deref() {
            if let Some(r) = root {
                if id == r.id
                    || Some(id) == handler
                    || nodes.get(id).is_some_and(|n| {
                        n.kind == NodeKind::Method && n.parent_id.as_deref() == Some(&r.id)
                    })
                {
                    record(
                        if declarations_only {
                            "controller"
                        } else {
                            "focus"
                        },
                        d,
                    );
                }
            } else if nodes.get(id).is_some_and(|n| n.kind == NodeKind::Module) {
                record("module", d);
            }
        }
    }
    // A busy import section must never push the handler's own reason out
    // of either the rendered label or the first four diagnostic rows.
    if let Some(file) = root.and_then(|r| r.file.as_ref()) {
        for d in &graph.diagnostics {
            if d.related_node_id.is_none()
                && d.file.as_ref() == Some(file)
                && d.severity != Severity::Info
                && (!declarations_only || d.severity == Severity::Error)
                && d.code != RAILS_UNKNOWN
            {
                record("file only", d);
            }
        }
    }
    if count > 4 {
        writeln!(notes, "  %% {} diagnostic rows omitted", count - 4).unwrap();
    }
    if count > 1 {
        write!(marker, " and {} more", count - 1).unwrap();
    }
    let mut snapshot = String::new();
    if graph.diagnostics.iter().any(|d| d.code == RAILS_UNKNOWN) {
        snapshot.push_str(" / Rails routes not analyzed");
    }
    let config_error = |d: &Diagnostic| {
        d.code == "TS_IMPORT_BOUNDARYVIOLATION" && d.file.as_deref() == Some("tsconfig.json")
    };
    if let Some(d) = graph.diagnostics.iter().find(|d| config_error(d)) {
        write!(
            snapshot,
            " / TS_IMPORT_BOUNDARYVIOLATION {} / root config only / referenced projects unverified",
            location(d.file.as_deref(), d.line)
        )
        .unwrap();
    }
    let failures = graph
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error);
    let errors = failures.clone().count();
    // Prefer the parse failure itself over secondary import fallout.
    if errors > 0 {
        write!(snapshot, " / errors {errors}").unwrap();
    }
    if let Some(d) = failures
        .filter(|d| !config_error(d))
        .min_by_key(|d| d.code != "TS_PARSE_ERROR")
    {
        write!(
            snapshot,
            " / {} {}",
            label(&d.code),
            location(d.file.as_deref(), d.line)
        )
        .unwrap();
    }
    if root.is_none() {
        snapshot.push_str(&marker);
    }
    let node_limit = if snapshot.is_empty() {
        MAX_NODES
    } else {
        writeln!(notes, "  coverage[\"UNKNOWN snapshot{snapshot}\"]").unwrap();
        MAX_NODES - 1
    };
    Coverage {
        marker,
        notes,
        node_limit,
        errors,
    }
}

fn catalog(graph: &SystemGraph, focus: Option<&str>) -> Result<String, Failure> {
    use codebasecanvas_analyzer::catalog::Kind;
    let facts = graph
        .metadata
        .source_index
        .as_ref()
        .and_then(|i| i.catalog.as_ref())
        .ok_or("Catalog not loaded. Request refresh or restart with catalog first.")?;
    let hits: Vec<_> = facts
        .iter()
        .filter(|f| {
            focus.is_none_or(|q| q == f.file || q == f.name || Some(q) == f.target.as_deref())
        })
        .collect();
    if hits.is_empty() {
        return Err("Unknown: no catalog match. Use an exact file, declaration or route. Unsupported syntax may be present.".into());
    }
    let mut out = String::from(
        "flowchart LR\n  %% Syntax and file conventions only. No runtime verification or inferred bindings.\n",
    );
    let mut shown = 0;
    for fact in &hits {
        let target = fact
            .target
            .as_deref()
            .map(|s| format!(" / {}", label(s)))
            .unwrap_or_default();
        let row = format!(
            "  n{shown}[\"{:?} / {}{target} / {}:{}\"]\n",
            fact.kind,
            label(&fact.name),
            label(&fact.file),
            fact.line
        );
        if shown == MAX_NODES || out.len() + row.len() > 15700 {
            break;
        }
        out.push_str(&row);
        shown += 1;
    }
    writeln!(
        out,
        "  %% matches {} / omitted {} / UNKNOWN syntax in snapshot {} / graph errors {}",
        hits.len(),
        hits.len() - shown,
        facts.iter().filter(|f| f.kind == Kind::Unknown).count(),
        graph
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    )
    .unwrap();
    Ok(out)
}

fn handler_id(endpoint: &GraphNode) -> Result<&str, Failure> {
    endpoint
        .metadata
        .as_ref()
        .and_then(|m| m.get("controllerMethodId"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing handler".into())
}

fn declaration_label(value: &str) -> String {
    let shown = label(value);
    if shown == value {
        shown
    } else {
        format!("{shown} / UNKNOWN exact spelling - check source")
    }
}

fn controller_entry(
    mention: &codebasecanvas_analyzer::pipeline::ControllerMention,
    module: &GraphNode,
) -> Result<String, Failure> {
    let Some(import) = &mention.import else {
        return Ok(format!(
            "{} controllers entry {} / same-file identifier, decorator binding UNKNOWN",
            declaration_label(&module.name),
            declaration_label(&format!(
                "{}:{}",
                module.file.as_deref().ok_or("Missing module file")?,
                mention.line
            ))
        ));
    };
    let local = import.local_name.as_deref().ok_or("Missing import name")?;
    let mut binding = declaration_label(&import.exported_name);
    if local != import.exported_name {
        write!(binding, " as {}", declaration_label(local)).unwrap();
    }
    // A leading @ in a specifier is literal inside this Mermaid comment.
    // Keep escaping the remaining path, including any directive characters.
    let specifier = match import.specifier.strip_prefix('@') {
        Some(path) => format!("@{}", declaration_label(path)),
        None => declaration_label(&import.specifier),
    };
    Ok(format!(
        "{} controllers entry {} / import {binding} from {} L{} / TS export matches, import binding UNKNOWN",
        declaration_label(&module.name),
        declaration_label(&format!("{}:{}", import.site.file, mention.line)),
        specifier,
        import.site.line
    ))
}

// A declaration lookup has a narrower scope than the dependency summary.
// In particular, the line of a method's decorator need not be its name's line.
fn declarations(
    snapshot: &Snapshot,
    root: &GraphNode,
    nodes: &HashMap<&str, &GraphNode>,
    view: &str,
) -> Result<String, Failure> {
    let graph = &snapshot.analysis.graph;
    let is_controller = |node: &GraphNode| {
        node.kind == NodeKind::Controller || snapshot.written_controllers.contains_key(&node.id)
    };
    let owner = match root.kind {
        _ if is_controller(root) => root,
        NodeKind::Endpoint | NodeKind::Method => root
            .parent_id
            .as_deref()
            .and_then(|id| nodes.get(id).copied())
            .filter(|n| is_controller(n))
            .ok_or("No controller declaration for this target")?,
        _ => return Err("Choose a controller, HTTP endpoint or handler".into()),
    };
    let mut out = format!(
        "flowchart LR\nc[\"{} / class {} L{}\"]\n",
        declaration_label(owner.file.as_deref().ok_or("Missing declaration file")?),
        declaration_label(&owner.name),
        owner.line.ok_or("Missing declaration line")?
    );
    let coverage = gaps(graph, Some(owner), nodes, true);
    let written = snapshot.written_controllers.get(&owner.id);
    let mut params = snapshot
        .parameters
        .iter()
        .filter(|p| p.consumer_id == owner.id)
        .map(|p| (&p.annotation, p.binding_line))
        .chain(
            written
                .into_iter()
                .flat_map(|w| &w.parameters)
                .map(|p| (&p.annotation, p.line)),
        );
    if params.clone().next().is_none() {
        out.push_str("%% UNKNOWN no constructor parameters recorded\n");
    }
    for (i, (annotation, line)) in params.by_ref().take(MAX_NODES).enumerate() {
        let text = match annotation {
            Some((name, ty)) => format!("{}:{}", declaration_label(name), declaration_label(ty)),
            None => "UNKNOWN unsupported annotation".to_owned(),
        };
        writeln!(out, "%% constructor #{} {text} L{line}", i + 1).unwrap();
    }
    let mut count = 0;
    if view != "signature" || root.id != owner.id {
        for r in snapshot.written_routes.iter().filter(|r| {
            r.controller_id == owner.id && (root.id == owner.id || root.id == r.handler_id)
        }) {
            count += 1;
            if count < coverage.node_limit {
                let method = nodes.get(r.handler_id.as_str()).ok_or("Unknown handler")?;
                writeln!(
                    out,
                    "%% HTTP decorator {} {} L{} / handler {} L{}",
                    r.http_method,
                    declaration_label(&r.normalized_path),
                    r.site.line,
                    declaration_label(&method.name),
                    r.handler_site.line
                )
                .unwrap();
            }
        }
        for ep in graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Endpoint && n.parent_id.as_deref() == Some(&owner.id))
        {
            let id = handler_id(ep)?;
            if root.id != owner.id && root.id != ep.id && root.id != id {
                continue;
            }
            let method = nodes.get(id).ok_or("Unknown handler")?;
            let line = snapshot
                .handler_lines
                .get(id)
                .ok_or("Missing handler line")?;
            count += 1;
            if count < coverage.node_limit {
                writeln!(
                    out,
                    "c -->|\"HTTP decorator {} L{}\"| h{count}[\"handler {} L{line}\"]",
                    declaration_label(&ep.name),
                    ep.line.ok_or("Missing route line")?,
                    declaration_label(&method.name)
                )
                .unwrap();
            }
        }
        if count == 0 {
            out.push_str("%% UNKNOWN no static HTTP handler for this selector\n");
        }
    }
    if view != "routes" {
        let mut registered = false;
        for e in graph
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Contains && e.to == owner.id)
        {
            let module = nodes[e.from.as_str()];
            if module.kind != NodeKind::Module {
                continue;
            }
            registered = true;
            count += 1;
            if count < coverage.node_limit {
                writeln!(
                    out,
                    "m{count}[\"{} controllers entry {}\"] -->|registers| c",
                    declaration_label(&module.name),
                    declaration_label(&format!(
                        "{}:{}",
                        module.file.as_deref().ok_or("Missing module file")?,
                        e.evidence[0].line.ok_or("Missing entry line")?
                    ))
                )
                .unwrap();
                for d in graph
                    .diagnostics
                    .iter()
                    .filter(|d| {
                        d.related_node_id.as_deref() == Some(module.id.as_str())
                            && snapshot.module_field(d) == Some(ModuleField::Controllers)
                    })
                    .take(1)
                {
                    writeln!(
                        out,
                        "%% UNKNOWN other entries {} {}",
                        label(&d.code),
                        location(d.file.as_deref(), d.line)
                    )
                    .unwrap();
                }
            }
        }
        for mention in &snapshot.controller_mentions {
            if mention.controller != owner.id {
                continue;
            }
            registered = true;
            count += 1;
            let module = nodes[mention.module.as_str()];
            if count < coverage.node_limit {
                writeln!(out, "%% {}", controller_entry(mention, module)?).unwrap();
            }
        }
        if !registered {
            out.push_str("%% UNKNOWN no direct controllers entry resolved\n");
        }
    }
    if count >= coverage.node_limit || params.next().is_some() {
        out.push_str("%% UNKNOWN more declarations omitted\n");
    }
    if let Some(syntax) = written {
        writeln!(
            out,
            "%% @nestjs/common Controller syntax L{} / UNKNOWN NESTJS_ROLE_UNRESOLVED (tsconfig.json {}) / literal declarations only",
            syntax.decorator_line, syntax.declaration_scope
        ).unwrap();
        for d in syntax.diagnostics.iter().take(4) {
            writeln!(
                out,
                "%% UNKNOWN {} {}",
                label(&d.code),
                location(d.file.as_deref(), d.line)
            )
            .unwrap();
        }
        if syntax.diagnostics.len() > 4 {
            out.push_str("%% UNKNOWN further syntax diagnostics omitted\n");
        }
    }
    out.push_str(&coverage.notes);
    if out.len() > 16000 {
        return Err("Diagram exceeds 16 KB. Choose a narrower focus.".into());
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CycleDetail {
    Full,
    Compact,
    Path,
}

pub fn render(
    snapshot: &Snapshot,
    focus: Option<&str>,
    view: &str,
    detail: CycleDetail,
) -> Result<String, Failure> {
    let graph = &snapshot.analysis.graph;
    if matches!(view, "cycles" | "condensed" | "cuts" | "cycle-impact") {
        return cycles::diagram(graph, focus, view, detail);
    }
    if matches!(view, "trace" | "direct" | "calls" | "columns") {
        return trace_view(graph, focus, view);
    }
    if view == "catalog" {
        return catalog(graph, focus);
    }
    let unavailable = |mut failure: Failure| {
        let mut message = format!("Unknown: {}", failure.message);
        if graph.diagnostics.iter().any(|d| d.code == RAILS_UNKNOWN) {
            write!(message, " {RAILS_NOTICE}").unwrap();
            if failure.reason == "no_match" {
                failure.reason = "no_match_rails";
            }
        }
        if let Some(d) = graph
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .min_by_key(|d| d.code != "TS_PARSE_ERROR")
        {
            write!(
                message,
                " Partial snapshot: {} {}",
                label(&d.code),
                location(d.file.as_deref(), d.line)
            )
            .unwrap();
            if failure.reason == "no_match" {
                failure.reason = "partial";
            }
        }
        failure.message = message;
        failure
    };
    let declaration_view = matches!(view, "signature" | "routes");
    let root = focus
        .map(|s| find(snapshot, s, declaration_view || view == "summary"))
        .transpose()
        .map_err(unavailable)?;
    let nodes: HashMap<_, _> = graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let written_focus = root.is_some_and(|r| {
        snapshot.written_controllers.contains_key(&r.id)
            || r.parent_id
                .as_ref()
                .is_some_and(|id| snapshot.written_controllers.contains_key(id))
    });
    if declaration_view || view == "summary" && written_focus {
        return declarations(
            snapshot,
            root.ok_or("Controller declarations require a focus")?,
            &nodes,
            view,
        )
        .map_err(unavailable);
    }
    let coverage = gaps(graph, root, &nodes, false);
    if matches!(view, "impact" | "transitive") && root.is_none() {
        return Err("Impact requires a focus".into());
    }
    if view == "summary"
        && let Some(root) = root
        && matches!(
            root.kind,
            NodeKind::Service | NodeKind::Repository | NodeKind::Controller
        )
    {
        return summary(snapshot, root, &nodes, &coverage);
    }
    let mut selected = Vec::<&str>::new();
    let mut related = HashSet::new();
    let mut candidates = Vec::new();
    let mut depth_limit = false;
    if let Some(root) = root
        && view == "transitive"
    {
        selected.push(root.id.as_str());
        let result = crate::impact::incoming(graph, std::iter::once(root.id.as_str()));
        candidates = result.edges;
        depth_limit = result.truncated;
    } else if let Some(root) = root {
        selected.push(root.id.as_str());
        // One hop plus explicit registration evidence for imported modules and requested tokens.
        for e in &graph.edges {
            if view == "impact" {
                if e.to == root.id {
                    candidates.push((u8::from(e.kind == EdgeKind::Imports), e));
                }
                continue;
            }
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
        if view == "transitive" && !selected.contains(&e.to.as_str()) {
            continue;
        }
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
        if selected.len() > coverage.node_limit {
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
            if selected.len() < coverage.node_limit {
                selected.push(&n.id);
            } else {
                missing_modules += 1;
            }
        }
        if selected.is_empty() {
            return Err(unavailable(
                "No recognized modules. Try an exact class or method name.".into(),
            ));
        }
    }
    let scope = if view == "transitive" {
        if depth_limit {
            "incoming to n0 through 4 hops / UNKNOWN beyond depth limit"
        } else {
            "incoming to n0 through 4 hops"
        }
    } else if view == "impact" {
        "direct incoming to n0"
    } else if root.is_some() {
        "focus n0 + registrations"
    } else {
        "module imports"
    };
    let errors = coverage.errors;
    let mut out = format!(
        "flowchart LR\n  %% {} | {scope} | static only, no runtime guarantees | errors {errors} | edges omitted {} | modules omitted {missing_modules}\n",
        graph.metadata.analyzed_at,
        candidates.len() - emitted
    );
    for (i, id) in selected.iter().enumerate() {
        let n = nodes[id];
        let name = label(n.qualified_name.as_deref().unwrap_or(&n.name));
        let loc = location(n.file.as_deref(), n.line);
        let status = if i == 0 && root.is_some() {
            coverage.marker.as_str()
        } else {
            ""
        };
        writeln!(out, "  n{i}[\"{name} / {:?} / {loc}{status}\"]", n.kind).unwrap();
    }
    out.push_str(&links);
    out.push_str(&coverage.notes);
    if candidates.is_empty() {
        out.push_str("  %% No edges recorded in this view. Other dependencies remain unknown.\n");
    }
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

// Keep paths once per file. Constructor types are syntax, never inferred DI
// edges. Export claims require explicit metadata, even for an empty list.
fn summary(
    snapshot: &Snapshot,
    root: &GraphNode,
    nodes: &HashMap<&str, &GraphNode>,
    coverage: &Coverage,
) -> Result<String, Failure> {
    let graph = &snapshot.analysis.graph;
    let Coverage { marker, notes, .. } = coverage;
    let mut out = format!(
        "flowchart LR\n  n0[\"{} {}{marker}\"]\n",
        label(&root.name),
        location(root.file.as_deref(), root.line)
    );
    let mut count = 0;
    let mut omitted = 0;
    let mut edge = |out: &mut String, incoming: bool, title: String, text: String| {
        if count + 1 >= coverage.node_limit {
            omitted += 1;
            return;
        }
        count += 1;
        if incoming {
            writeln!(out, "  n{count}[\"{text}\"] -->|\"{title}\"| n0").unwrap();
        } else {
            writeln!(out, "  n0 -->|\"{title}\"| n{count}[\"{text}\"]").unwrap();
        }
    };
    let mut note_count = 0;
    let mut note = |out: &mut String, text: String| {
        note_count += 1;
        if note_count <= MAX_NOTES {
            writeln!(out, "  %% {text}").unwrap();
        }
    };
    let mut hidden_entries = 0;
    if root.kind == NodeKind::Controller {
        // Unresolved registrations must not displace constructor evidence.
        for (i, mention) in snapshot
            .controller_mentions
            .iter()
            .filter(|m| m.controller == root.id)
            .enumerate()
        {
            if i < MAX_NOTES {
                writeln!(
                    out,
                    "  %% {}",
                    controller_entry(mention, nodes[mention.module.as_str()])?
                )
                .unwrap();
            } else {
                hidden_entries += 1;
            }
        }
    }
    let parameters = snapshot
        .parameters
        .iter()
        .filter(|p| p.consumer_id == root.id);
    let count = parameters.clone().count();
    if count > 0 {
        writeln!(
            out,
            "  %% Constructor implementation parameters: {count} (name:type, generics omitted)"
        )
        .unwrap();
    }
    // Keep type evidence separate from token resolution. A line may declare
    // several parameters, so correlate the two by position, never by line.
    let mut unresolved = Vec::new();
    let mut reasons = std::collections::BTreeMap::<&str, Vec<String>>::new();
    for p in parameters {
        let line = p.site.line;
        let ty = match &p.annotation {
            Some((name, ty)) => format!("{}:{}", label(name), label(ty)),
            None => "type annotation not shown".into(),
        };
        if let Ok(target) = &p.target {
            let symbol = &nodes[target.as_str()].name;
            let text = match &p.annotation {
                Some((_, t)) if t == symbol => ty,
                _ => format!("{ty} / token {}", label(symbol)),
            };
            edge(&mut out, false, format!("requests token L{line}"), text);
        } else {
            let arg = format!("arg{}", p.parameter_index + 1);
            note(&mut out, format!("{arg} L{line} {ty}"));
            if unresolved.len() < MAX_NOTES {
                if let Err(code) = &p.target {
                    reasons.entry(code).or_default().push(arg.clone());
                }
                unresolved.push(arg);
            }
        }
    }
    if let Some(index) = &graph.metadata.source_index {
        for site in index.sites.iter().filter(|s| s.node_id == root.id) {
            if let Detail::RepositoryRequest { parameter, entity } = &site.detail {
                note(
                    &mut out,
                    format!(
                        "L{} TypeORM InjectRepository export, entity argument {} on constructor parameter {}",
                        site.line,
                        label(entity),
                        label(parameter)
                    ),
                );
            }
        }
    }
    let mut modules = HashSet::new();
    for e in graph
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Contains && e.to == root.id)
    {
        let module = nodes[e.from.as_str()];
        if module.kind != NodeKind::Module {
            continue;
        }
        modules.insert(module.id.as_str());
        let field = if root.kind == NodeKind::Controller {
            "controllers"
        } else {
            "providers"
        };
        let title = relation(e, module, root).replacen("registers", field, 1);
        let name = label(&module.name);
        edge(
            &mut out,
            true,
            title,
            format!("{name} {}", location(module.file.as_deref(), module.line)),
        );
        if let Some(line) = snapshot.empty_exports.get(&module.id) {
            note(&mut out, format!("{name} exports empty L{line}"));
        }
        for (owner, other, line) in &snapshot.exports {
            if *owner == module.id && *other != root.id {
                note(
                    &mut out,
                    format!(
                        "{name} exports {} L{line}",
                        label(&nodes[other.as_str()].name)
                    ),
                );
            }
        }
    }
    if root.kind == NodeKind::Controller {
        if let Some(line) = root
            .evidence
            .iter()
            .find(|e| e.source == EvidenceSource::Nestjs)
            .and_then(|e| e.line)
        {
            note(
                &mut out,
                format!("Controller L{line}, paths exclude global prefix/version"),
            );
        }
        for endpoint in graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Endpoint && n.parent_id.as_deref() == Some(&root.id))
        {
            let id = handler_id(endpoint)?;
            let handler = nodes.get(id).ok_or("Unknown handler")?;
            let mut detail = format!(
                "{} L{}",
                label(&handler.name),
                snapshot
                    .handler_lines
                    .get(id)
                    .ok_or("Missing handler line")?
            );
            let mut direct = graph
                .edges
                .iter()
                .filter(|e| e.kind == EdgeKind::Calls && e.from == id);
            for call in direct.by_ref().take(2) {
                write!(
                    detail,
                    " / {} {}",
                    relation(call, handler, nodes[call.to.as_str()]),
                    label(&nodes[call.to.as_str()].name)
                )
                .unwrap();
            }
            if direct.next().is_some() {
                detail.push_str(" / more static calls omitted");
            }
            if let Some(index) = &graph.metadata.source_index {
                let start = index
                    .sites
                    .partition_point(|site| site.node_id.as_str() < id);
                let mut calls = index.sites[start..]
                    .iter()
                    .take_while(|site| site.node_id == id);
                for site in calls.by_ref().take(2) {
                    if let Detail::ReceiverCall { receiver, method } = &site.detail {
                        write!(
                            detail,
                            " / this.{}.{} L{} unresolved",
                            label(receiver),
                            label(method),
                            site.line
                        )
                        .unwrap();
                    }
                }
                if calls.next().is_some() {
                    detail.push_str(" / more calls omitted");
                }
            }
            edge(
                &mut out,
                false,
                format!(
                    "{} L{}",
                    label(&endpoint.name),
                    endpoint.line.ok_or("Missing route line")?
                ),
                detail,
            );
        }
    }
    writeln!(
        out,
        "  %% confirmed direct module registrations: {}",
        modules.len()
    )
    .unwrap();
    if !unresolved.is_empty() {
        writeln!(out, "  %% DI token unresolved: {}", unresolved.join(", ")).unwrap();
    }
    for (code, args) in reasons {
        writeln!(out, "  %% {} {}", label(code), args.join(", ")).unwrap();
    }
    out.push_str(notes);
    for d in graph.diagnostics.iter().filter(|d| {
        d.related_node_id
            .as_deref()
            .is_some_and(|id| modules.contains(id) && d.code.starts_with("unsupported_module_"))
    }) {
        let scope = match snapshot.module_field(d) {
            Some(ModuleField::Imports) => "imports ",
            Some(ModuleField::Providers) => "providers ",
            Some(ModuleField::Controllers) => "controllers ",
            Some(ModuleField::Exports) => "exports ",
            None => "",
        };
        note(
            &mut out,
            format!(
                "{scope}{} {}{}",
                label(&d.code),
                location(d.file.as_deref(), d.line),
                observation(d)
            ),
        );
    }
    let errors = coverage.errors;
    let missing = hidden_entries + omitted + note_count.saturating_sub(MAX_NOTES);
    writeln!(
        out,
        "  %% errors {errors} / omitted {missing} / labels are data"
    )
    .unwrap();
    if out.len() > 16000 {
        return Err("Diagram exceeds 16 KB. Choose a narrower focus.".into());
    }
    Ok(out)
}

fn write_coverage(out: &mut String, graph: &SystemGraph) {
    // A separate error can limit repository coverage without invalidating
    // the spelling of the declarations above. Keep its code and location.
    let mut errors = graph
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error);
    if let Some(first) = errors.next() {
        writeln!(
            out,
            "  %% UNKNOWN repository coverage - diagnostic count {}. First {} {}",
            1 + errors.count(),
            label(&first.code),
            location(first.file.as_deref(), first.line)
        )
        .unwrap();
    }
}

fn trace_view(graph: &SystemGraph, focus: Option<&str>, view: &str) -> Result<String, Failure> {
    use codebasecanvas_analyzer::trace::{Kind, reach, short};
    use std::collections::BTreeSet;
    let query = focus.ok_or("Trace needs a qualified method, route, function or Model.field")?;
    let facts = graph
        .metadata
        .source_index
        .as_ref()
        .and_then(|i| i.trace.as_ref())
        .ok_or("Trace was not collected. Refresh the snapshot.")?;
    let mut keys = BTreeSet::new();
    for f in facts {
        // A written injection type is not a second declaration. Unknown
        // attempts stay searchable so their reasons remain visible.
        for s in
            std::iter::once(&f.from).chain((f.link() || f.kind == Kind::Unknown).then_some(&f.to))
        {
            if s != "?"
                && (s == query
                    || short(s) == query
                    || (s == &f.from
                        && query
                            .strip_suffix(short(s))
                            .is_some_and(|prefix| prefix == format!("{}:{}::", f.file, f.line))))
            {
                keys.insert(s.as_str());
            }
        }
    }
    // A default Prisma mapping may spell the logical and physical key identically.
    if keys.len() == 2
        && keys.contains(query)
        && facts.iter().any(|f| {
            f.kind == Kind::Column
                && f.from != query
                && keys.contains(f.from.as_str())
                && f.to == query
        })
    {
        keys.remove(query);
    }
    // A field and a DTO can have the same name. Show the separate
    // declarations for direct lookups without choosing a traversal root.
    if view == "direct" && !query.contains(" /") && (2..=4).contains(&keys.len()) {
        return direct_sites(graph, facts, &keys, view);
    }
    if keys.len() > 1 {
        return Err(Failure {
            reason: "ambiguous",
            message: format!(
                "UNKNOWN ambiguous trace; use a qualified selector: {}",
                keys.iter()
                    .take(4)
                    .map(|k| label(k))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
    }
    let Some(&root) = keys.first() else {
        let mut out = format!(
            "flowchart LR\n  n0[\"UNKNOWN no matching static trace for {} in this snapshot\"]\n",
            label(query)
        );
        write_coverage(&mut out, graph);
        for gap in facts
            .iter()
            .filter(|f| f.kind == Kind::Unknown && f.from == f.file)
            .take(3)
        {
            writeln!(
                out,
                "  %% UNKNOWN {}:{} {}",
                label(&gap.file),
                gap.line,
                label(&gap.note)
            )
            .unwrap();
        }
        return Ok(out);
    };
    if view != "trace" {
        return direct_sites(graph, facts, &keys, view);
    }
    let (forward, more_a) = reach(facts, &keys, false, true);
    let (back, more_b) = reach(facts, &keys, true, true);
    let mut adjacent = BTreeSet::new();
    for f in facts.iter().filter(|f| f.link()) {
        if f.from == root {
            adjacent.insert(f.to.as_str());
        }
        if f.to == root {
            adjacent.insert(f.from.as_str());
        }
    }
    let owners: BTreeSet<_> = adjacent
        .iter()
        .copied()
        .chain([root])
        .filter_map(|s| {
            s.rsplit_once('.')
                .filter(|(file, _)| file.contains("::"))
                .map(|(s, _)| s)
        })
        .collect();
    let mut chosen = Vec::new();
    for f in facts {
        let direct = f.from == root || f.to == root;
        let upstream = back.contains(f.from.as_str()) && back.contains(f.to.as_str());
        let downstream = forward.contains(f.from.as_str());
        if !(direct
            || upstream
            || downstream
            || (f.kind == Kind::Declare && owners.contains(f.from.as_str()))
            || (f.kind == Kind::Unknown && back.contains(f.from.as_str())))
        {
            continue;
        }
        let rank = if direct {
            match f.kind {
                Kind::Declare | Kind::Column => 0,
                Kind::Call | Kind::TypedCall | Kind::Route => 1,
                Kind::Argument | Kind::Return | Kind::Unknown => 4,
                _ => 2,
            }
        } else if (adjacent.contains(f.from.as_str()) || owners.contains(f.from.as_str()))
            && matches!(f.kind, Kind::Declare | Kind::Column)
        {
            3
        } else {
            5
        };
        chosen.push((rank, f));
    }
    chosen.sort_by_key(|(r, _)| *r);
    let mut out = String::from("flowchart LR\n");
    let mut ids = HashMap::from([(root, 0)]);
    writeln!(out, "  n0[\"{}\"]", label(short(root))).unwrap();
    let mut omitted = more_a || more_b;
    let mut edges = HashSet::new();
    for (lines, (_, f)) in chosen.into_iter().enumerate() {
        if lines >= 40 || out.len() > 13000 {
            omitted = true;
            break;
        }
        let kind = if f.kind == Kind::Unknown {
            "UNKNOWN".into()
        } else if f.candidate {
            format!("Candidate {:?} DB identity UNKNOWN", f.kind)
        } else {
            format!("{:?}", f.kind)
        };
        let a = label(short(&f.from));
        let b = label(short(&f.to));
        let note = label(&f.note);
        let file = label(&f.file);
        if a.ends_with("...")
            || b.ends_with("...")
            || file.ends_with("...")
            || note.ends_with("...")
        {
            omitted = true;
        }
        let target = if f.to == f.from || f.to == "?" {
            String::new()
        } else {
            format!(" to {b}")
        };
        writeln!(out, "  %% {file}:{} {kind} {a}{target} {note}", f.line).unwrap();
        if !f.link() || !edges.insert((&f.from, &f.to, f.kind)) {
            continue;
        }
        if ids.len() + 2 > MAX_NODES || edges.len() > MAX_EDGES {
            omitted = true;
            continue;
        }
        for s in [&f.from, &f.to] {
            if !ids.contains_key(s.as_str()) {
                let id = ids.len();
                ids.insert(s.as_str(), id);
                writeln!(out, "  n{id}[\"{}\"]", label(short(s))).unwrap();
            }
        }
        writeln!(
            out,
            "  n{} {}|{kind} L{}| n{}",
            ids[f.from.as_str()],
            if f.candidate { "-.->" } else { "-->" },
            f.line,
            ids[f.to.as_str()]
        )
        .unwrap();
    }
    if omitted {
        out.push_str("  %% UNKNOWN output or depth limit. Narrow focus.\n");
    }
    write_coverage(&mut out, graph);
    out.push_str("  %% Static syntax only. Runtime, implicit columns and completeness unknown.\n");
    if out.len() > 16000 {
        return Err("Trace exceeds 16 KB. Narrow focus.".into());
    }
    Ok(out)
}

// Direct lookup puts each declaration on its node once. Citing a field
// never requires following unrelated callers or reading the whole path.
fn direct_sites(
    graph: &SystemGraph,
    facts: &[codebasecanvas_analyzer::trace::Fact],
    roots: &std::collections::BTreeSet<&str>,
    view: &str,
) -> Result<String, Failure> {
    use codebasecanvas_analyzer::trace::{Kind, short};
    let mut links = Vec::new();
    let mut symbols: Vec<_> = roots.iter().copied().collect();
    let mut written = Vec::new();
    let mut gaps = Vec::new();
    let mut omitted = false;
    for f in facts
        .iter()
        .filter(|f| roots.contains(f.from.as_str()) || roots.contains(f.to.as_str()))
    {
        if f.kind == Kind::Unknown && !f.note.starts_with("written ") {
            gaps.push(f);
            continue;
        }
        let relevant = match f.kind {
            Kind::Unknown => {
                (f.note.starts_with("written call ") && view != "columns")
                    || ((f.note.starts_with("written key ") || f.note.starts_with("written item "))
                        && view != "calls")
            }
            Kind::Call | Kind::TypedCall => view != "columns",
            Kind::Select
            | Kind::Order
            | Kind::Filter
            | Kind::Write
            | Kind::Update
            | Kind::Insert
            | Kind::Delete
            | Kind::Alter => view != "calls",
            _ => false,
        };
        if !relevant {
            continue;
        }
        let other = if roots.contains(f.from.as_str()) {
            f.to.as_str()
        } else {
            f.from.as_str()
        };
        if links.len() + written.len() >= MAX_EDGES
            || (!symbols.contains(&other) && symbols.len() == MAX_NODES)
        {
            omitted = true;
            continue;
        }
        if !symbols.contains(&other) {
            symbols.push(other);
        }
        if f.kind == Kind::Unknown {
            written.push(f);
        } else {
            links.push(f);
        }
    }
    let mut out = String::from("flowchart LR\n");
    write_coverage(&mut out, graph);
    if roots.len() > 1 {
        out.push_str("  %% UNKNOWN ambiguous selector. Separate matches. Qualify by path before traversal.\n");
    }
    let mut declarations = HashMap::new();
    let mut classes = HashMap::new();
    let mut parameters: HashMap<&str, Vec<_>> = HashMap::new();
    for f in facts {
        if f.kind == Kind::Argument
            && !short(&f.from).contains('.')
            && symbols.contains(&f.from.as_str())
            && let Some(name) = f
                .note
                .strip_prefix("parameter ")
                .and_then(|p| p.split_ascii_whitespace().next())
            && let Some(position) =
                f.to.strip_prefix(&f.from)
                    .and_then(|p| p.strip_prefix('#'))
                    .and_then(|n| n.parse::<usize>().ok())
        {
            if position <= 3 {
                parameters
                    .entry(f.from.as_str())
                    .or_default()
                    .push((position, name, f.line));
            } else {
                omitted = true;
            }
        }
        if f.kind == Kind::Declare || f.kind == Kind::Column {
            if f.note == "class" {
                classes.insert(f.from.as_str(), f.line);
            }
            declarations
                .entry(f.from.as_str())
                .and_modify(|entry| *entry = None)
                .or_insert(Some(f));
        }
    }
    let mut ids = HashMap::new();
    for (id, &symbol) in symbols.iter().enumerate() {
        ids.insert(symbol, id);
        let mut title = label(short(symbol));
        if let Some(Some(f)) = declarations.get(symbol) {
            write!(title, " {}:{}", label(&f.file), f.line).unwrap();
            if let Some((owner, _)) = symbol.rsplit_once('.')
                && let Some(line) = classes.get(owner)
            {
                if f.note == "function"
                    && let Some((_, method)) = short(symbol).rsplit_once('.')
                {
                    write!(title, " method {}", label(method)).unwrap();
                }
                write!(title, " class L{line}").unwrap();
            }
            if f.note == "function"
                && let Some(params) = parameters.get(symbol)
            {
                for &(pos, name, line) in params {
                    write!(title, " arg{pos} {} L{line}", label(name)).unwrap();
                }
            }
            if f.note == "interface field" || f.note == "property" {
                write!(title, " {}", f.note).unwrap();
            }
            if f.note.starts_with("property with ") {
                write!(title, " {} UNKNOWN decorator binding", label(&f.note)).unwrap();
            }
            if f.kind == Kind::Column {
                write!(title, " {}", label(&f.note)).unwrap();
                if f.candidate && f.to != short(symbol) {
                    write!(title, " candidate {}", label(&f.to)).unwrap();
                }
            }
        } else {
            title.push_str(" UNKNOWN declaration");
        }
        if title.contains("...") {
            omitted = true;
        }
        writeln!(out, "  n{id}[\"{title}\"]").unwrap();
    }
    if !written.is_empty() {
        // Comments cite two observations. Do not draw even a dotted edge.
        for f in written {
            let written = f.note.trim_start_matches("written ");
            let arrow = written.strip_suffix(" nested arrow callback execution unknown");
            let statement = arrow.unwrap_or(written);
            let inherited = statement.strip_suffix(" UnsupportedConfig");
            let reason = match (inherited.is_some(), arrow.is_some()) {
                (true, true) => {
                    "nested arrow execution and import binding UnsupportedConfig and project ownership"
                }
                (false, true) => "nested arrow callback execution",
                (true, false) => "import binding UnsupportedConfig and project ownership",
                (false, false) => "unverified syntax",
            };
            let note = bounded_label(inherited.unwrap_or(statement), 384);
            omitted |= note.contains("...");
            writeln!(
                out,
                "  %% WRITTEN n{} L{} {note} matching declaration n{} UNKNOWN {reason}",
                ids[f.from.as_str()],
                f.line,
                ids[f.to.as_str()]
            )
            .unwrap();
        }
    } else if links.is_empty() && roots.iter().all(|s| classes.contains_key(s)) {
        out.push_str("  %% Class declaration only. Member sites are indexed by qualified name.\n");
    } else if links.is_empty() {
        writeln!(
            out,
            "  %% UNKNOWN no verified sites for this selector in {view}"
        )
        .unwrap();
    }
    for f in links {
        let mut note = bounded_label(&f.note, 384);
        if f.candidate {
            note.push_str(" candidate DB identity UNKNOWN");
        }
        let evidence = if matches!(f.kind, Kind::Call | Kind::TypedCall) {
            format!("call L{} {note}", f.line)
        } else {
            format!("{note} {} L{} {:?}", f.field_site(), f.line, f.kind)
        };
        if note.contains("...") {
            omitted = true;
        }
        let arrow = if f.candidate { "-.->" } else { "-->" };
        writeln!(
            out,
            "  n{} {arrow}|{evidence}| n{}",
            ids[f.from.as_str()],
            ids[f.to.as_str()]
        )
        .unwrap();
    }
    for f in gaps.iter().take(MAX_NOTES) {
        let site = if roots.len() == 1
            && roots.contains(f.from.as_str())
            && declarations
                .get(f.from.as_str())
                .is_some_and(|d| d.is_some_and(|d| d.file == f.file))
        {
            format!("L{}", f.line)
        } else {
            format!("{}:{}", label(&f.file), f.line)
        };
        let target = if f.to == "?" {
            String::new()
        } else {
            format!(" {}", label(short(&f.to)))
        };
        let reason = bounded_label(&f.note, 220);
        omitted |= reason.contains("...");
        writeln!(out, "  %% UNKNOWN {site}{target} {reason}").unwrap();
    }
    if omitted || gaps.len() > MAX_NOTES {
        out.push_str("  %% UNKNOWN partial output at display limit. Narrow focus.\n");
    }
    if out.len() > 16000 {
        // Escaping changes byte lengths. Nodes precede all references, so
        // a prefix ending at a complete line cannot create a dangling edge.
        const LIMIT: &str = "  %% UNKNOWN partial output at 16 KB. Narrow focus.\n";
        let bytes = out.as_bytes()[..16000 - LIMIT.len()]
            .iter()
            .rposition(|&c| c == b'\n')
            .expect("flowchart header");
        out.truncate(bytes + 1);
        out.push_str(LIMIT);
    }
    Ok(out)
}
