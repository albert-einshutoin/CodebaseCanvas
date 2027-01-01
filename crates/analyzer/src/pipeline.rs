//! Assemble the existing v0.1 recognizers without owning CLI output or filesystem writes.
use crate::{
    CallAnalysis, CallMode, CallScope, GraphBuilder, GraphMetadata, NodeKind, SystemGraph, calls,
    discovery::RepositoryRoot, nestjs_di, nestjs_modules, nestjs_roles, nestjs_routes, prisma,
    resolver::ImportResolver,
};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct ControllerMention {
    pub module: String,
    pub controller: String,
    pub line: u64,
    pub import: Option<crate::resolver::ImportFinding>,
}

pub struct Analysis {
    pub graph: SystemGraph,
    /// Read TypeScript/TSX source files, including files with parse diagnostics.
    pub typescript_sources: usize,
    /// Selected and read Prisma schema files, either zero or one.
    pub prisma_schemas: usize,
}

pub fn analyze(root: &RepositoryRoot, analyzed_at: &str) -> Result<Analysis, String> {
    Ok(snapshot(root, analyzed_at)?.analysis)
}

/// Keep declaration evidence together with its graph, without adding syntax
/// to the wire format or rereading files after parsing.
pub struct Snapshot {
    /// Files the cycle resolver could not parse or bind, even if some declarations survived.
    pub failed_sources: std::collections::BTreeSet<String>,
    pub analysis: Analysis,
    pub parameters: Vec<nestjs_di::DiFinding>,
    pub handler_lines: std::collections::BTreeMap<String, u64>,
    pub empty_exports: std::collections::BTreeMap<String, u64>,
    pub exports: Vec<(String, String, u64)>,
    /// Literal controllers entries with a lexical or source-export match but no graph edge.
    pub controller_mentions: Vec<ControllerMention>,
    /// Literal decorator syntax when tsconfig options prevent role resolution.
    pub written_controllers: std::collections::BTreeMap<String, nestjs_routes::WrittenController>,
    pub written_routes: Vec<nestjs_routes::RouteFinding>,
    // Multiple fields can produce the same diagnostic on one line. Keep
    // the field only when every matching entry agrees, without changing JSON.
    module_fields:
        std::collections::BTreeMap<(String, u64, String), Option<nestjs_modules::ModuleField>>,
}

impl Snapshot {
    pub fn module_field(
        &self,
        diagnostic: &crate::Diagnostic,
    ) -> Option<nestjs_modules::ModuleField> {
        let key = (
            diagnostic.related_node_id.clone()?,
            diagnostic.line?,
            diagnostic.code.clone(),
        );
        self.module_fields.get(&key).copied().flatten()
    }
}

pub fn snapshot(root: &RepositoryRoot, analyzed_at: &str) -> Result<Snapshot, String> {
    snapshot_with_catalog(root, analyzed_at, false)
}

pub fn snapshot_with_catalog(
    root: &RepositoryRoot,
    analyzed_at: &str,
    catalog: bool,
) -> Result<Snapshot, String> {
    snapshot_indexed(
        root,
        analyzed_at,
        if catalog {
            Index::Catalog
        } else {
            Index::Basic
        },
    )
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Index {
    Basic,
    Catalog,
    Trace,
    Cycles,
}
impl Index {
    pub fn for_view(view: &str) -> Self {
        match view {
            "cycles" | "condensed" | "cycle-impact" | "cuts" => Self::Cycles,
            "catalog" => Self::Catalog,
            "trace" | "direct" | "calls" | "columns" => Self::Trace,
            _ => Self::Basic,
        }
    }
}
pub fn snapshot_indexed(
    root: &RepositoryRoot,
    analyzed_at: &str,
    mode: Index,
) -> Result<Snapshot, String> {
    assemble(
        root,
        analyzed_at,
        ImportResolver::analyze_cached(root, None, mode == Index::Cycles)?,
        mode,
    )
}

/// Read-only, single-root cache, confined to the lifetime of one stdio session.
pub struct Session {
    root: RepositoryRoot,
    #[cfg(unix)]
    directory: std::fs::File,
    cache: crate::resolver::ParseCache,
    requested: bool,
    current: Option<Snapshot>,
}
impl Session {
    pub fn open(root: RepositoryRoot) -> Result<Self, String> {
        #[cfg(unix)]
        let directory = {
            use rustix::fs::{Mode, OFlags, open};
            open(
                root.path(),
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| "cannot pin repository directory")?
            .into()
        };
        // Pin immediately, analyze at first lookup. A client can wait for
        // arbitrarily long between initialization and its first tool call.
        Ok(Self {
            #[cfg(unix)]
            directory,
            root,
            cache: Default::default(),
            requested: false,
            current: None,
        })
    }
    fn load(&mut self, mode: Index) -> Result<(), String> {
        #[cfg(unix)]
        self.root.verify_directory(&self.directory)?;
        let resolver = ImportResolver::analyze_cached(
            &self.root,
            Some(&mut self.cache),
            mode == Index::Cycles,
        )?;
        let snapshot = assemble(&self.root, &utc_now()?, resolver, mode)?;
        #[cfg(unix)]
        self.root.verify_directory(&self.directory)?;
        self.current = Some(snapshot);
        Ok(())
    }
    pub fn get(&mut self, refresh: bool) -> Result<&Snapshot, String> {
        self.get_with_catalog(refresh, false)
    }
    pub fn get_with_catalog(&mut self, refresh: bool, catalog: bool) -> Result<&Snapshot, String> {
        self.indexed(
            refresh,
            if catalog {
                Index::Catalog
            } else {
                Index::Basic
            },
        )
    }
    pub fn indexed(&mut self, refresh: bool, mode: Index) -> Result<&Snapshot, String> {
        if refresh || !self.requested {
            self.requested = true;
            // A failed refresh must not leave an older answer available.
            self.current = None;
            #[cfg(not(unix))]
            if refresh {
                return Err("Refresh requires Unix directory identity. Restart the server.".into());
            }
            self.load(mode)?;
        } else {
            #[cfg(unix)]
            self.root.verify_directory(&self.directory)?;
        }
        self.current
            .as_ref()
            .ok_or_else(|| "No valid snapshot. Retry with refresh=true.".into())
    }
}

fn assemble(
    root: &RepositoryRoot,
    analyzed_at: &str,
    resolver: ImportResolver,
    mode: Index,
) -> Result<Snapshot, String> {
    let typescript_sources = resolver.sources().count();
    let root_name = root
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
        .unwrap_or("repository")
        .to_owned();
    let mut builder = GraphBuilder::new(GraphMetadata {
        analyzer_version: env!("CARGO_PKG_VERSION").into(),
        analyzed_at: analyzed_at.into(),
        root_name: Some(root_name),
        source_index: None,
        call_analysis: CallAnalysis {
            scope: CallScope::ParsedNamedClassMethods,
            mode: CallMode::SameClassOnly,
            examined_calls: 0,
            emitted_calls: 0,
            skipped_calls: 0,
        },
    });
    for (file, _) in resolver.sources() {
        nestjs_roles::extract_file(file, &resolver, &mut builder)?;
    }
    let mut modules = nestjs_modules::analyze(&resolver, &builder)?;
    modules.apply(&mut builder)?;
    let routes = nestjs_routes::analyze(&resolver, &builder)?;
    routes.apply(&mut builder)?;
    let di = nestjs_di::analyze(&resolver, &builder)?;
    di.apply(&mut builder)?;
    let calls = calls::analyze(&resolver, &builder)?;
    calls.apply(&mut builder)?;
    resolver.apply_imports(&mut builder)?;
    let mut trace = matches!(mode, Index::Trace | Index::Cycles).then(crate::trace::Trace::default);
    let prisma = prisma::analyze_indexed(root, trace.as_mut())?;
    let prisma_schemas = usize::from(prisma.selected_schema.is_some());
    prisma.apply(&mut builder, resolver.diagnostics())?;
    let mut exports = Vec::new();
    let mut controller_mentions = Vec::new();
    let mut module_fields = std::collections::BTreeMap::new();
    for module in modules.modules.iter().chain(&modules.written) {
        for entry in &module.entries {
            if let Err(code) = &entry.target {
                if entry.field == nestjs_modules::ModuleField::Controllers
                    && code == "unsupported_module_reference"
                    && let Some(reference) =
                        resolver.at_reference(&entry.site.file, entry.site.start)
                    && reference.site.end == entry.site.end
                    && let Some(id) = &reference.source_class
                {
                    controller_mentions.push(ControllerMention {
                        module: module.module_id.clone(),
                        controller: id.clone(),
                        line: entry.site.line,
                        import: Some(resolver.import_for(reference).clone()),
                    });
                }
                // This diagnostic is emitted only for an identifier token
                // resolved to a declaration of the wrong (here: plain Class) kind.
                if entry.field == nestjs_modules::ModuleField::Controllers
                    && code == "unsupported_module_kind"
                    && let Some((id, NodeKind::Class)) =
                        resolver.local_reference(&entry.site.file, entry.site.start)
                    && routes.written_controllers.contains_key(id)
                {
                    controller_mentions.push(ControllerMention {
                        module: module.module_id.clone(),
                        controller: id.clone(),
                        line: entry.site.line,
                        import: None,
                    });
                }
                let key = (module.module_id.clone(), entry.site.line, code.clone());
                module_fields
                    .entry(key)
                    .and_modify(|field| {
                        if *field != Some(entry.field) {
                            *field = None;
                        }
                    })
                    .or_insert(Some(entry.field));
            }
            if entry.field == nestjs_modules::ModuleField::Exports
                && let Ok(id) = &entry.target
            {
                exports.push((module.module_id.clone(), id.clone(), entry.site.line));
            }
        }
    }
    let empty_exports = modules
        .modules
        .iter()
        .filter_map(|m| m.empty_exports_line.map(|line| (m.module_id.clone(), line)))
        .collect();
    if let Some(trace) = &mut trace {
        trace.observe_calls(&calls);
    }
    let sites = modules
        .modules
        .iter_mut()
        .flat_map(|m| std::mem::take(&mut m.sites))
        .chain(di.sites)
        .chain(calls.observations);
    let mut index = crate::source_index::SourceIndex::new(&resolver, sites);
    if let Some(trace) = trace {
        trace.finish(root, &resolver, &mut index)?;
    }
    if mode == Index::Catalog {
        crate::catalog::collect(root, &resolver, &mut index)?;
    }
    let mut graph = builder.finish_indexed(index)?;
    if matches!(mode, Index::Trace | Index::Cycles) {
        crate::trace::connect(&mut graph)?;
    }
    if mode == Index::Cycles {
        crate::cycles::attach(&mut graph, &resolver, &modules, &di.deferred)?;
    }
    Ok(Snapshot {
        failed_sources: resolver.failed_sources,
        written_controllers: routes.written_controllers,
        written_routes: routes.written_routes,
        handler_lines: routes
            .routes
            .into_iter()
            .map(|r| (r.handler_id, r.handler_site.line))
            .collect(),
        parameters: di.parameters,
        controller_mentions,
        module_fields,
        empty_exports,
        exports,
        analysis: Analysis {
            graph,
            typescript_sources,
            prisma_schemas,
        },
    })
}

pub fn utc_now() -> Result<String, String> {
    utc_timestamp(SystemTime::now())
}

fn utc_timestamp(time: SystemTime) -> Result<String, String> {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "system time precedes the Unix epoch")?
        .as_secs();
    let days = i64::try_from(seconds / 86_400).map_err(|_| "system time is out of range")?;
    let z = days
        .checked_add(719_468)
        .ok_or("system time is out of range")?;
    let era = z / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_phase = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_phase + 2) / 5 + 1;
    let month = month_phase + if month_phase < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    if !(0..=9999).contains(&year) {
        return Err("system time is out of range".into());
    }
    let clock = seconds % 86_400;
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        clock / 3_600,
        clock / 60 % 60,
        clock % 60
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_timestamp_handles_epoch_leap_day_and_year_boundary() {
        for (seconds, expected) in [
            (0, "1970-01-01T00:00:00Z"),
            (1_582_934_399, "2020-02-28T23:59:59Z"),
            (1_582_934_400, "2020-02-29T00:00:00Z"),
            (1_735_689_599, "2024-12-31T23:59:59Z"),
        ] {
            assert_eq!(
                utc_timestamp(UNIX_EPOCH + std::time::Duration::from_secs(seconds)).unwrap(),
                expected
            );
        }
        assert!(utc_timestamp(UNIX_EPOCH - std::time::Duration::from_secs(1)).is_err());
    }
}
