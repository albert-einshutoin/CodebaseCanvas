//! Separate directed syntax graphs. SCCs do not imply runtime recursion or defects.
use crate::{EdgeKind, SystemGraph, resolver::ImportResolver, trace::Kind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Files,
    Modules,
    Tokens,
    Calls,
    TypedCalls,
}
pub const SCOPES: [Scope; 5] = [
    Scope::Files,
    Scope::Modules,
    Scope::Tokens,
    Scope::Calls,
    Scope::TypedCalls,
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    #[serde(deserialize_with = "index")]
    pub from: usize,
    #[serde(deserialize_with = "index")]
    pub to: usize,
    #[serde(deserialize_with = "crate::integer")]
    pub line: u64,
    pub detail: String,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gap {
    pub file: String,
    #[serde(deserialize_with = "crate::integer")]
    pub line: u64,
    pub reason: String,
}

// Only these diagnostics accompany an observed physical match. A missing
// target or unverified project membership still affects the syntax graph.
const JS_SOURCE: &str =
    "JS specifier paired to physical TypeScript source - runtime target unknown";
const FILE_SOURCE: &str = "UnsupportedConfig - physical file only, compiler target unknown";
const MODULE_SOURCE: &str =
    "UnsupportedConfig - written Module only, decorator and compiler binding unknown";

impl Gap {
    pub fn binding_limit(&self) -> Option<&'static str> {
        match self.reason.as_str() {
            JS_SOURCE => Some("JS specifier paired to TypeScript source"),
            FILE_SOURCE => Some("UnsupportedConfig - physical import"),
            MODULE_SOURCE => Some("UnsupportedConfig - written decorator"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub scope: Scope,
    pub vertices: Vec<String>,
    pub links: Vec<Link>,
    #[serde(deserialize_with = "groups")]
    pub groups: Vec<Vec<usize>>,
    #[serde(deserialize_with = "indices")]
    pub cuts: Vec<usize>,
    pub gaps: Vec<Gap>,
}

// JSON readers agree on integer-valued decimals and exponents.
fn index<'de, D: serde::Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    usize::try_from(crate::integer(d)?).map_err(serde::de::Error::custom)
}
#[derive(Deserialize)]
struct WireIndex(#[serde(deserialize_with = "index")] usize);
fn indices<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<usize>, D::Error> {
    Ok(Vec::<WireIndex>::deserialize(d)?
        .into_iter()
        .map(|x| x.0)
        .collect())
}
fn groups<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Vec<usize>>, D::Error> {
    #[derive(Deserialize)]
    struct Group(#[serde(deserialize_with = "indices")] Vec<usize>);
    Ok(Vec::<Group>::deserialize(d)?
        .into_iter()
        .map(|x| x.0)
        .collect())
}

// The suspended DFS frames and Tarjan's open component stack have different
// lifetimes. Explicit frames keep long dependency chains off the thread stack.
// For articulation points, run the same traversal on a simple undirected
// projection. A root is a cut only if it has multiple DFS children.
fn low_links(adj: &[Vec<usize>], undirected: bool) -> (Vec<Vec<usize>>, Vec<usize>) {
    let n = adj.len();
    let mut seen = vec![0; n];
    let mut low = vec![0; n];
    let mut open = Vec::new();
    let mut active = vec![false; n];
    let mut cuts = vec![false; n];
    let mut groups = Vec::new();
    let mut clock = 0;
    for root in 0..n {
        if seen[root] != 0 {
            continue;
        }
        let mut children = 0;
        let mut frames = vec![(root, 0, usize::MAX)];
        while let Some(&mut (v, i, parent)) = frames.last_mut() {
            if i == 0 {
                clock += 1;
                seen[v] = clock;
                low[v] = clock;
                if !undirected {
                    open.push(v);
                    active[v] = true;
                }
            }
            if let Some(&w) = adj[v].get(i) {
                frames.last_mut().unwrap().1 += 1;
                if seen[w] == 0 {
                    if v == root {
                        children += 1
                    }
                    frames.push((w, 0, v));
                } else if (undirected && w != parent) || active[w] {
                    low[v] = low[v].min(seen[w]);
                }
                continue;
            }
            frames.pop();
            if parent != usize::MAX {
                low[parent] = low[parent].min(low[v]);
                if undirected && parent != root && low[v] >= seen[parent] {
                    cuts[parent] = true
                }
            }
            if !undirected && low[v] == seen[v] {
                let mut group = Vec::new();
                loop {
                    let w = open.pop().expect("DFS root on component stack");
                    active[w] = false;
                    group.push(w);
                    if w == v {
                        break;
                    }
                }
                if group.len() > 1 || adj[v].contains(&v) {
                    group.sort_unstable();
                    groups.push(group);
                }
            }
        }
        if undirected && children > 1 {
            cuts[root] = true
        }
    }
    groups.sort_unstable();
    (groups, (0..n).filter(|&i| cuts[i]).collect())
}

fn components(n: usize, links: &[Link]) -> (Vec<Vec<usize>>, Vec<usize>) {
    let mut adjacency = vec![Vec::new(); n];
    for e in links {
        adjacency[e.from].push(e.to);
    }
    let groups = low_links(&adjacency, false).0;
    for e in links {
        adjacency[e.to].push(e.from);
    }
    let cuts = low_links(&adjacency, true).1;
    (groups, cuts)
}

pub fn file(key: &str) -> &str {
    key.split_once("::").map_or(key, |p| p.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupError {
    Missing,
    Ambiguous,
}

impl Layer {
    pub(crate) fn valid(&self, files: &HashSet<&str>) -> bool {
        let line = |l| l > 0 && l <= 9_007_199_254_740_991;
        let text = |s: &str| !s.is_empty() && s.len() <= 4096 && !s.chars().any(char::is_control);
        let n = self.vertices.len();
        self.vertices.iter().all(|k| {
            text(k)
                && files.contains(file(k))
                && if self.scope == Scope::Files {
                    !k.contains("::")
                } else {
                    k.split_once("::").is_some_and(|(_, name)| !name.is_empty())
                }
        }) && self.vertices.windows(2).all(|a| a[0] < a[1])
            && self
                .links
                .iter()
                .all(|e| e.from < n && e.to < n && line(e.line) && text(&e.detail))
            && self.links.windows(2).all(|a| a[0] < a[1])
            && self
                .gaps
                .iter()
                .all(|g| files.contains(g.file.as_str()) && line(g.line) && text(&g.reason))
            && self.gaps.windows(2).all(|a| a[0] < a[1])
            && {
                let (groups, cuts) = components(n, &self.links);
                groups == self.groups && cuts == self.cuts
            }
    }
    // Every aggregate derived from a mixed layer is a candidate. A shortest
    // path can omit the very edge that made its component provisional.
    pub fn basis(&self) -> &'static str {
        if self.has_written() {
            "candidate - includes written physical matches, compiler binding UNKNOWN"
        } else if self.scope == Scope::TypedCalls {
            "candidate - declared receiver types, runtime dispatch UNKNOWN"
        } else if self.scope == Scope::Tokens {
            "requested token only - provider binding UNKNOWN"
        } else {
            "static syntax only"
        }
    }

    pub fn has_written(&self) -> bool {
        self.links.iter().any(|e| e.detail.starts_with("written "))
    }

    pub fn vertex(&self, name: &str) -> Result<usize, LookupError> {
        if let Ok(i) = self.vertices.binary_search_by(|v| v.as_str().cmp(name)) {
            return Ok(i);
        }
        let mut hits = self
            .vertices
            .iter()
            .enumerate()
            .filter(|(_, v)| crate::trace::short(v) == name);
        let Some((i, _)) = hits.next() else {
            return Err(LookupError::Missing);
        };
        if hits.next().is_some() {
            return Err(LookupError::Ambiguous);
        }
        Ok(i)
    }
    pub fn group_ids(&self) -> Vec<usize> {
        let mut ids: Vec<_> = (0..self.vertices.len()).collect();
        for g in &self.groups {
            for &v in g {
                ids[v] = g[0]
            }
        }
        ids
    }
    pub fn adjacency(&self, reverse: bool) -> Vec<Vec<&Link>> {
        let mut out = vec![vec![]; self.vertices.len()];
        for e in &self.links {
            out[if reverse { e.to } else { e.from }].push(e)
        }
        out
    }
    // Shortest non-empty directed witness, including a loop back to start.
    // Ties are deterministic, not proof that this is the only path.
    pub fn path(&self, start: usize, end: usize) -> Vec<&Link> {
        let edges = self.adjacency(false);
        let mut via = vec![None; edges.len()];
        let mut todo = VecDeque::from([start]);
        while let Some(v) = todo.pop_front() {
            for &e in &edges[v] {
                if e.to == end {
                    let mut path = vec![e];
                    let mut k = v;
                    while k != start {
                        let prev: &Link = via[k].unwrap();
                        path.push(prev);
                        k = prev.from;
                    }
                    path.reverse();
                    return path;
                }
                if e.to != start && via[e.to].is_none() {
                    via[e.to] = Some(e);
                    todo.push_back(e.to);
                }
            }
        }
        Vec::new()
    }
    pub fn affected(&self, roots: impl Iterator<Item = usize>) -> Vec<(usize, usize)> {
        let edges = self.adjacency(true);
        let mut result: Vec<_> = roots.map(|i| (i, 0)).collect();
        let mut seen = vec![false; edges.len()];
        for &(v, _) in &result {
            seen[v] = true;
        }
        let mut pos = 0;
        while pos < result.len() {
            let (v, depth) = result[pos];
            pos += 1;
            for e in &edges[v] {
                if !seen[e.from] {
                    seen[e.from] = true;
                    result.push((e.from, depth + 1));
                }
            }
        }
        result
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FileRequest {
    pub written: bool,
    pub file: String,
    pub line: u64,
    pub spec: String,
    pub type_only: bool,
    pub target: Result<String, String>,
}

pub(crate) fn forward_ref<'a, 'b>(
    resolver: &ImportResolver,
    file: &str,
    expr: &'a oxc_ast::ast::Expression<'b>,
    written: bool,
) -> Option<&'a oxc_ast::ast::Expression<'b>> {
    use oxc_ast::ast::Expression;
    let Expression::CallExpression(call) = expr else {
        return None;
    };
    let Expression::Identifier(fun) = &call.callee else {
        return None;
    };
    let reference = resolver.at_reference(file, fun.span.start)?;
    let imp = resolver.import_for(reference);
    if imp.type_only
        || imp.specifier != "@nestjs/common"
        || imp.exported_name != "forwardRef"
        || !(matches!(
            imp.resolution,
            crate::resolver::Resolution::ExternalSymbol { .. }
        ) || written && reference.written_nest.is_some())
        || call.optional
        || call.type_arguments.is_some()
    {
        return None;
    }
    let [arg] = call.arguments.as_slice() else {
        return None;
    };
    let Expression::ArrowFunctionExpression(arrow) = arg.as_expression()? else {
        return None;
    };
    if arrow.r#async || !arrow.params.items.is_empty() || arrow.params.rest.is_some() {
        return None;
    }
    arrow
        .get_expression()
        .filter(|e| matches!(e, Expression::Identifier(_)))
}

pub(crate) fn attach(
    graph: &mut SystemGraph,
    resolver: &ImportResolver,
    modules: &crate::nestjs_modules::ModuleFindings,
    deferred: &[(String, String, u64)],
) -> Result<(), String> {
    let index = graph
        .metadata
        .source_index
        .as_mut()
        .ok_or("Missing source index")?;
    let facts = index.trace.as_ref().ok_or("Missing calls")?;
    let keys: HashMap<_, _> = graph
        .nodes
        .iter()
        .filter_map(|n| {
            Some((
                n.id.as_str(),
                format!(
                    "{}::{}",
                    n.file.as_deref()?,
                    n.qualified_name.as_ref().unwrap_or(&n.name)
                ),
            ))
        })
        .collect();
    let mut layers = Vec::new();
    for scope in SCOPES {
        let mut names = BTreeSet::new();
        let mut requests = vec![];
        let mut gaps = BTreeSet::new();
        let mut gap = |file: &str, line: u64, why: &str| {
            gaps.insert(Gap {
                file: file.into(),
                line,
                reason: why.into(),
            });
        };
        for d in &graph.diagnostics {
            if let Some(file) = &d.file
                && resolver.source(file).is_some()
                && (d.code == "TS_IMPORT_PARSEINCOMPLETE"
                    || scope == Scope::Tokens && d.code.starts_with("unsupported_di_"))
            {
                gap(file, d.line.unwrap_or(1), &d.code);
            }
        }
        match scope {
            Scope::Files => {
                for (path, _) in resolver.sources() {
                    if resolver.failed_sources.contains(path) {
                        continue;
                    }
                    if path.len() > 4096 {
                        gap(path, 1, "file path cannot be represented as a cycle key");
                    } else {
                        names.insert(path);
                    }
                }
                for r in &resolver.relative_files {
                    if r.spec.len() > 2048 || r.spec.chars().any(char::is_control) {
                        gap(&r.file, r.line, "unsafe or oversized import spelling");
                        continue;
                    }
                    match &r.target {
                        Ok(path) => {
                            if r.written {
                                gap(
                                    &r.file,
                                    r.line,
                                    if r.spec.ends_with(".js") {
                                        JS_SOURCE
                                    } else {
                                        FILE_SOURCE
                                    },
                                );
                            }
                            requests.push((
                                r.file.as_str(),
                                path.as_str(),
                                r.line,
                                format!(
                                    "{}{} {}",
                                    if r.written { "written " } else { "" },
                                    if r.type_only { "type import" } else { "import" },
                                    r.spec
                                ),
                            ));
                        }
                        Err(reason) => gap(
                            &r.file,
                            r.line,
                            &format!("relative import {} {reason}", r.spec),
                        ),
                    }
                }
            }
            Scope::Modules => {
                let declarations = || {
                    modules.modules.iter().chain(
                        modules
                            .written
                            .iter()
                            .filter(|m| resolver.written_sources.contains(&m.site.file)),
                    )
                };
                for m in &modules.written {
                    if !resolver.written_sources.contains(&m.site.file) {
                        gap(
                            &m.site.file,
                            m.site.line,
                            "UnsupportedConfig - written Module outside verified project scope",
                        );
                    }
                }
                let written: HashSet<_> = modules
                    .written
                    .iter()
                    .map(|m| m.module_id.as_str())
                    .collect();
                for module in declarations() {
                    if let Some(key) = keys.get(module.module_id.as_str()) {
                        names.insert(key.as_str());
                    }
                }
                for m in declarations() {
                    let Some(a) = keys.get(m.module_id.as_str()) else {
                        continue;
                    };
                    let physical = written.contains(m.module_id.as_str());
                    if physical {
                        gap(&m.site.file, m.site.line, MODULE_SOURCE);
                    }
                    for (target, line, detail) in &m.syntax {
                        if let Some(b) = keys.get(target.as_str())
                            && names.contains(b.as_str())
                        {
                            let prefix = if !detail.starts_with("written ")
                                && (physical || written.contains(target.as_str()))
                            {
                                "written "
                            } else {
                                ""
                            };
                            requests.push((
                                a.as_str(),
                                b.as_str(),
                                *line,
                                format!("{prefix}{detail}"),
                            ));
                        }
                    }
                    for &i in &m.import_diagnostics {
                        let d = &m.diagnostics[i];
                        let reason = if d.code == "unsupported_module_forward_ref" {
                            "forwardRef registration unverified - syntax links only"
                        } else {
                            &d.code
                        };
                        gap(&m.site.file, d.line.unwrap_or(m.site.line), reason);
                    }
                }
            }
            Scope::Tokens => {
                for n in &graph.nodes {
                    if n.kind.class_like()
                        && let Some(key) = keys.get(n.id.as_str())
                    {
                        names.insert(key.as_str());
                    }
                }
                let mut add = |a: &str, b: &str, line: u64, detail: &str| {
                    if let (Some(x), Some(y)) = (keys.get(a), keys.get(b))
                        && names.contains(x.as_str())
                        && names.contains(y.as_str())
                    {
                        requests.push((x.as_str(), y.as_str(), line, detail.to_owned()));
                    }
                };
                for e in &graph.edges {
                    if e.kind == EdgeKind::Injects {
                        for ev in &e.evidence {
                            if let Some(l) = ev.line {
                                add(&e.from, &e.to, l, "direct");
                            }
                        }
                    }
                }
                for (a, b, l) in deferred {
                    add(a, b, *l, "forwardRef");
                }
            }
            Scope::Calls | Scope::TypedCalls => {
                for f in facts.iter().filter(|f| resolver.source(&f.file).is_some()) {
                    match f.kind {
                        Kind::Declare if f.note == "function" => {
                            names.insert(f.from.as_str());
                        }
                        Kind::Call | Kind::TypedCall
                            if !f.candidate
                                && (scope == Scope::TypedCalls || f.kind == Kind::Call) =>
                        {
                            names.insert(&f.from);
                            names.insert(&f.to);
                            requests.push((
                                f.from.as_str(),
                                f.to.as_str(),
                                f.line,
                                format!("{:?} {}", f.kind, f.note),
                            ));
                        }
                        Kind::Unknown => gap(&f.file, f.line, &f.note),
                        _ => {}
                    }
                }
            }
        }
        names.retain(|name| {
            if resolver.failed_sources.contains(file(name)) {
                return false;
            }
            if name.len() <= 4096 && resolver.source(file(name)).is_some() {
                return true;
            }
            if resolver.source(file(name)).is_some() {
                gap(file(name), 1, "ambiguous or oversized cycle key");
            }
            false
        });
        let vertices: Vec<_> = names.into_iter().map(str::to_owned).collect();
        let ids: HashMap<_, _> = vertices
            .iter()
            .enumerate()
            .map(|(i, v)| (v.as_str(), i))
            .collect();
        let mut links: Vec<_> = requests
            .into_iter()
            .filter_map(|(a, b, line, detail)| {
                Some(Link {
                    from: *ids.get(a)?,
                    to: *ids.get(b)?,
                    line,
                    detail,
                })
            })
            .collect();
        links.sort_unstable();
        links.dedup();
        let (groups, cuts) = components(vertices.len(), &links);
        layers.push(Layer {
            scope,
            vertices,
            links,
            groups,
            cuts,
            gaps: gaps.into_iter().collect(),
        });
    }
    index.cycles = Some(layers);
    graph.schema_version = crate::SchemaVersion::V014;
    graph.validate()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(from: usize, to: usize) -> Link {
        Link {
            from,
            to,
            line: 1,
            detail: "test".into(),
        }
    }

    #[test]
    fn exhaustive_four_node_graphs_match_reachability_and_vertex_removal() {
        let pairs: Vec<_> = (0..4)
            .flat_map(|a| (0..4).filter(move |&b| a != b).map(move |b| link(a, b)))
            .collect();
        for mask in 0..1 << pairs.len() {
            let edges: Vec<_> = pairs
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, e)| e.clone())
                .collect();
            let (groups, cuts) = components(4, &edges);
            let closure = |removed: Option<usize>, both: bool| {
                let mut reach = [[false; 4]; 4];
                for e in &edges {
                    if removed != Some(e.from) && removed != Some(e.to) {
                        reach[e.from][e.to] = true;
                        if both {
                            reach[e.to][e.from] = true;
                        }
                    }
                }
                for k in 0..4 {
                    for i in 0..4 {
                        for j in 0..4 {
                            reach[i][j] |= reach[i][k] && reach[k][j];
                        }
                    }
                }
                reach
            };
            let all = closure(None, false);
            let weak = closure(None, true);
            for (i, row) in all.iter().enumerate() {
                for (j, &reachable) in row.iter().enumerate() {
                    assert_eq!(
                        groups.iter().any(|g| g.contains(&i) && g.contains(&j)),
                        reachable && all[j][i]
                    );
                }
                let minus = closure(Some(i), true);
                let cut = (0..4)
                    .any(|a| (a + 1..4).any(|b| a != i && b != i && weak[a][b] && !minus[a][b]));
                assert_eq!(cuts.contains(&i), cut);
            }
        }
    }
    #[test]
    fn wire_accepts_integer_values_but_not_fractional_indices() {
        let data = r#"{"scope":"files","vertices":["a.ts"],"links":[{"from":0.0,"to":0e0,"line":1,"detail":"import"}],"groups":[[0.0]],"cuts":[],"gaps":[]}"#;
        assert!(
            serde_json::from_str::<Layer>(data)
                .unwrap()
                .valid(&HashSet::from(["a.ts"]))
        );
        assert!(serde_json::from_str::<Layer>(&data.replace("0.0", "0.1")).is_err());
    }

    #[test]
    fn deep_chain_loop_and_parallel_requests() {
        let n = 50000;
        let mut edges: Vec<_> = (1..n).map(|v| link(v - 1, v)).collect();
        edges.extend([link(0, 0), link(0, 1)]);
        let (groups, cuts) = components(n, &edges);
        assert_eq!(groups, vec![vec![0]]);
        assert_eq!(cuts.len(), n - 2);
        edges.push(link(n - 1, 0));
        let (groups, cuts) = components(n, &edges);
        assert!(cuts.is_empty());
        assert_eq!(groups, vec![(0..n).collect::<Vec<_>>()]);
    }
}
