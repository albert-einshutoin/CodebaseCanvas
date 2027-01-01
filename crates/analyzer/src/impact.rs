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
pub fn changed(snapshot: &codebasecanvas_analyzer::pipeline::Snapshot) -> Result<(), String> {
    let graph = &snapshot.analysis.graph;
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
    if let Some(layers) = graph
        .metadata
        .source_index
        .as_ref()
        .and_then(|i| i.cycles.as_ref())
    {
        report["cycleScope"] = serde_json::json!(
            "All reachable indexed dependents by layer, minimum reverse edge distance. Components use a representative key. Written matches are physical only. Typed calls are candidates. Gaps, deleted paths and runtime effects remain unknown."
        );
        report["cycleImpact"]=serde_json::Value::Array(layers.iter().map(|layer|{
            let basis=layer.basis();
            let impacted=layer.affected(layer.vertices.iter().enumerate().filter_map(|(v,k)|{
                let path=codebasecanvas_analyzer::cycles::file(k);
                paths.contains(path).then(||{unknown.remove(path);v})
            }));
            let groups=layer.group_ids();
            let hits:Vec<_>=impacted.iter().take(256).map(|&(v,depth)|serde_json::json!({
                "basis":basis,"symbol":layer.vertices[v],"depth":depth,"component":layer.vertices[groups[v]]
            })).collect();
            serde_json::json!({"scope":layer.scope,"basis":basis,"affected":hits,"omitted":impacted.len()-hits.len(),
                "unknown":layer.gaps.iter().take(16).collect::<Vec<_>>(),"unknownOmitted":layer.gaps.len().saturating_sub(16)})
        }).collect());
    }
    // A partial AST can still supply declarations. Only the resolver knows
    // which changed inputs failed to produce a complete file vertex.
    unknown.extend(
        paths
            .iter()
            .copied()
            .filter(|p| snapshot.failed_sources.contains(*p)),
    );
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

// Read a captured graph, never execute Git, checkout another tree or follow
// any paths mentioned in the baseline. A split/merge changes both sets.
pub fn diff(current: &SystemGraph) -> Result<(), String> {
    use codebasecanvas_analyzer::cycles::Layer;
    use serde_json::json;
    const LIMIT: u64 = 64 * 1024 * 1024;
    let mut text = String::new();
    std::io::stdin()
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(|_| "Expected UTF-8 baseline")?;
    if text.len() as u64 > LIMIT {
        return Err("Baseline exceeds 64 MiB".into());
    }
    let before = SystemGraph::from_json(&text)?;
    fn layers(g: &SystemGraph) -> Result<&[Layer], String> {
        g.metadata
            .source_index
            .as_ref()
            .and_then(|i| i.cycles.as_deref())
            .ok_or("Expected a --cycles graph".into())
    }
    fn groups(l: &Layer) -> BTreeSet<Vec<&str>> {
        l.groups
            .iter()
            .map(|g| g.iter().map(|&v| l.vertices[v].as_str()).collect())
            .collect()
    }
    fn delta(a: &BTreeSet<Vec<&str>>, b: &BTreeSet<Vec<&str>>) -> serde_json::Value {
        let mut diff = a.difference(b);
        let groups: Vec<_> = diff
            .by_ref()
            .take(64)
            .map(|g| json!({"members":&g[..g.len().min(64)],"size":g.len()}))
            .collect();
        json!({"groups":groups,"omitted":diff.count()})
    }
    let result:Vec<_>=layers(&before)?.iter().zip(layers(current)?).map(|(old,new)|{
        let a=groups(old);
        let b=groups(new);
        json!({"scope":new.scope,"added":delta(&b,&a),"noLongerObserved":delta(&a,&b),
            "beforeBasis":old.basis(),"afterBasis":new.basis(),"beforeUnknown":old.gaps.len(),"afterUnknown":new.gaps.len(),
            "beforeExamples":old.gaps.iter().take(8).collect::<Vec<_>>(),"afterExamples":new.gaps.iter().take(8).collect::<Vec<_>>()})
    }).collect();
    let report = json!({"basis":"Static cyclic member sets by file and symbol. Renames, splits, coverage or analyzer changes can change sets. Missing groups do not prove a fix.",
        "beforeVersion":before.metadata.analyzer_version,"afterVersion":current.metadata.analyzer_version,
        "beforeDiagnostics":before.diagnostics.len(),"afterDiagnostics":current.diagnostics.len(),"layers":result});
    writeln!(std::io::stdout().lock(), "{report}").map_err(|e| e.to_string())
}
