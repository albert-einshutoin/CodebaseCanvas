//! Static reverse reachability, including ownership, never a runtime call trace.
use codebasecanvas_analyzer::{GraphEdge, SystemGraph, is_repository_path};
use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};

// Record minimum distance once, even in import cycles. Keep the edges at
// each traversed layer, so a diagram can explain how a dependent was found.
pub struct Impact<'a> {
    pub distance: HashMap<&'a str, u8>,
    pub edges: Vec<(u8, &'a GraphEdge)>,
    pub truncated: bool,
}

pub fn incoming<'a>(graph: &'a SystemGraph, roots: impl Iterator<Item = &'a str>) -> Impact<'a> {
    let mut distance: HashMap<_, _> = roots.map(|id| (id, 0)).collect();
    let mut edges = Vec::new();
    for depth in 1..=4 {
        let before = distance.len();
        for edge in &graph.edges {
            if distance.get(edge.to.as_str()) == Some(&(depth - 1)) {
                distance.entry(&edge.from).or_insert(depth);
                edges.push((depth, edge));
            }
        }
        if distance.len() == before {
            break;
        }
    }
    let truncated = graph
        .edges
        .iter()
        .any(|e| distance.contains_key(e.to.as_str()) && !distance.contains_key(e.from.as_str()));
    Impact {
        distance,
        edges,
        truncated,
    }
}

// Accept Git's NUL-delimited names only. Git, its filters and repository
// configuration are outside the analyzer's execution boundary.
pub fn changed(graph: &SystemGraph) -> Result<(), String> {
    let mut input = String::new();
    std::io::stdin()
        .take(1_048_577)
        .read_to_string(&mut input)
        .map_err(|_| "Expected UTF-8 Git paths")?;
    let paths: BTreeSet<_> = input
        .strip_suffix('\0')
        .ok_or("Supply git diff --no-renames --name-only -z output on stdin")?
        .split('\0')
        .collect();
    if input.len() > 1_048_576 || paths.len() > 4096 || paths.iter().any(|p| !is_repository_path(p))
    {
        return Err("Expected up to 4096 repository-relative paths within 1 MiB".into());
    }
    let mut unknown = paths.clone();
    let roots = graph.nodes.iter().filter_map(|n| {
        let file = n.file.as_deref()?;
        if !paths.contains(file) {
            return None;
        }
        unknown.remove(file);
        Some(n.id.as_str())
    });
    let result = incoming(graph, roots);
    let mut nodes: Vec<_> = graph
        .nodes
        .iter()
        .filter_map(|n| Some((*result.distance.get(n.id.as_str())?, n)))
        .collect();
    nodes.sort_by_key(|(depth, n)| (*depth, &n.id));
    let affected:Vec<_>=nodes.iter().take(256).map(|(depth,n)|serde_json::json!({
        "depth": depth,"file":n.file,"line":n.line,"symbol":n.qualified_name.as_ref().unwrap_or(&n.name),"kind":n.kind
    })).collect();
    let mut report = serde_json::json!({});
    if let Some(facts) = graph
        .metadata
        .source_index
        .as_ref()
        .and_then(|i| i.trace.as_deref())
    {
        let mut seeds = BTreeSet::new();
        let mut names = BTreeSet::new();
        for f in facts.iter().filter(|f| paths.contains(f.file.as_str())) {
            if f.kind == codebasecanvas_analyzer::trace::Kind::Unknown {
                continue;
            }
            unknown.remove(f.file.as_str());
            seeds.insert(f.from.as_str());
            if f.candidate {
                names.insert(f.to.as_str());
            }
        }
        use codebasecanvas_analyzer::trace::reach;
        let (impacted, limit) = reach(facts, &seeds, true, false);
        let (possible, by_name_limit) = reach(facts, &names, true, true);
        let mut relevant = facts.iter().filter(|f| {
            !f.candidate && (impacted.contains(f.from.as_str()) || paths.contains(f.file.as_str()))
        });
        let mut candidates = facts.iter().filter(|f| {
            (f.candidate && impacted.contains(f.from.as_str()))
                || (possible.contains(f.from.as_str())
                    && (f.candidate || !impacted.contains(f.from.as_str())))
        });
        let trace: Vec<_> = relevant.by_ref().take(256).collect();
        let by_name: Vec<_> = candidates.by_ref().take(256).collect();
        report = serde_json::json!({
            "trace":trace,"traceOmitted":relevant.count(),"traceDepthLimitReached":limit,
            "traceCandidates":by_name,"traceCandidatesOmitted":candidates.count(),"traceCandidatesDepthLimitReached":by_name_limit,
            "traceScope":"Static syntax only. traceCandidates are name matches only. Database identity, runtime dispatch and unobserved dependencies are unknown."
        });
    }
    let standard = serde_json::json!({
        "scope":"Current snapshot only. All declarations in changed files, then incoming edges through depth 4. Deleted or unrecognized files are unknown. Missing edges never establish safety.",
        "changedFiles":paths.len(), "unknownFiles":unknown, "affected":affected,
        "omitted":nodes.len()-affected.len(), "depthLimitReached":result.truncated,
        "diagnostics":graph.diagnostics.len(),
        "errors":graph.diagnostics.iter().filter(|d|d.severity==codebasecanvas_analyzer::Severity::Error).count()
    });
    report
        .as_object_mut()
        .unwrap()
        .extend(standard.as_object().unwrap().clone());
    writeln!(std::io::stdout().lock(), "{report}").map_err(|e| e.to_string())
}
