//! Opt-in source facts. Each hop describes a written relationship, never runtime dispatch.
use crate::{
    EdgeKind, SystemGraph,
    discovery::{self, RepositoryRoot},
    resolver::ImportResolver,
    source_index::{FileDigest, SourceIndex, digest},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};
mod ruby;
mod sql;
mod ts;

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Declare,
    Route,
    Call,
    Inject,
    Argument,
    Return,
    Column,
    Relation,
    Select,
    Filter,
    Order,
    Insert,
    Update,
    Delete,
    Alter,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub file: String,
    #[serde(deserialize_with = "crate::integer")]
    pub line: u64,
    pub kind: Kind,
    pub from: String,
    pub to: String,
    pub note: String,
}
impl Fact {
    pub(crate) fn valid(&self) -> bool {
        self.line > 0
            && self.line <= 9_007_199_254_740_991
            && [&self.from, &self.to, &self.note]
                .into_iter()
                .all(|s| !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control))
    }
    pub fn link(&self) -> bool {
        !matches!(self.kind, Kind::Unknown | Kind::Declare | Kind::Inject) && self.from != self.to
    }
}
pub fn short(key: &str) -> &str {
    key.rsplit_once("::").map_or(key, |(_, v)| v)
}
pub(crate) fn ident(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[derive(Default)]
pub(crate) struct Trace {
    facts: Vec<Fact>,
    files: Vec<FileDigest>,
    pub(crate) models: BTreeSet<String>,
    exports: BTreeSet<String>,
    instance_methods: BTreeSet<String>,
}
impl Trace {
    pub(crate) fn fingerprint(&mut self, file: &str, bytes: &[u8]) {
        self.files.push(FileDigest {
            file: file.into(),
            sha256: digest(bytes),
        });
    }
    pub(crate) fn add(
        &mut self,
        file: &str,
        line: u64,
        kind: Kind,
        from: &str,
        to: &str,
        note: &str,
    ) {
        let mut f = Fact {
            file: file.into(),
            line,
            kind,
            from: from.into(),
            to: to.into(),
            note: note.into(),
        };
        if !f.valid() {
            f.from = "?".into();
            f.to = "?".into();
            f.kind = Kind::Unknown;
            f.note = "unsupported or oversized trace symbol".into();
        }
        self.facts.push(f);
    }
    pub(crate) fn unknown(&mut self, file: &str, line: u64, from: &str, reason: &str) {
        self.add(file, line, Kind::Unknown, from, "?", reason)
    }

    pub(crate) fn finish(
        mut self,
        root: &RepositoryRoot,
        resolver: &ImportResolver,
        index: &mut SourceIndex,
    ) -> Result<(), String> {
        for (file, source) in resolver.sources() {
            ts::collect(&mut self, resolver, file, source);
        }
        let (paths, issues) = discovery::discover_trace(root)?;
        if issues.iter().any(|d| d.severity == crate::Severity::Error) {
            return Err("Trace discovery incomplete".into());
        }
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_ruby::LANGUAGE.into())
            .map_err(|_| "Cannot initialize Ruby grammar")?;
        for file in paths {
            let path = root.resolve(&file)?;
            if root.relative_path(&path)? != file || !path.is_file() {
                return Err("Trace source changed".into());
            }
            let mut options = std::fs::OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(
                    (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32,
                );
            }
            let mut data = Vec::new();
            let input = options
                .open(path)
                .map_err(|_| format!("Cannot open {file}"))?;
            if !input.metadata().is_ok_and(|m| m.is_file()) {
                return Err("Trace input not a regular file".into());
            }
            input
                .take(4_194_305)
                .read_to_end(&mut data)
                .map_err(|_| format!("Cannot read {file}"))?;
            if data.len() > 4_194_304 {
                return Err(format!("Trace input exceeds 4 MiB: {file}"));
            }
            self.fingerprint(&file, &data);
            match std::str::from_utf8(&data) {
                Ok(source) if file.ends_with(".sql") => {
                    sql::collect(&mut self, &file, 1, &file, source)
                }
                Ok(source) => ruby::collect(&mut self, &mut parser, &file, source)?,
                Err(_) => self.unknown(&file, 1, &file, "non UTF-8 input"),
            }
        }
        // Validate links after the entire snapshot, including files that sort after their callers.
        let mut declared = BTreeMap::new();
        for f in &self.facts {
            if f.kind == Kind::Declare {
                *declared.entry(f.from.clone()).or_insert(0) += 1;
            }
        }
        let mut invalid = BTreeSet::new();
        for f in &mut self.facts {
            if f.kind == Kind::Call
                && (declared.get(&f.to) != Some(&1)
                    || declared.get(&f.from) != Some(&1)
                    || (f.note.starts_with("import ") && !self.exports.contains(&f.to))
                    || (f.note.starts_with("this.") && !self.instance_methods.contains(&f.to)))
            {
                invalid.insert((f.from.clone(), f.to.clone()));
                f.kind = Kind::Unknown;
                f.note = format!("{} unresolved or ambiguous declaration", f.note);
            }
        }
        self.facts.retain(|f| {
            if !matches!(f.kind, Kind::Argument | Kind::Return) {
                return true;
            }
            let target = f.to.split_once('#').map_or(f.to.as_str(), |(s, _)| s);
            let source = f.from.split_once('#').map_or(f.from.as_str(), |(s, _)| s);
            !invalid.contains(&(source.to_owned(), target.to_owned()))
        });
        index.files.append(&mut self.files);
        index.files.sort_by(|a, b| a.file.cmp(&b.file));
        index.trace = Some(self.facts);
        Ok(())
    }
}

// Carry over only graph-validated handlers and same-owner direct calls.
// Retain existing same-class coverage counters and edge invariants.
pub(crate) fn connect(graph: &mut SystemGraph) -> Result<(), String> {
    let nodes: BTreeMap<_, _> = graph.nodes.iter().map(|n| (&n.id, n)).collect();
    let mut extra = Trace::default();
    for e in &graph.edges {
        let (src, dst) = (nodes[&e.from], nodes[&e.to]);
        let kind = match e.kind {
            EdgeKind::Calls => Kind::Call,
            EdgeKind::DependsOn if src.kind == crate::NodeKind::Endpoint => Kind::Route,
            _ => continue,
        };
        let Some(file) = src.file.as_deref() else {
            continue;
        };
        let from = if kind == Kind::Route {
            src.name.clone()
        } else {
            format!(
                "{file}::{}",
                src.qualified_name.as_ref().unwrap_or(&src.name)
            )
        };
        let to = format!(
            "{file}::{}",
            dst.qualified_name.as_ref().unwrap_or(&dst.name)
        );
        for evidence in &e.evidence {
            if let Some(line) = evidence.line {
                extra.add(
                    file,
                    line,
                    kind,
                    &from,
                    &to,
                    if kind == Kind::Route {
                        "handler"
                    } else {
                        "this"
                    },
                );
            }
        }
    }
    for gap in &graph.diagnostics {
        if !gap.code.starts_with("unsupported_call_")
            || gap.code == "unsupported_call_injected_receiver"
        {
            continue;
        }
        if let (Some(file), Some(at), Some(owner)) = (
            &gap.file,
            gap.line,
            gap.related_node_id.as_ref().and_then(|id| nodes.get(id)),
        ) {
            if let Some(name) = &owner.qualified_name {
                extra.unknown(file, at, &format!("{file}::{name}"), &gap.code);
            }
        }
    }
    let facts = graph
        .metadata
        .source_index
        .as_mut()
        .and_then(|i| i.trace.as_mut())
        .ok_or("Missing trace")?;
    facts.append(&mut extra.facts);
    facts.sort();
    facts.dedup();
    graph.validate()
}

/// Bounded forward or reverse walk. Unknown sites never become links.
pub fn reach<'a>(
    facts: &'a [Fact],
    roots: &BTreeSet<&'a str>,
    reverse: bool,
) -> (BTreeSet<&'a str>, bool) {
    let mut seen = roots.clone();
    for _ in 0..4 {
        let mut next = BTreeSet::new();
        for f in facts.iter().filter(|f| f.link()) {
            let (a, b) = if reverse {
                (&f.to, &f.from)
            } else {
                (&f.from, &f.to)
            };
            if seen.contains(a.as_str()) && !seen.contains(b.as_str()) {
                next.insert(b.as_str());
            }
        }
        if next.is_empty() {
            return (seen, false);
        }
        seen.extend(next);
    }
    let more = facts.iter().filter(|f| f.link()).any(|f| {
        let (a, b) = if reverse {
            (&f.to, &f.from)
        } else {
            (&f.from, &f.to)
        };
        seen.contains(a.as_str()) && !seen.contains(b.as_str())
    });
    (seen, more)
}
