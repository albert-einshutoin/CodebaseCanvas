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
    TypedCall,
    Write,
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
    /// Table name only. The database connection cannot be inferred.
    pub candidate: bool,
}
impl Fact {
    pub(crate) fn valid(&self) -> bool {
        self.line > 0
            && self.line <= 9_007_199_254_740_991
            && [&self.from, &self.to, &self.note]
                .into_iter()
                .all(|s| !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control))
    }
    // Projection strings cite the array item, not an object property.
    pub fn field_site(&self) -> &'static str {
        if self.kind == Kind::Select && self.note.contains(" select string projection") {
            "item"
        } else {
            "key"
        }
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

// The key and its location are literal even when an ORM import cannot
// be resolved. Withhold every link in the query, including value flow.
fn unverified_query(facts: &mut [Fact], written: bool) {
    for f in facts {
        if f.kind == Kind::Unknown {
            continue;
        }
        let key = matches!(
            f.kind,
            Kind::Select | Kind::Order | Kind::Filter | Kind::Insert | Kind::Update | Kind::Write
        );
        if written && key {
            f.note = format!("written {} {} UnsupportedConfig", f.field_site(), f.note);
        } else if written {
            f.to = "?".into();
            f.note = format!("{} UnsupportedConfig ORM origin unknown", f.note);
        } else {
            f.note = format!("{} unverified Prisma client origin", f.note);
        }
        f.kind = Kind::Unknown;
        f.candidate = false;
    }
}

struct ClientQuery {
    range: std::ops::Range<usize>,
    client: Option<String>,
    unresolved_import: bool,
}

#[derive(Default)]
pub(crate) struct Trace {
    facts: Vec<Fact>,
    files: Vec<FileDigest>,
    pub(crate) models: BTreeSet<String>,
    exports: BTreeSet<String>,
    exported_classes: BTreeSet<String>,
    pub(crate) schema: Option<String>,
    clients: BTreeSet<String>,
    written_clients: BTreeSet<String>,
    client_queries: Vec<ClientQuery>,
    callback_sites: Vec<std::ops::Range<usize>>,
    instance_methods: BTreeSet<String>,
    same_owner: BTreeMap<String, BTreeMap<u32, Result<(), String>>>,
}
impl Trace {
    // Reuse the recognizer's collision, mutation and inheritance checks by
    // exact call offset, including when two sites occupy the same line.
    pub(crate) fn observe_calls(&mut self, calls: &crate::calls::CallFindings) {
        for site in calls.sites() {
            self.same_owner
                .entry(site.site.file.clone())
                .or_default()
                .insert(
                    site.site.start,
                    site.target.as_ref().map(|_| ()).map_err(Clone::clone),
                );
        }
    }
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
            candidate: matches!(kind, Kind::Alter)
                || (kind == Kind::Column && from != to)
                || (!to.contains("::")
                    && matches!(
                        kind,
                        Kind::Select | Kind::Filter | Kind::Delete | Kind::Update | Kind::Insert
                    )),
        };
        if !f.valid() {
            f.candidate = false;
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
        let mut rails = ruby::Bindings::default();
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
                Ok(source) => rails.collect(&mut self, &mut parser, &file, source)?,
                Err(_) => self.unknown(&file, 1, &file, "non UTF-8 input"),
            }
        }
        rails.resolve(&mut self);
        // Validate links after the entire snapshot, including files that sort after their callers.
        let mut declared = BTreeMap::new();
        for f in &self.facts {
            if f.kind == Kind::Declare {
                *declared.entry(f.from.clone()).or_insert(0) += 1;
            }
        }
        let mut columns = BTreeMap::new();
        let mut physical = BTreeMap::new();
        for f in self.facts.iter().filter(|f| f.kind == Kind::Column) {
            *columns.entry(f.from.clone()).or_insert(0) += 1;
            if f.from != f.to {
                *physical.entry(f.to.clone()).or_insert(0) += 1;
            }
        }
        for q in self.client_queries {
            let verified = q
                .client
                .as_ref()
                .is_some_and(|key| self.clients.contains(key));
            if q.unresolved_import || !verified {
                let written = q.client.as_ref().is_some_and(|key| {
                    (verified || self.written_clients.contains(key))
                        && declared.get(key) == Some(&1)
                        && (!q.unresolved_import || self.exported_classes.contains(key))
                });
                unverified_query(&mut self.facts[q.range], written);
            }
        }
        let written_fields: BTreeSet<_> = self
            .facts
            .iter()
            .filter(|f| f.kind == Kind::Declare && f.note.starts_with("property with "))
            .map(|f| f.from.clone())
            .collect();
        let mut invalid = BTreeSet::new();
        for f in &mut self.facts {
            if f.kind == Kind::Unknown && f.note.starts_with("written ") {
                let found = if f.note.starts_with("written call ") {
                    declared.get(&f.to) == Some(&1)
                        && if f.note.starts_with("written call import ") {
                            self.exports.contains(&f.to)
                        } else {
                            self.instance_methods.contains(&f.to)
                                && f.to.rsplit_once('.').is_some_and(|(class, _)| {
                                    self.exported_classes.contains(class)
                                        && declared.get(class) == Some(&1)
                                })
                        }
                } else {
                    (columns.get(&f.to) == Some(&1)
                        || (declared.get(&f.to) == Some(&1) && written_fields.contains(&f.to)))
                        && (f.to.contains(".prisma::")
                            || f.to.rsplit_once('.').is_some_and(|(class, _)| {
                                declared.get(class) == Some(&1)
                                    && (self.exported_classes.contains(class)
                                        || class
                                            .split_once("::")
                                            .is_some_and(|(file, _)| file == f.file))
                            }))
                };
                if !found || declared.get(&f.from) != Some(&1) {
                    f.to = "?".into();
                    f.note = "UnsupportedConfig and missing or ambiguous declaration".into();
                }
            }
            let column_access = matches!(
                f.kind,
                Kind::Select
                    | Kind::Insert
                    | Kind::Update
                    | Kind::Write
                    | Kind::Order
                    | Kind::Filter
                    | Kind::Argument
            );
            if column_access
                && f.to.contains("::")
                && !f.to.contains('#')
                && columns.get(&f.to) != Some(&1)
            {
                f.kind = Kind::Unknown;
                f.note = format!("{} missing or ambiguous column declaration", f.note);
            }
            if f.kind == Kind::Column && physical.get(&f.to).is_some_and(|count| *count > 1) {
                f.kind = Kind::Unknown;
                f.note = format!("{} multiple model declarations map to this column", f.note);
            }
            if matches!(f.kind, Kind::Call | Kind::TypedCall)
                && (declared.get(&f.to) != Some(&1)
                    || declared.get(&f.from) != Some(&1)
                    || (f.note.starts_with("import ") && !self.exports.contains(&f.to))
                    || (f.kind == Kind::TypedCall && !self.instance_methods.contains(&f.to)))
            {
                invalid.insert((f.from.clone(), f.to.clone()));
                f.kind = Kind::Unknown;
                f.note = format!("{} unresolved or ambiguous declaration", f.note);
            }
        }
        // Validate client, method and column identities first. A written
        // site in an arrow is not a direct hop from the containing method.
        for range in self.callback_sites {
            for f in &mut self.facts[range] {
                let syntax = match f.kind {
                    Kind::TypedCall => "call",
                    Kind::Select
                    | Kind::Order
                    | Kind::Filter
                    | Kind::Insert
                    | Kind::Update
                    | Kind::Write => f.field_site(),
                    Kind::Unknown => {
                        if f.note.starts_with("written ") {
                            f.note.push_str(" nested arrow callback execution unknown");
                        }
                        continue;
                    }
                    _ => {
                        f.kind = Kind::Unknown;
                        f.to = "?".into();
                        f.note = "nested arrow callback execution and flow unknown".into();
                        continue;
                    }
                };
                f.kind = Kind::Unknown;
                f.note = format!(
                    "written {syntax} {} nested arrow callback execution unknown",
                    f.note
                );
            }
        }
        self.facts.retain(|f| {
            if !matches!(f.kind, Kind::Argument | Kind::Return) {
                return true;
            }
            let target = f.to.split_once('#').map_or(f.to.as_str(), |(s, _)| s);
            let source = f.from.split_once('#').map_or(f.from.as_str(), |(s, _)| s);
            let pair = if f.kind == Kind::Return {
                (target.to_owned(), source.to_owned())
            } else {
                (source.to_owned(), target.to_owned())
            };
            !invalid.contains(&pair)
        });
        for f in &mut self.facts {
            if f.kind == Kind::Unknown {
                f.candidate = false;
                // Resolution can append a diagnostic after the initial size check.
                if f.note.len() > 1024 {
                    f.note = "unresolved reference with oversized diagnostic".into();
                }
            }
        }
        index.files.append(&mut self.files);
        index.files.sort_by(|a, b| a.file.cmp(&b.file));
        index.trace = Some(self.facts);
        Ok(())
    }
}

// Only endpoint bindings need the canonical graph after the builder finishes.
pub(crate) fn connect(graph: &mut SystemGraph) -> Result<(), String> {
    let nodes: BTreeMap<_, _> = graph.nodes.iter().map(|n| (&n.id, n)).collect();
    let mut extra = Trace::default();
    for e in &graph.edges {
        let (src, dst) = (nodes[&e.from], nodes[&e.to]);
        if e.kind != EdgeKind::DependsOn || src.kind != crate::NodeKind::Endpoint {
            continue;
        }
        let Some(file) = src.file.as_deref() else {
            continue;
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
                    Kind::Route,
                    &format!("{file}:{line}::{}", src.name),
                    &to,
                    "handler",
                );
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
    // Stable order keeps written key order for keys on one line. Sorting by
    // the destination symbol would turn that order into alphabetical order.
    facts.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
    let mut line = BTreeSet::<Fact>::new();
    facts.retain(|f| {
        if line
            .first()
            .is_some_and(|prev| prev.line != f.line || prev.file != f.file)
        {
            line.clear();
        }
        line.insert(f.clone())
    });
    graph.validate()
}

/// Bounded forward or reverse walk. Unknown sites never become links.
pub fn reach<'a>(
    facts: &'a [Fact],
    roots: &BTreeSet<&'a str>,
    reverse: bool,
    include_candidates: bool,
) -> (BTreeSet<&'a str>, bool) {
    let mut seen = roots.clone();
    for _ in 0..4 {
        let mut next = BTreeSet::new();
        for f in facts
            .iter()
            .filter(|f| (include_candidates || !f.candidate) && f.link())
        {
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
    let more = facts
        .iter()
        .filter(|f| (include_candidates || !f.candidate) && f.link())
        .any(|f| {
            let (a, b) = if reverse {
                (&f.to, &f.from)
            } else {
                (&f.from, &f.to)
            };
            seen.contains(a.as_str()) && !seen.contains(b.as_str())
        });
    (seen, more)
}
