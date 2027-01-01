use super::{CycleDetail, Failure, MAX_EDGES, MAX_NODES, bounded_label, write_coverage};
use codebasecanvas_analyzer::{
    SystemGraph,
    cycles::{Layer, Link, LookupError, Scope, file},
};
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
};

fn safe(s: &str) -> String {
    bounded_label(s, 260)
}
fn title(scope: Scope) -> &'static str {
    match scope {
        Scope::Files => {
            "Static relative imports incl. type-only and side effects, excluding re-exports. L marks the import string"
        }
        Scope::Modules => {
            "NestJS Module imports - direct and forwardRef, excluding re-exports. L marks the referenced class identifier"
        }
        Scope::Tokens => "Requested injection tokens. Actual providers UNKNOWN",
        Scope::Calls => "Direct function calls only. Runtime recursion UNKNOWN",
        Scope::TypedCalls => {
            "Candidate calls including declared receiver types. Runtime dispatch UNKNOWN"
        }
    }
}

fn issue(out: &mut String, l: &Layer, root: Option<usize>, end: Option<usize>, limit: usize) {
    let mut bindings = BTreeMap::new();
    for gap in &l.gaps {
        if let Some(reason) = gap.binding_limit() {
            let (count, first) = bindings.entry(reason).or_insert((0, gap));
            *count += 1;
            if gap.file != first.file && root.is_some_and(|v| file(&l.vertices[v]) == gap.file) {
                *first = gap;
            }
        }
    }
    let n = l.gaps.len() - bindings.values().map(|(count, _)| *count).sum::<usize>();
    let syntax = || l.gaps.iter().filter(|g| g.binding_limit().is_none());
    // Give both endpoints a diagnostic before filling the remaining space.
    let mut chosen = Vec::new();
    for v in [root, end].into_iter().flatten() {
        if let Some(gap) = syntax().find(|g| g.file == file(&l.vertices[v]))
            && !chosen.contains(&gap)
        {
            chosen.push(gap);
        }
    }
    for gap in syntax() {
        if chosen.len() >= limit {
            break;
        }
        if !chosen.contains(&gap) {
            chosen.push(gap);
        }
    }
    let shown = chosen.len();
    for gap in chosen {
        writeln!(
            out,
            "  %% UNKNOWN {}:{} {}",
            safe(&gap.file),
            gap.line,
            safe(&gap.reason)
        )
        .unwrap();
    }
    if n > shown {
        writeln!(
            out,
            "  %% UNKNOWN {} additional gaps in this layer",
            n - shown
        )
        .unwrap();
    }
    // Keep binding uncertainty separate from unobserved syntax. Group
    // repeated limits without dropping the example at either endpoint.
    for (reason, (count, first)) in bindings {
        let mut sites = format!("{}:{}", safe(&first.file), first.line);
        if let Some(v) = end
            && file(&l.vertices[v]) != first.file
            && let Some(other) = l
                .gaps
                .iter()
                .find(|g| g.file == file(&l.vertices[v]) && g.binding_limit() == Some(reason))
        {
            write!(sites, " / {}:{}", safe(&other.file), other.line).unwrap();
        }
        writeln!(
            out,
            "  %% UNKNOWN binding only - {reason} (distinct file:line locations = {count}) {sites}"
        )
        .unwrap();
    }
}

fn path(out: &mut String, l: &Layer, links: &[&Link], reverse: bool, compact: bool) {
    if !compact && matches!(l.scope, Scope::Files | Scope::Modules) {
        out.push_str("  %% Node = project path or path::class. Arrow = source spelling and citation. Steps below follow traversal order.\n");
    }
    let mut named = HashSet::new();
    for i in 0..links.len() {
        let e = links[if reverse { links.len() - 1 - i } else { i }];
        let (a, b) = if reverse {
            (e.to, e.from)
        } else {
            (e.from, e.to)
        };
        if i >= MAX_EDGES || named.len() >= MAX_NODES && !named.contains(&b) {
            out.push_str("  %% UNKNOWN partial path at display limit\n");
            break;
        }
        for v in [a, b] {
            if named.insert(v) {
                writeln!(out, "  n{v}[\"{}\"]", safe(&l.vertices[v])).unwrap();
            }
        }
        writeln!(out, "  n{a} -->|{} L{}| n{b}", safe(&e.detail), e.line).unwrap();
        if !compact && matches!(l.scope, Scope::Files | Scope::Modules) {
            writeln!(
                out,
                "  %% Step {} reaches {} - cited at {}:{}",
                i + 1,
                safe(&l.vertices[b]),
                safe(file(&l.vertices[e.from])),
                e.line
            )
            .unwrap();
        }
    }
}

fn collapsed(out: &mut String, l: &Layer, root: Option<usize>) {
    let ids = l.group_ids();
    let groups: BTreeMap<_, _> = l.groups.iter().map(|g| (g[0], g)).collect();
    let focus = root.map(|v| ids[v]);
    let mut seen = HashSet::new();
    let mut edges = HashSet::new();
    let mut omitted = false;
    let mut node = |v: usize, out: &mut String| {
        if seen.contains(&v) {
            return true;
        }
        if seen.len() >= MAX_NODES {
            return false;
        }
        seen.insert(v);
        let name = groups.get(&v).map_or_else(
            || safe(&l.vertices[v]),
            |g| {
                let example = g
                    .iter()
                    .take(3)
                    .map(|&u| safe(&l.vertices[u]))
                    .collect::<Vec<_>>()
                    .join(" / ");
                format!(
                    "SCC {} members {}{}",
                    g.len(),
                    example,
                    if g.len() > 3 { " ..." } else { "" }
                )
            },
        );
        writeln!(out, "  n{v}[\"{name}\"]").unwrap();
        true
    };
    if let Some(v) = focus {
        node(v, out);
    }
    for e in &l.links {
        let (a, b) = (ids[e.from], ids[e.to]);
        if a == b || focus.is_some_and(|v| v != a && v != b) || !edges.insert((a, b)) {
            continue;
        }
        if edges.len() > MAX_EDGES || !node(a, out) || !node(b, out) {
            omitted = true;
            break;
        }
        writeln!(
            out,
            "  n{a} -->|example {} L{}| n{b}",
            safe(&e.detail),
            e.line
        )
        .unwrap();
        writeln!(
            out,
            "  %% example {} L{} to {}",
            safe(&l.vertices[e.from]),
            e.line,
            safe(&l.vertices[e.to])
        )
        .unwrap();
    }
    if focus.is_none() {
        for (v, &id) in ids.iter().enumerate() {
            if id == v && !node(v, out) {
                omitted = true;
                break;
            }
        }
    }
    if omitted {
        out.push_str("  %% UNKNOWN partial condensed graph at display limit\n");
    }
}

pub(super) fn diagram(
    g: &SystemGraph,
    focus: Option<&str>,
    view: &str,
    detail: CycleDetail,
) -> Result<String, Failure> {
    let layers = g
        .metadata
        .source_index
        .as_ref()
        .and_then(|i| i.cycles.as_ref())
        .ok_or("Missing cycle index")?;
    let mut out = "flowchart LR\n".to_string();
    // Keep evidence in traversal order. Reserve space for the independent
    // coverage report, including when a long path has to be truncated.
    let compact = detail != CycleDetail::Full;
    let mut diagnostics = String::new();
    write_coverage(if compact { &mut diagnostics } else { &mut out }, g);
    let mut q = focus.unwrap_or("").trim();
    let explicit = [
        ("modules:", Scope::Modules),
        ("tokens:", Scope::Tokens),
        ("files:", Scope::Files),
        ("calls:", Scope::Calls),
        ("typed:", Scope::TypedCalls),
    ]
    .into_iter()
    .find_map(|(prefix, scope)| {
        q.strip_prefix(prefix).map(|s| {
            q = s;
            scope
        })
    });
    let (root, end) = if view == "cycle-impact" {
        q.split_once(" -> ")
            .map_or((q, None), |(a, b)| (a.trim(), Some(b.trim())))
    } else {
        (q, None)
    };
    let scope = explicit.or_else(|| {
        if root.is_empty() {
            return None;
        }
        // Module classes also occur as tokens. Direct calls are contained in
        // the typed layer. Prefer their narrower scopes and retain ambiguity.
        [Scope::Files, Scope::Modules, Scope::Calls, Scope::Tokens]
            .into_iter()
            .find(|&s| {
                layers
                    .iter()
                    .any(|l| l.scope == s && l.vertex(root) != Err(LookupError::Missing))
            })
            .or(Some(if root.ends_with("Module") {
                Scope::Modules
            } else if root.ends_with(".ts") || root.ends_with(".tsx") {
                Scope::Files
            } else {
                Scope::Calls
            }))
    });
    if scope.is_none() && view == "cycles" {
        for (i, l) in layers.iter().enumerate() {
            writeln!(
                out,
                "  n{i}[\"{:?} - {} - {} cyclic groups / {} unknown diagnostics\"]",
                l.scope,
                l.basis(),
                l.groups.len(),
                l.gaps.len()
            )
            .unwrap();
            writeln!(out, "  %% {}", title(l.scope)).unwrap();
            issue(&mut out, l, None, None, 1);
            for group in l.groups.iter().take(3) {
                writeln!(
                    out,
                    "  %% {} members starting at {}",
                    group.len(),
                    safe(&l.vertices[group[0]])
                )
                .unwrap();
            }
        }
    } else {
        let l = layers
            .iter()
            .find(|l| l.scope == scope.unwrap_or(Scope::Files))
            .ok_or("Missing layer")?;
        if compact && matches!(l.scope, Scope::Files | Scope::Modules) {
            let what = if l.scope == Scope::Files {
                "Relative imports incl types and side effects. No reexports. L on string"
            } else {
                "NestJS Module imports (direct or forwardRef). No re-exports. L on class reference"
            };
            writeln!(out, "  %% {what}").unwrap();
        } else {
            writeln!(out, "  %% {}", title(l.scope)).unwrap();
        }
        let select = |name: &str| {
            l.vertex(name).map_err(|why| {
                let (reason, detail) = match why {
                    LookupError::Ambiguous => {
                        ("ambiguous", "multiple matches, qualify by path::symbol")
                    }
                    LookupError::Missing => ("no_match", "no matching declaration or file"),
                };
                Failure {
                    reason,
                    message: format!("UNKNOWN {} {} in {:?}", safe(name), detail, l.scope),
                }
            })
        };
        if end.is_some_and(|s| s.is_empty() || s.contains(" -> "))
            || end.is_some() && root.is_empty()
        {
            return Err("Expected one changed target and one dependent".into());
        }
        let v = if root.is_empty() {
            None
        } else {
            Some(select(root)?)
        };
        let basis = l.basis();
        if compact && l.has_written() {
            out.push_str("  %% Written edges cite AST and physical files. Distances refer to this syntax graph.\n");
            diagnostics.push_str("  %% UNKNOWN compiler binding - layer is a candidate\n");
        } else if !compact || basis != "static syntax only" {
            writeln!(out, "  %% Basis - {basis}").unwrap();
            if l.has_written() {
                out.push_str("  %% Written steps cite actual source syntax and unique physical file matches. The candidate qualification concerns bindings.\n");
            }
        }
        let end = end.map(select).transpose()?;
        if compact {
            issue(&mut diagnostics, l, v, end, 1);
        } else {
            issue(&mut out, l, v, end, 3);
        }
        match view {
            "condensed" => collapsed(&mut out, l, v),
            "cuts" => {
                out.push_str("  %% Articulation points of the undirected projection. Runtime bottleneck UNKNOWN\n");
                let cuts: Vec<_> = l
                    .cuts
                    .iter()
                    .filter(|&&i| v.is_none_or(|v| v == i))
                    .collect();
                writeln!(
                    out,
                    "  %% {} observed articulation points in selection",
                    cuts.len()
                )
                .unwrap();
                for &&i in cuts.iter().take(MAX_NODES) {
                    writeln!(out, "  n{i}[\"{}\"]", safe(&l.vertices[i])).unwrap();
                }
                if cuts.len() > MAX_NODES {
                    out.push_str("  %% UNKNOWN partial list at display limit\n")
                }
            }
            _ => {
                let v = v.ok_or("A file or symbol is required")?;
                if view == "cycles" {
                    let links = l.path(v, v);
                    if links.is_empty() {
                        writeln!(out, "  n{v}[\"{}\"]", safe(&l.vertices[v])).unwrap();
                        out.push_str("  %% UNKNOWN no return path observed in indexed syntax\n");
                    } else {
                        let group = l
                            .groups
                            .iter()
                            .find(|g| g.binary_search(&v).is_ok())
                            .ok_or("Inconsistent cycle index")?;
                        writeln!(out,"  %% {} SCC members. Shortest cycle - {} edges. L in arrow source file",group.len(),links.len()).unwrap();
                        path(&mut out, l, &links, false, compact);
                        if detail == CycleDetail::Path && group.len() > links.len() {
                            writeln!(
                                out,
                                "  %% Other members omitted (path only) - {}",
                                group.len() - links.len()
                            )
                            .unwrap();
                        } else if group.len() > links.len() {
                            let mut members = group.iter().filter(|&&u| {
                                !compact || !links.iter().take(MAX_NODES).any(|e| e.from == u)
                            });
                            let names = members
                                .by_ref()
                                .take(MAX_NODES)
                                .map(|&u| safe(&l.vertices[u]))
                                .collect::<Vec<_>>()
                                .join(" / ");
                            writeln!(
                                out,
                                "  %% {} {}{}",
                                if compact {
                                    "Other SCC members"
                                } else {
                                    "Members"
                                },
                                names,
                                if members.next().is_some() {
                                    " ... (display limit)"
                                } else {
                                    ""
                                }
                            )
                            .unwrap();
                        }
                    }
                } else if let Some(w) = end {
                    if v == w {
                        writeln!(
                            out,
                            "  n{v}[\"{} - changed root depth 0\"]",
                            safe(&l.vertices[v])
                        )
                        .unwrap();
                    } else {
                        let links = l.path(w, v);
                        if links.is_empty() {
                            writeln!(out,"  %% UNKNOWN no dependency path from {} to changed {} in indexed syntax",safe(&l.vertices[w]),safe(&l.vertices[v])).unwrap();
                        } else {
                            writeln!(out,"  %% Changed n{v}. Affected n{w}. Shortest impact - {} edges to dependents. L in arrow destination file",links.len()).unwrap();
                            path(&mut out, l, &links, true, compact);
                        }
                    }
                } else {
                    let affected = l.affected(std::iter::once(v));
                    writeln!(
                        out,
                        "  %% {} other reachable dependents. Minimum distance from change",
                        affected.len() - 1
                    )
                    .unwrap();
                    for &(i, d) in affected.iter().take(MAX_NODES) {
                        writeln!(out, "  n{i}[\"{} depth {d}\"]", safe(&l.vertices[i])).unwrap();
                    }
                    if affected.len() > MAX_NODES {
                        out.push_str("  %% UNKNOWN partial list at display limit\n");
                    }
                }
            }
        }
    }
    if out.contains("...") || diagnostics.contains("...") {
        out.push_str("  %% UNKNOWN possible label or member truncation\n");
    }
    if out.len() + diagnostics.len() > 16000 {
        let limit = 15900usize
            .checked_sub(diagnostics.len())
            .ok_or("Cycle diagnostics exceed display limit")?;
        let at = out.as_bytes()[..limit]
            .iter()
            .rposition(|&b| b == b'\n')
            .ok_or("Cycle diagram exceeds display limit")?;
        out.truncate(at + 1);
        out.push_str("  %% UNKNOWN partial output at 16 KB\n");
    }
    out.push_str(&diagnostics);
    Ok(out)
}
