//! Snapshot-local import bindings. This is not the complete analysis pipeline.
use crate::{
    Confidence, Diagnostic, EdgeKind, Evidence, EvidenceSource, GraphBuilder, GraphEdge, GraphNode,
    NodeKind, Severity,
    discovery::{self, RepositoryRoot},
    typescript::{LexicalScope, LineIndex},
};
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Class, ClassType, IdentifierReference, MethodDefinition, MethodDefinitionKind,
    TSExternalModuleDeclaration, TSGlobalDeclaration, TSInterfaceDeclaration,
    TSNamespaceDeclaration,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_resolver::{
    FileMetadata, FileSystem, ResolveError, ResolveOptions, ResolverGeneric, TsConfig,
};
use oxc_semantic::{Scoping, SemanticBuilder, SymbolId};
use oxc_span::{SourceType, Span};
use oxc_syntax::{
    module_record::{ExportExportName, ImportImportName},
    scope::{ScopeFlags, ScopeId},
};
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap},
    fs, io,
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSite {
    pub file: String,
    pub start: u32,
    pub end: u32,
    pub line: u64,
}
impl SourceSite {
    fn start(file: &str) -> Self {
        Self {
            file: file.into(),
            start: 0,
            end: 0,
            line: 1,
        }
    }
    fn new(file: &str, lines: &LineIndex, span: Span) -> Self {
        Self {
            file: file.into(),
            start: span.start,
            end: span.end,
            line: lines.at(span.start),
        }
    }
    fn evidence(&self) -> Evidence {
        Evidence {
            source: EvidenceSource::Resolver,
            file: self.file.clone(),
            line: Some(self.line),
            end_line: None,
            confidence: Confidence::Confirmed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnresolvedReason {
    MissingModule,
    MissingExport,
    UnsupportedExport,
    UnsupportedImport,
    UnsupportedConfig,
    BoundaryViolation,
    ParseIncomplete,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    LocalSymbol {
        id: String,
        file: String,
        declaration: SourceSite,
        kind: NodeKind,
        export_type_only: bool,
    },
    /// No runtime class claim: only the original import specifier and export name.
    ExternalSymbol {
        id: String,
        specifier: String,
        exported_name: String,
        package_root: String,
    },
    Unresolved {
        reason: UnresolvedReason,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportFinding {
    pub site: SourceSite,
    pub specifier: String,
    pub exported_name: String,
    pub local_name: Option<String>,
    pub type_only: bool,
    pub resolution: Resolution,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceFinding {
    pub site: SourceSite,
    pub consumer_id: Option<String>,
    // Kept with the reference so file/offset lookups never re-resolve a spelling.
    import: ImportFinding,
    /// Declaration-only evidence. Does not establish a module or a runtime binding.
    pub(crate) source_class: Option<String>,
    /// Only a physical declaration match in the written imports projection.
    pub(crate) cycle_class: Option<String>,
    // Exact in-tree spelling under an unsupported config. Only for
    // UNKNOWN trace notes, never evidence of resolved module identity.
    pub(crate) written_module: Option<String>,
    pub(crate) written_syntax: bool,
    // Resolved module with a real, directly exported value outside graph node kinds.
    // The trace recognizer still checks that this export is a function declaration.
    pub(crate) value_module: Option<String>,
    // Name the config that limits a direct Nest import to syntax evidence.
    // Never use this to classify a graph node.
    pub(crate) written_nest: Option<&'static str>,
}
// Source declarations remain observable even when their symbol cannot be resolved uniquely.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DeclarationSite {
    pub id: String,
    pub ambiguous: bool,
    pub class_value: bool,
}
#[derive(Debug, Clone, PartialEq)]
pub struct ImportResolver {
    local_references: BTreeMap<(String, u32), (String, NodeKind)>,
    type_only_references: BTreeMap<(String, u32), usize>,
    declarations: BTreeMap<(String, u32), DeclarationSite>,
    sources: BTreeMap<String, String>,
    imports: Vec<ImportFinding>,
    pub(crate) written_sources: std::collections::BTreeSet<String>,
    pub(crate) failed_sources: std::collections::BTreeSet<String>,
    pub(crate) relative_files: Vec<crate::cycles::FileRequest>,
    references: Vec<ReferenceFinding>,
    diagnostics: Vec<Diagnostic>,
}
impl ImportResolver {
    /// Exact source snapshot used to establish semantic reference bindings.
    pub(crate) fn local_reference(&self, file: &str, start: u32) -> Option<&(String, NodeKind)> {
        self.local_references.get(&(file.to_owned(), start))
    }
    pub(crate) fn declaration_at(&self, file: &str, start: u32) -> Option<&DeclarationSite> {
        self.declarations.get(&(file.to_owned(), start))
    }
    /// Diagnostic-only lexical type binding at an unresolved value reference.
    /// This must never establish a runtime decorator or create an import edge.
    pub(crate) fn type_only_reference(&self, file: &str, start: u32) -> Option<&ImportFinding> {
        self.type_only_references
            .get(&(file.to_owned(), start))
            .map(|index| &self.imports[*index])
    }
    pub(crate) fn is_class_value(&self, id: &str) -> bool {
        self.declarations
            .values()
            .any(|d| d.id == id && d.class_value && !d.ambiguous)
    }
    pub fn sources(&self) -> impl Iterator<Item = (&str, &str)> {
        self.sources
            .iter()
            .map(|(file, source)| (file.as_str(), source.as_str()))
    }
    pub fn source(&self, file: &str) -> Option<&str> {
        self.sources.get(file).map(String::as_str)
    }

    pub fn imports(&self) -> &[ImportFinding] {
        &self.imports
    }
    pub fn references(&self) -> impl Iterator<Item = &ReferenceFinding> {
        self.references.iter()
    }
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
    pub fn import_for<'a>(&self, reference: &'a ReferenceFinding) -> &'a ImportFinding {
        &reference.import
    }
    /// Byte offset must come from this snapshot's source, not a name search.
    pub fn at_reference(&self, file: &str, start: u32) -> Option<&ReferenceFinding> {
        // Lower bound preserves the previous first-match behavior for equal keys.
        let index = self
            .references
            .partition_point(|r| (r.site.file.as_str(), r.site.start) < (file, start));
        self.references
            .get(index)
            .filter(|r| r.site.file == file && r.site.start == start)
    }

    pub fn analyze(root: &RepositoryRoot) -> Result<Self, String> {
        Self::analyze_cached(root, None, false)
    }
    pub(crate) fn analyze_cached(
        root: &RepositoryRoot,
        mut cache: Option<&mut ParseCache>,
        cycles: bool,
    ) -> Result<Self, String> {
        let config = read_config(root)?;
        let nested_build = cycles && config.as_ref().is_some_and(|c| c.allows_nested_build(root));
        let eligible = |dir: &str| {
            config
                .as_ref()
                .is_some_and(|c| !project_paths(root, &c.raw, &[dir.to_owned()], true).is_empty())
        };
        let (mut sources, diagnostics) =
            discovery::discover_typescript(root, nested_build.then_some(&eligible))?;
        if nested_build && let Some(c) = &config {
            let owned = project_sources(root, &c.raw, &sources);
            sources.retain(|f| !discovery::logical_excluded(Path::new(f)) || owned.contains(f));
        }
        let mut result = Self {
            sources: BTreeMap::new(),
            local_references: BTreeMap::new(),
            type_only_references: BTreeMap::new(),
            declarations: BTreeMap::new(),
            imports: vec![],
            written_sources: Default::default(),
            failed_sources: Default::default(),
            relative_files: vec![],
            references: vec![],
            diagnostics,
        };
        let filesystem = RootFileSystem {
            nested_build,
            root: root.clone(),
            denied: Arc::new(AtomicBool::new(false)),
        };
        let js_sources = config
            .as_ref()
            .filter(|c| cycles && c.single_root(root))
            .map(|c| project_sources(root, &c.raw, &sources))
            .unwrap_or_default();
        let unsupported_config =
            check_config(root, &filesystem, config, &sources, &mut result.diagnostics)?;
        let module_resolver = ResolverGeneric::new_with_file_system(
            filesystem.clone(),
            ResolveOptions {
                extensions: vec![".ts".into(), ".tsx".into()],
                // RootFileSystem checks every probe and relative_path canonicalizes
                // the winner. Avoid a second link walk through ancestors above root.
                symlinks: false,
                modules: vec![],
                main_fields: vec![],
                exports_fields: vec![],
                imports_fields: vec![],
                node_path: false,
                ..ResolveOptions::default()
            },
        );
        let mut files = BTreeMap::new();
        for file in sources {
            let path = root.resolve(&file)?;
            let source = fs::read_to_string(path)
                .map_err(|_| "resolver source cannot be read".to_owned())?;
            let facts = if let Some(cache) = cache.as_deref_mut() {
                cache.get(&file, &source)
            } else {
                Arc::new(parse_file(&file, &source))
            };
            files.insert(file.clone(), facts);
            result.sources.insert(file, source);
        }
        if let Some(cache) = cache {
            cache.0.retain(|path, _| files.contains_key(path));
        }
        for (file, facts) in &files {
            if cycles && facts.failed {
                result.failed_sources.insert(file.clone());
            }
            result.diagnostics.extend(facts.diagnostics.clone());
            for (start, declaration) in &facts.declaration_sites {
                result
                    .declarations
                    .insert((file.clone(), *start), declaration.clone());
            }
            for reference in &facts.references {
                if let Some(decl) = facts.declarations.get(&reference.symbol) {
                    result.local_references.insert(
                        (file.clone(), reference.site.start),
                        (decl.id.clone(), decl.kind),
                    );
                }
            }
            for (site, specifier) in &facts.reexports {
                let reason = if is_relative(specifier)
                    && checked_request(&filesystem, file, specifier).is_err()
                {
                    UnresolvedReason::BoundaryViolation
                } else {
                    UnresolvedReason::UnsupportedExport
                };
                result.diagnostics.push(diagnostic(site, &reason));
            }
            for raw in &facts.imports {
                let mut resolved = ResolvedFiles::default();
                let resolution = resolve_target(
                    root,
                    &filesystem,
                    &module_resolver,
                    &files,
                    (file, raw),
                    &unsupported_config,
                    &mut resolved,
                );
                let value_module = resolved.value;
                let mut cycle_class = None;
                if cycles && is_relative(&raw.specifier) {
                    // Under extends/rootDirs the compiler may redirect an import.
                    // Record *only* the physical pairing of two in-scope files.
                    let substitution = raw.specifier.ends_with(".js")
                        && js_sources.contains(file)
                        && matches!(
                            resolution,
                            Resolution::Unresolved {
                                reason: UnresolvedReason::MissingModule
                            }
                        );
                    let written = substitution
                        || matches!(
                            resolution,
                            Resolution::Unresolved {
                                reason: UnresolvedReason::UnsupportedConfig
                            }
                        );
                    let scope = if substitution {
                        &js_sources
                    } else {
                        &unsupported_config.written_sources
                    };
                    if written
                        && scope.contains(file)
                        && let Some(key) =
                            physical_request(root, file, &raw.specifier, scope, &files)
                    {
                        if !raw.unsupported
                            && !raw.type_only
                            && let Some(Some((class, false))) =
                                files[&key].exports.get(&raw.exported)
                            && class.kind == NodeKind::Class
                        {
                            cycle_class = Some(class.id.clone());
                        }
                        resolved.path = Some(key);
                    } else if !raw.type_only
                        && let Resolution::LocalSymbol {
                            id,
                            file: target,
                            kind: NodeKind::Class,
                            export_type_only: false,
                            ..
                        } = &resolution
                        && unsupported_config.written_sources.contains(file)
                        && unsupported_config.written_sources.contains(target)
                    {
                        // Package aliases may be unsupported while relative
                        // class bindings are exact. Keep the decorator tentative.
                        cycle_class = Some(id.clone());
                    }
                    result.relative_files.push(crate::cycles::FileRequest {
                        written,
                        file: file.clone(),
                        line: raw.request_line,
                        spec: raw.specifier.clone(),
                        type_only: raw.type_only,
                        target: resolved.path.ok_or_else(|| match &resolution {
                            Resolution::Unresolved { reason } => format!("{reason:?}"),
                            _ => "unverified file target".into(),
                        }),
                    });
                }
                let type_only = raw.type_only
                    || matches!(
                        &resolution,
                        Resolution::LocalSymbol {
                            export_type_only: true,
                            ..
                        }
                    );
                let finding = ImportFinding {
                    site: raw.site.clone(),
                    specifier: raw.specifier.clone(),
                    exported_name: raw.exported.clone(),
                    local_name: raw.local.clone(),
                    type_only,
                    resolution,
                };
                if let Resolution::Unresolved { reason } = &finding.resolution {
                    result.diagnostics.push(diagnostic(&finding.site, reason));
                }
                let source_class = match &finding.resolution {
                    Resolution::Unresolved {
                        reason:
                            UnresolvedReason::UnsupportedConfig | UnresolvedReason::MissingModule,
                    } => unsupported_config.source_class(root, &files, file, raw),
                    _ => None,
                };
                let written_syntax = unsupported_config.written_sources.contains(file)
                    && !raw.unsupported
                    && !finding.type_only
                    && matches!(
                        finding.resolution,
                        Resolution::Unresolved {
                            reason: UnresolvedReason::UnsupportedConfig
                        }
                    );
                let written_module = if written_syntax && is_relative(&raw.specifier) {
                    unsupported_config
                        .source_file(root, &files, file, raw, true)
                        .filter(|key| unsupported_config.written_sources.contains(key))
                } else {
                    None
                };
                let module_scope = (cycles
                    && written_syntax
                    && matches!(finding.exported_name.as_str(), "Module" | "forwardRef"))
                .then_some("unsupported alias configuration");
                let written_nest = unsupported_config
                    .declaration_scope(file)
                    .or(module_scope)
                    .filter(|_| {
                        !raw.unsupported
                            && !finding.type_only
                            && finding.specifier == "@nestjs/common"
                            && matches!(
                                finding.resolution,
                                Resolution::Unresolved {
                                    reason: UnresolvedReason::UnsupportedConfig
                                }
                            )
                    });
                for reference in facts
                    .references
                    .iter()
                    .filter(|r| Some(r.symbol) == raw.symbol)
                {
                    result.references.push(ReferenceFinding {
                        site: reference.site.clone(),
                        consumer_id: reference.consumer.clone(),
                        import: finding.clone(),
                        source_class: source_class.clone(),
                        cycle_class: cycle_class.clone(),
                        written_module: written_module.clone(),
                        written_syntax,
                        value_module: value_module.clone(),
                        written_nest,
                    });
                }
                if finding.type_only {
                    for (site, symbol) in &facts.missing_value_references {
                        if Some(*symbol) == raw.symbol {
                            result
                                .type_only_references
                                .insert((file.clone(), site.start), result.imports.len());
                        }
                    }
                }
                result.imports.push(finding);
            }
        }
        if cycles {
            result.written_sources = unsupported_config.written_sources;
        }
        result
            .references
            .sort_by_key(|r| (r.site.file.clone(), r.site.start));
        Ok(result)
    }

    /// Apply after generic declarations. Never creates local declarations or call metadata.
    pub fn apply_imports(&self, builder: &mut GraphBuilder) -> Result<(), String> {
        for d in &self.diagnostics {
            builder.add_diagnostic(d.clone())?;
        }
        for reference in &self.references {
            let Some(consumer) = &reference.consumer_id else {
                continue;
            };
            let import = &reference.import;
            let target = match &import.resolution {
                Resolution::LocalSymbol { id, .. } => id,
                Resolution::ExternalSymbol {
                    id, exported_name, ..
                } => {
                    builder.add_node(GraphNode {
                        id: id.clone(),
                        kind: NodeKind::ExternalDependency,
                        name: exported_name.clone(),
                        qualified_name: None,
                        file: None,
                        line: None,
                        end_line: None,
                        parent_id: None,
                        evidence: vec![import.site.evidence()],
                        metadata: None,
                    })?;
                    id
                }
                Resolution::Unresolved { .. } => continue,
            };
            builder.add_edge(GraphEdge {
                id: GraphBuilder::edge_id(consumer, EdgeKind::Imports, target),
                from: consumer.clone(),
                to: target.clone(),
                kind: EdgeKind::Imports,
                evidence: vec![reference.site.evidence()],
                metadata: None,
            })?;
        }
        Ok(())
    }
}
fn diagnostic(site: &SourceSite, reason: &UnresolvedReason) -> Diagnostic {
    Diagnostic {
        code: format!("TS_IMPORT_{reason:?}").to_uppercase(),
        severity: if matches!(
            reason,
            UnresolvedReason::BoundaryViolation | UnresolvedReason::ParseIncomplete
        ) {
            Severity::Error
        } else {
            Severity::Warning
        },
        message: match reason {
            UnresolvedReason::MissingModule => {
                "Import module was not resolved inside the repository"
            }
            UnresolvedReason::MissingExport => "Requested export was not found",
            UnresolvedReason::UnsupportedExport => {
                "Export does not identify a supported local class or interface"
            }
            UnresolvedReason::UnsupportedImport => "This import form is not supported",
            UnresolvedReason::UnsupportedConfig => {
                "Resolution-affecting tsconfig options are not supported"
            }
            UnresolvedReason::BoundaryViolation => {
                "Reference crosses the repository or excluded-source boundary"
            }
            UnresolvedReason::ParseIncomplete => "Source parsing or semantic analysis failed",
        }
        .into(),
        file: Some(site.file.clone()),
        line: Some(site.line),
        related_node_id: None,
        skipped_count: None,
    }
}
#[derive(Clone)]
struct RawImport {
    request_line: u64,
    site: SourceSite,
    specifier: String,
    exported: String,
    local: Option<String>,
    type_only: bool,
    symbol: Option<SymbolId>,
    unsupported: bool,
}
#[derive(Clone)]
struct Declaration {
    id: String,
    site: SourceSite,
    kind: NodeKind,
}
struct RawReference {
    site: SourceSite,
    symbol: SymbolId,
    consumer: Option<String>,
}
// Only file-local facts can be reused. Recompute cross-file bindings after
// every refresh, including changes to exports, aliases and the file set.
#[derive(Default)]
pub(crate) struct ParseCache(BTreeMap<String, (String, Arc<FileFacts>)>);
impl ParseCache {
    fn get(&mut self, file: &str, source: &str) -> Arc<FileFacts> {
        let hash = crate::source_index::digest(source.as_bytes());
        if let Some((previous, facts)) = self.0.get(file)
            && previous == &hash
        {
            return Arc::clone(facts);
        }
        let facts = Arc::new(parse_file(file, source));
        self.0.insert(file.to_owned(), (hash, Arc::clone(&facts)));
        facts
    }
}
#[derive(Default)]
struct FileFacts {
    declarations: HashMap<SymbolId, Declaration>,
    declaration_sites: BTreeMap<u32, DeclarationSite>,
    imports: Vec<RawImport>,
    references: Vec<RawReference>,
    missing_value_references: Vec<(SourceSite, SymbolId)>,
    exports: BTreeMap<String, Option<(Declaration, bool)>>,
    reexports: Vec<(SourceSite, String)>,
    diagnostics: Vec<Diagnostic>,
    failed: bool,
}
struct Collector<'s> {
    file: &'s str,
    lines: &'s LineIndex,
    scoping: &'s Scoping,
    scope: LexicalScope,
    consumers: Vec<Option<String>>,
    classes: Vec<Option<String>>,
    ambient: bool,
    declarations: HashMap<SymbolId, Declaration>,
    declaration_sites: BTreeMap<u32, DeclarationSite>,
    references: Vec<RawReference>,
    missing_value_references: Vec<(SourceSite, SymbolId)>,
}
impl Collector<'_> {
    fn declaration(
        &mut self,
        symbol: Option<SymbolId>,
        name: &str,
        kind: NodeKind,
        span: Span,
    ) -> Option<String> {
        let symbol = symbol?;
        let scope: Vec<_> = self.scope.path.iter().map(String::as_str).collect();
        let id = GraphBuilder::node_id(kind, self.file, &scope, name).ok()?;
        let ambiguous = !self.scoping.symbol_redeclarations(symbol).is_empty();
        self.declaration_sites.insert(
            span.start,
            DeclarationSite {
                id: id.clone(),
                ambiguous,
                class_value: false,
            },
        );
        // Merged symbols have no unique reference target, regardless of declaration order.
        if !ambiguous {
            self.declarations.insert(
                symbol,
                Declaration {
                    id: id.clone(),
                    site: SourceSite::new(self.file, self.lines, span),
                    kind,
                },
            );
        }
        Some(id)
    }
}
impl<'a> Visit<'a> for Collector<'_> {
    fn enter_scope(&mut self, flags: ScopeFlags, _: &Cell<Option<ScopeId>>) {
        self.scope.enter(flags);
    }
    fn leave_scope(&mut self) {
        self.scope.leave();
    }
    fn visit_ts_namespace_declaration(&mut self, n: &TSNamespaceDeclaration<'a>) {
        let ambient = self.ambient;
        self.ambient |= n.declare;
        self.scope.path.push(n.id.name.to_string());
        walk::walk_ts_namespace_declaration(self, n);
        self.scope.path.pop();
        self.ambient = ambient;
    }
    fn visit_ts_external_module_declaration(&mut self, n: &TSExternalModuleDeclaration<'a>) {
        let ambient = self.ambient;
        self.ambient = true;
        walk::walk_ts_external_module_declaration(self, n);
        self.ambient = ambient;
    }
    fn visit_ts_global_declaration(&mut self, n: &TSGlobalDeclaration<'a>) {
        let ambient = self.ambient;
        self.ambient = true;
        walk::walk_ts_global_declaration(self, n);
        self.ambient = ambient;
    }
    fn visit_class(&mut self, c: &Class<'a>) {
        let id = if c.r#type == ClassType::ClassDeclaration {
            c.id.as_ref().and_then(|id| {
                self.declaration(
                    id.symbol_id.get(),
                    id.name.as_str(),
                    NodeKind::Class,
                    c.span,
                )
            })
        } else {
            None
        };
        if let Some(declaration) = self.declaration_sites.get_mut(&c.span.start) {
            declaration.class_value = !c.declare && !self.ambient;
        }
        self.classes.push(id.clone());
        self.consumers.push(id);
        walk::walk_class(self, c);
        self.consumers.pop();
        self.classes.pop();
    }
    fn visit_ts_interface_declaration(&mut self, i: &TSInterfaceDeclaration<'a>) {
        let id = self.declaration(
            i.id.symbol_id.get(),
            i.id.name.as_str(),
            NodeKind::Interface,
            i.span,
        );
        self.consumers.push(id);
        walk::walk_ts_interface_declaration(self, i);
        self.consumers.pop();
    }
    fn visit_method_definition(&mut self, m: &MethodDefinition<'a>) {
        let owner = self.classes.last().cloned().flatten();
        let id = if m.kind == MethodDefinitionKind::Constructor {
            owner
        } else {
            owner.and_then(|owner| {
                m.key.static_name().map(|name| {
                    GraphBuilder::method_id(
                        &owner,
                        if m.r#static { "static" } else { "instance" },
                        &name,
                    )
                })
            })
        };
        self.consumers.push(id);
        walk::walk_method_definition(self, m);
        self.consumers.pop();
    }
    fn visit_identifier_reference(&mut self, i: &IdentifierReference<'a>) {
        let Some(reference_id) = i.reference_id.get() else {
            return;
        };
        let reference = self.scoping.get_reference(reference_id);
        if let Some(symbol) = reference.symbol_id() {
            self.references.push(RawReference {
                site: SourceSite::new(self.file, self.lines, i.span),
                symbol,
                consumer: self.consumers.last().cloned().flatten(),
            });
        } else if let Some(symbol) = self.scoping.find_binding(reference.scope_id(), i.name) {
            // A type-only import can be lexically visible but invalid as a value.
            // Retain the exact scoped site for diagnostics, without resolving it.
            self.missing_value_references
                .push((SourceSite::new(self.file, self.lines, i.span), symbol));
        }
    }
}
fn parse_file(file: &str, source: &str) -> FileFacts {
    let allocator = Allocator::default();
    let parsed = Parser::new(
        &allocator,
        source,
        if file.ends_with(".tsx") {
            SourceType::tsx()
        } else {
            SourceType::ts()
        }
        .with_module(true),
    )
    .parse();
    let mut facts = FileFacts::default();
    if parsed.panicked || !parsed.diagnostics.is_empty() {
        facts.failed = true;
    }
    let semantic = SemanticBuilder::new()
        .with_check_syntax_error(true)
        .build(&parsed.program);
    if !semantic.diagnostics.is_empty() {
        facts.failed = true;
    }
    if facts.failed {
        facts.diagnostics.push(diagnostic(
            &SourceSite::start(file),
            &UnresolvedReason::ParseIncomplete,
        ));
        return facts;
    }
    let scoping = semantic.semantic.scoping();
    let lines = LineIndex::new(source);
    let mut collector = Collector {
        file,
        lines: &lines,
        scoping,
        scope: LexicalScope::default(),
        consumers: vec![],
        classes: vec![],
        ambient: file.ends_with(".d.ts"),
        declarations: HashMap::new(),
        declaration_sites: BTreeMap::new(),
        references: vec![],
        missing_value_references: vec![],
    };
    collector.visit_program(&parsed.program);
    facts.references = collector.references;
    facts.missing_value_references = collector.missing_value_references;
    for entry in &parsed.module_record.import_entries {
        let (exported, unsupported) = match &entry.import_name {
            ImportImportName::Name(n) => (n.name.to_string(), false),
            ImportImportName::Default(_) => ("default".into(), true),
            ImportImportName::NamespaceObject => ("*".into(), true),
        };
        facts.imports.push(RawImport {
            request_line: lines.at(entry.module_request.span.start),
            site: SourceSite::new(file, &lines, entry.local_name.span),
            specifier: entry.module_request.name.to_string(),
            exported,
            local: Some(entry.local_name.name.to_string()),
            type_only: entry.is_type,
            symbol: scoping.get_root_binding(entry.local_name.name.as_str().into()),
            unsupported,
        });
    }
    for entry in &parsed.module_record.local_export_entries {
        let ExportExportName::Name(exported) = &entry.export_name else {
            continue;
        };
        let symbol = entry
            .local_name
            .name()
            .and_then(|local| scoping.get_root_binding(local.as_str().into()));
        if symbol.is_none() {
            facts.failed = true;
            facts.diagnostics.push(diagnostic(
                &SourceSite::new(file, &lines, exported.span),
                &UnresolvedReason::ParseIncomplete,
            ));
        }
        if symbol.is_some_and(|symbol| {
            !scoping.symbol_redeclarations(symbol).is_empty()
                || facts
                    .imports
                    .iter()
                    .any(|import| import.symbol == Some(symbol))
        }) {
            facts.diagnostics.push(diagnostic(
                &SourceSite::new(file, &lines, exported.span),
                &UnresolvedReason::UnsupportedExport,
            ));
        }
        // A real export of a function/variable is distinct from a missing export.
        let declaration = symbol.and_then(|symbol| collector.declarations.get(&symbol));
        facts.exports.insert(
            exported.name.to_string(),
            declaration.map(|decl| (decl.clone(), entry.is_type)),
        );
    }
    for entry in parsed
        .module_record
        .indirect_export_entries
        .iter()
        .chain(parsed.module_record.star_export_entries.iter())
    {
        if let Some(request) = &entry.module_request {
            facts.reexports.push((
                SourceSite::new(file, &lines, entry.span),
                request.name.to_string(),
            ));
        }
    }
    // Side-effect imports have no binding or representable consumer, but remain visible.
    for (request, occurrences) in &parsed.module_record.requested_modules {
        for occurrence in occurrences {
            if occurrence.is_import
                && !parsed
                    .module_record
                    .import_entries
                    .iter()
                    .any(|entry| entry.module_request.span == occurrence.span)
            {
                facts.imports.push(RawImport {
                    request_line: lines.at(occurrence.span.start),
                    site: SourceSite::new(file, &lines, occurrence.span),
                    specifier: request.to_string(),
                    exported: String::new(),
                    local: None,
                    type_only: occurrence.is_type,
                    symbol: None,
                    unsupported: true,
                });
            }
        }
    }
    facts.declarations = collector.declarations;
    facts.declaration_sites = collector.declaration_sites;
    facts.imports.sort_by_key(|i| i.site.start);
    facts
}

pub(crate) fn is_relative(specifier: &str) -> bool {
    specifier.starts_with("./") || specifier.starts_with("../")
}
// External identities are not repository paths and never trigger filesystem reads.
fn is_external_specifier(specifier: &str) -> bool {
    let name = if let Some(name) = specifier.strip_prefix("node:") {
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/'))
        {
            return false;
        }
        name
    } else {
        specifier
    };
    !name.is_empty()
        && !name.starts_with('#')
        && !name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, ':' | '\\' | '?' | '%'))
        && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
}
// Only after checked_request, for written matches with unsupported settings
// or a missing .js in a TypeScript project using Node extension substitution.
// No alias or package lookup. Require a unique canonical match inside both
// the discovered set and the project scope. Never feed this to resolve_target.
fn physical_request(
    root: &RepositoryRoot,
    file: &str,
    spec: &str,
    scope: &std::collections::BTreeSet<String>,
    files: &BTreeMap<String, Arc<FileFacts>>,
) -> Option<String> {
    if !spec
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b"._-/ ".contains(&c))
    {
        return None;
    }
    let base = root.path().join(file);
    let dir = base.parent()?;
    // Do not probe a path that can change meaning across a symlink/..
    // pair. Only initial parent components may move up the source tree.
    if spec
        .split('/')
        .skip_while(|s| matches!(*s, "." | ".."))
        .any(|s| matches!(s, "" | "." | ".."))
    {
        return None;
    }
    let mut result = None;
    let candidates = if spec.ends_with(".ts") || spec.ends_with(".tsx") {
        vec![spec.to_owned()]
    } else if let Some(stem) = spec.strip_suffix(".js") {
        // No physical pairing in the presence of a JS file, declaration,
        // symlink or ambiguous filesystem outcome.
        if stem.ends_with(".d")
            || [spec, &format!("{stem}.d.ts")].iter().any(|p| {
                !fs::symlink_metadata(normalized(&dir.join(p)))
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            })
        {
            return None;
        }
        vec![format!("{stem}.ts"), format!("{stem}.tsx")]
    } else {
        vec![
            format!("{spec}.ts"),
            format!("{spec}.tsx"),
            format!("{spec}/index.ts"),
            format!("{spec}/index.tsx"),
        ]
    };
    for candidate in candidates {
        let p = dir.join(candidate);
        let canonical = normalized(&p);
        let key = canonical.strip_prefix(root.path()).ok()?.to_str()?;
        if spec.ends_with(".js") {
            // Discovery canonicalizes aliases. A competing unindexed path
            // must not silently disappear when checking the other extension.
            match fs::symlink_metadata(&canonical) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Ok(meta) if meta.is_file() && files.contains_key(key) => {}
                _ => return None,
            }
        }
        if let Some(facts) = files.get(key) {
            if result.is_some()
                || facts.failed
                || !scope.contains(key)
                || p.canonicalize().ok()? != canonical
            {
                return None;
            }
            result = Some(key.into());
        }
    }
    result
}
#[derive(Default)]
struct ResolvedFiles {
    value: Option<String>,
    path: Option<String>,
}
fn resolve_target(
    root: &RepositoryRoot,
    filesystem: &RootFileSystem,
    resolver: &ResolverGeneric<RootFileSystem>,
    files: &BTreeMap<String, Arc<FileFacts>>,
    (file, raw): (&str, &RawImport),
    config: &ConfigImpact,
    resolved: &mut ResolvedFiles,
) -> Resolution {
    let unresolved = |reason| Resolution::Unresolved { reason };
    if files[file].failed || (raw.local.is_some() && raw.symbol.is_none()) {
        return unresolved(UnresolvedReason::ParseIncomplete);
    }
    // TypeScript substitutes a .ts source for a .js import. Only follow an
    // explicit identity mapping, and only into the discovered source set.
    let alias = raw
        .specifier
        .split_once('/')
        .is_some_and(|(dir, _)| config.identity.iter().any(|d| d == dir));
    if alias && !is_external_specifier(&raw.specifier) {
        return unresolved(UnresolvedReason::BoundaryViolation);
    }
    let target = if alias {
        let Some(stem) = raw.specifier.strip_suffix(".js") else {
            return unresolved(UnresolvedReason::UnsupportedConfig);
        };
        let path = root.path().join(format!("{stem}.ts"));
        if filesystem.candidate(&path).is_err() {
            return unresolved(UnresolvedReason::BoundaryViolation);
        }
        let Ok(target) = root.relative_path(&path) else {
            return unresolved(UnresolvedReason::MissingModule);
        };
        Some(target)
    } else if is_relative(&raw.specifier) {
        if checked_request(filesystem, file, &raw.specifier).is_err() {
            return unresolved(UnresolvedReason::BoundaryViolation);
        }
        if config.relative {
            return unresolved(UnresolvedReason::UnsupportedConfig);
        }
        filesystem.denied.store(false, Ordering::Relaxed);
        let resolved = resolver.resolve_file(root.path().join(file), &raw.specifier);
        // Oxc caches denied probes as misses. Never reuse those entries, even
        // when a later extension matched. The resolver lives for one snapshot.
        if filesystem.denied.load(Ordering::Relaxed) {
            resolver.clear_cache();
            if resolved.is_err() {
                return unresolved(UnresolvedReason::BoundaryViolation);
            }
        }
        let Ok(resolved) = resolved else {
            return unresolved(UnresolvedReason::MissingModule);
        };
        let Ok(target) = root.relative_path(resolved.path()) else {
            return unresolved(UnresolvedReason::BoundaryViolation);
        };
        Some(target)
    } else {
        None
    };
    if let Some(target) = target {
        let Some(target_facts) = files.get(&target) else {
            return unresolved(UnresolvedReason::MissingModule);
        };
        if target_facts.failed {
            return unresolved(UnresolvedReason::ParseIncomplete);
        }
        // A resolved file request need not have a named, used binding.
        if is_relative(&raw.specifier) {
            resolved.path = Some(target.clone());
        }
        if raw.unsupported {
            return unresolved(UnresolvedReason::UnsupportedImport);
        }
        return match target_facts.exports.get(&raw.exported) {
            Some(Some((declaration, type_only))) => Resolution::LocalSymbol {
                id: declaration.id.clone(),
                file: target,
                declaration: declaration.site.clone(),
                kind: declaration.kind,
                export_type_only: *type_only,
            },
            Some(None) => {
                resolved.value = Some(target);
                unresolved(UnresolvedReason::UnsupportedExport)
            }
            None => unresolved(if target_facts.reexports.is_empty() {
                UnresolvedReason::MissingExport
            } else {
                UnresolvedReason::UnsupportedExport
            }),
        };
    }
    if !is_external_specifier(&raw.specifier) {
        return unresolved(UnresolvedReason::BoundaryViolation);
    }
    // Validated explicit node: identities cannot be redirected by repository aliases.
    // ORM edges rely on package identity even when the root has no options.
    // A nested project may redirect any of the three package specifiers.
    let orm = matches!(
        raw.specifier.as_str(),
        "typeorm" | "@nestjs/typeorm" | "@prisma/client"
    );
    if (config.bare || orm)
        && !raw.specifier.starts_with("node:")
        && !config.unshadowed_package(file, &raw.specifier)
    {
        return unresolved(UnresolvedReason::UnsupportedConfig);
    }
    if raw.unsupported {
        return unresolved(UnresolvedReason::UnsupportedImport);
    }
    let parts: Vec<_> = raw.specifier.split('/').collect();
    let package_root = if raw.specifier.starts_with('@') {
        if parts.len() < 2 || parts[0].len() == 1 {
            return unresolved(UnresolvedReason::UnsupportedImport);
        }
        parts[..2].join("/")
    } else {
        parts[0].into()
    };
    Resolution::ExternalSymbol {
        id: GraphBuilder::external_id(&raw.specifier, &raw.exported),
        specifier: raw.specifier.clone(),
        exported_name: raw.exported.clone(),
        package_root,
    }
}

fn normalized(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            other => result.push(other.as_os_str()),
        }
    }
    result
}
#[derive(Clone)]
struct RootFileSystem {
    nested_build: bool,
    root: RepositoryRoot,
    denied: Arc<AtomicBool>,
}
impl RootFileSystem {
    fn candidate(&self, path: &Path) -> io::Result<PathBuf> {
        let path = normalized(path);
        let denied = || io::Error::new(io::ErrorKind::PermissionDenied, "repository boundary");
        let relative = path.strip_prefix(self.root.path()).map_err(|_| denied())?;
        if discovery::excluded(relative, self.nested_build) {
            return Err(denied());
        }
        // Check the nearest existing ancestor too: missing leaves can hide an
        // outside-root directory symlink. No source/config bytes are read here.
        let mut ancestor = path.as_path();
        loop {
            match fs::symlink_metadata(ancestor) {
                Ok(_) => break,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    ancestor = ancestor.parent().ok_or_else(denied)?;
                }
                Err(e) => return Err(e),
            }
        }
        let canonical = fs::canonicalize(ancestor)?;
        if canonical != self.root.path() {
            let relative = self.root.relative_path(&canonical).map_err(|_| denied())?;
            if discovery::excluded(Path::new(&relative), self.nested_build)
                || self.nested_build
                    && canonical != ancestor
                    && (discovery::logical_excluded(Path::new(&relative))
                        || discovery::logical_excluded(
                            ancestor
                                .strip_prefix(self.root.path())
                                .map_err(|_| denied())?,
                        ))
            {
                return Err(denied());
            }
        }
        Ok(path)
    }
    fn checked(&self, path: &Path) -> io::Result<PathBuf> {
        // Module resolution needs no package source/metadata in the supported
        // relative-only mode. Stop package ancestry probing at this boundary.
        if path.file_name().is_some_and(|n| n == "package.json") {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.candidate(path).inspect_err(|e| {
            if e.kind() == io::ErrorKind::PermissionDenied {
                self.denied.store(true, Ordering::Relaxed);
            }
        })
    }
}
impl FileSystem for RootFileSystem {
    fn new() -> Self {
        panic!("RootFileSystem requires an explicit RepositoryRoot")
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(self.checked(path)?)
    }
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        fs::read_to_string(self.checked(path)?)
    }
    fn metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        Ok(fs::metadata(self.checked(path)?)?.into())
    }
    fn symlink_metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        Ok(fs::symlink_metadata(self.checked(path)?)?.into())
    }
    fn read_link(&self, path: &Path) -> Result<PathBuf, ResolveError> {
        Ok(fs::read_link(self.checked(path)?)?)
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        fs::canonicalize(self.checked(path)?)
    }
}
fn checked_request(
    filesystem: &RootFileSystem,
    file: &str,
    specifier: &str,
) -> io::Result<PathBuf> {
    if specifier.contains('\\') || specifier.chars().any(char::is_control) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let parent = filesystem.root.path().join(file);
    filesystem.candidate(
        &parent
            .parent()
            .unwrap_or(filesystem.root.path())
            .join(specifier),
    )
}

#[derive(Default)]
struct ConfigImpact {
    inherited: bool,
    written_sources: std::collections::BTreeSet<String>,
    virtual_root_sources: std::collections::BTreeSet<String>,
    bare: bool,
    relative: bool,
    identity: Vec<String>,
    scopes: Option<ScopedImports>,
}

struct ScopedImports {
    base: Option<PathBuf>,
    patterns: Vec<String>,
    source_alias: Option<(String, PathBuf)>,
    owners: std::collections::BTreeSet<String>,
}

impl ConfigImpact {
    fn plain(root: &RepositoryRoot, raw: &serde_json::Value, sources: &[String]) -> Self {
        Self {
            scopes: Some(ScopedImports {
                base: None,
                patterns: Vec::new(),
                source_alias: None,
                owners: project_sources(root, raw, sources),
            }),
            ..Self::default()
        }
    }
    fn declaration_scope(&self, file: &str) -> Option<&'static str> {
        if self.inherited {
            Some("extends")
        } else {
            self.virtual_root_sources
                .contains(file)
                .then_some("rootDirs")
        }
    }

    fn can_cite_source(&self, file: &str) -> bool {
        self.declaration_scope(file).is_some()
            || (self.bare || !self.identity.is_empty())
                && self
                    .scopes
                    .as_ref()
                    .is_some_and(|s| s.owners.contains(file))
    }

    // A written import and matching TS export can be cited even if full
    // resolution is unsupported. No directory lookup or index probing.
    fn source_class(
        &self,
        root: &RepositoryRoot,
        files: &BTreeMap<String, Arc<FileFacts>>,
        file: &str,
        raw: &RawImport,
    ) -> Option<String> {
        let key = self.source_file(root, files, file, raw, false)?;
        let (decl, type_only) = files.get(&key)?.exports.get(&raw.exported)?.as_ref()?;
        (!type_only && decl.kind == NodeKind::Class).then(|| decl.id.clone())
    }
    fn source_file(
        &self,
        root: &RepositoryRoot,
        files: &BTreeMap<String, Arc<FileFacts>>,
        file: &str,
        raw: &RawImport,
        trace: bool,
    ) -> Option<String> {
        let mut spec = raw.specifier.as_str();
        if raw.unsupported || raw.type_only || !self.can_cite_source(file) {
            return None;
        }
        let base = if is_relative(spec) {
            root.path().join(file).parent()?.to_owned()
        } else if is_external_specifier(spec) {
            let config = self.scopes.as_ref()?;
            if config.patterns.is_empty() {
                config.base.clone()?
            } else {
                let (prefix, dir) = config.source_alias.as_ref()?;
                spec = spec.strip_prefix(prefix)?;
                dir.clone()
            }
        } else {
            return None;
        };
        // Spaces in relative trace paths are significant. The unmodified
        // spelling still has to match a canonical, indexed file below.
        let allow_space = trace && is_relative(spec);
        if !spec.bytes().all(|c| {
            c.is_ascii_alphanumeric() || b"./_-".contains(&c) || (allow_space && c == b' ')
        }) {
            return None;
        }
        // The trace may also cite literal Nest stems under extends. Keep
        // unsupported file extensions and directory lookups out of scope.
        let path = match Path::new(spec).extension().and_then(|s| s.to_str()) {
            Some("ts" | "tsx") => base.join(spec),
            Some("js") => base.join(spec).with_extension("ts"),
            Some("controller") | None => base.join(format!("{spec}.ts")),
            Some(
                "service" | "repository" | "entity" | "model" | "mapper" | "usecase" | "adapter"
                | "provider" | "resolver" | "handler" | "util" | "utils" | "helper",
            ) if trace => base.join(format!("{spec}.ts")),
            _ => return None,
        };
        let target = normalized(&path);
        let key = target.strip_prefix(root.path()).ok()?.to_str()?;
        let facts = files.get(key)?;
        if !self.can_cite_source(key) || path.canonicalize().ok()? != target {
            return None;
        }
        (!facts.failed && facts.exports.contains_key(&raw.exported)).then(|| key.to_owned())
    }

    // Only ENOENT is proof. Never follow a symlink or infer that a paths
    // substitution failed just because it isn't indexed.
    fn unshadowed_package(&self, file: &str, specifier: &str) -> bool {
        let Some(config) = &self.scopes else {
            return false;
        };
        if !config.owners.contains(file)
            || config.patterns.iter().any(|p| {
                if let Some((prefix, suffix)) = p.split_once('*') {
                    specifier.starts_with(prefix) && specifier.ends_with(suffix)
                } else {
                    specifier == p
                }
            })
        {
            return false;
        }
        let absent = |name: &str| {
            config.base.as_ref().is_none_or(|base| {
                fs::symlink_metadata(base.join(name))
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            })
        };
        match specifier.split_once('/') {
            // A local scoped package would require its scope directory.
            Some((scope, _)) if scope.starts_with('@') && scope.len() >= 2 => absent(scope),
            // TypeORM is the unscoped ORM recognizer. Unlike a scope, a bare
            // package can also be shadowed by source and declaration files.
            None if specifier == "typeorm" => [
                "", ".ts", ".tsx", ".d.ts", ".js", ".jsx", ".json", ".mts", ".cts", ".d.mts",
                ".d.cts", ".mjs", ".cjs",
            ]
            .iter()
            .all(|ext| absent(&format!("{specifier}{ext}"))),
            _ => false,
        }
    }
}

fn no_nested_config(root: &RepositoryRoot, source: &Path) -> bool {
    source
        .ancestors()
        .skip(1)
        .take_while(|p| !p.as_os_str().is_empty())
        .all(|dir| {
            fs::symlink_metadata(root.path().join(dir).join("tsconfig.json"))
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        })
}

// A reference path alone says nothing about ownership. Support the root's
// default TS/TSX inputs and explicit directory trees. More general globs
// require the full TypeScript project model, so keep them unknown.
fn project_sources(
    root: &RepositoryRoot,
    raw: &serde_json::Value,
    sources: &[String],
) -> std::collections::BTreeSet<String> {
    project_paths(root, raw, sources, false)
}
// Apply the same ownership rules before walking a normally excluded
// directory. Its files still need individual inclusion checks.
fn project_paths(
    root: &RepositoryRoot,
    raw: &serde_json::Value,
    sources: &[String],
    directory: bool,
) -> std::collections::BTreeSet<String> {
    let mut extension_trees = Vec::new();
    let mut excluded_parts = Vec::new();
    let mut excluded_workspaces = Vec::new();
    let mut excluded_basenames = Vec::new();
    let mut excluded_children = Vec::new();
    // TypeScript may run on a case-insensitive host. Withhold ownership
    // for case-only matches too, without probing excluded directories.
    let folded = |path: &Path| PathBuf::from(path.to_string_lossy().to_uppercase());
    let mut trees = |key: &str| -> Option<Vec<PathBuf>> {
        let Some(paths) = raw.get(key) else {
            return Some(Vec::new());
        };
        let mut dirs = Vec::new();
        for v in paths.as_array()? {
            let path = v.as_str()?;
            let literal = |s: &str| {
                !matches!(s, "" | "." | "..")
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            };
            if key == "exclude" {
                if let Some(pattern) = path.strip_prefix("**/") {
                    let (leading, part) = pattern
                        .strip_prefix('*')
                        .map_or((false, pattern), |s| (true, s));
                    let (trailing, part) =
                        part.strip_suffix('*').map_or((false, part), |s| (true, s));
                    if literal(part)
                        && match (leading, trailing) {
                            (false, false) => true,
                            (true, false) => {
                                part.starts_with('.')
                                    || part.ends_with(".ts")
                                    || part.ends_with(".tsx")
                            }
                            (true, true) => part.starts_with('.'),
                            _ => false,
                        }
                    {
                        excluded_parts.push((leading, part.to_uppercase(), trailing));
                        continue;
                    }
                    return None;
                }
                // An exact subtree one directory below a workspace parent.
                if let Some((parent, child)) = path.split_once("/*/")
                    && parent.split('/').all(literal)
                    && literal(child)
                {
                    excluded_workspaces
                        .push((PathBuf::from(parent.to_uppercase()), child.to_uppercase()));
                    continue;
                }
            }
            // A single wildcard in a root basename can also match a
            // directory. Exclude that entire first component without
            // traversing it, including case variants on insensitive hosts.
            if key == "exclude"
                && let Some((prefix, suffix)) = path.split_once('*')
                && !prefix.is_empty()
                && (suffix.ends_with(".ts") || suffix.ends_with(".tsx"))
                && prefix
                    .bytes()
                    .chain(suffix.bytes())
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                excluded_basenames.push((prefix.to_uppercase(), suffix.to_uppercase()));
                continue;
            }
            // Keep extension globs distinct from plain directory trees:
            // src/**/*.ts does not claim sibling TSX sources.
            if key == "include"
                && let Some((parent, ext)) = path
                    .rsplit_once("/**/*.")
                    .or_else(|| path.strip_prefix("**/*.").map(|ext| (".", ext)))
                && matches!(ext, "ts" | "tsx" | "d.ts")
                && !parent.is_empty()
                && !parent.contains(['*', '?', '\\', '$'])
                && Path::new(parent)
                    .components()
                    .all(|part| matches!(part, Component::CurDir | Component::Normal(_)))
            {
                extension_trees.push((normalized(&root.path().join(parent)), format!(".{ext}")));
                continue;
            }
            // TypeScript excludes matching child directories as well as files.
            // Only for exclude, dir/* therefore prunes the whole subtree.
            let children_only = key == "exclude" && path.ends_with("/*");
            let path = match (key, path.strip_suffix("/**/*")) {
                (_, Some(tree)) => tree,
                ("exclude", None) => path.strip_suffix("/*").unwrap_or(path),
                _ => path,
            };
            if path.is_empty()
                || path.contains(['*', '?', '\\', '$'])
                || Path::new(path).is_absolute()
            {
                return None;
            }
            let dir = normalized(&root.path().join(path));
            if children_only {
                excluded_children.push(folded(&dir));
            } else {
                dirs.push(dir);
            }
        }
        Some(dirs)
    };
    let (Some(included), Some(mut excluded)) = (trees("include"), trees("exclude")) else {
        return Default::default();
    };
    let implicit = raw.get("include").is_none();
    // Explicit declaration inputs are additive to include. Never read or
    // traverse them, or infer a default include from a files-only project.
    if let Some(files) = raw.get("files")
        && (implicit
            || !files.as_array().is_some_and(|items| {
                items.iter().all(|v| {
                    v.as_str().is_some_and(|s| {
                        s.ends_with(".d.ts")
                            && !s.contains(['*', '?', '\\', '$', ':', '\0'])
                            && Path::new(s)
                                .components()
                                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
                    })
                })
            }))
    {
        return Default::default();
    }
    for key in ["outDir", "declarationDir"] {
        if let Some(value) = raw["compilerOptions"].get(key) {
            let Some(dir) = value.as_str() else {
                return Default::default();
            };
            if dir.contains(['$', '\\']) {
                return Default::default();
            }
            excluded.push(normalized(&root.path().join(dir)));
        }
    }
    sources
        .iter()
        .filter(|file| {
            let source = Path::new(file);
            let path = root.path().join(source);
            if !implicit
                && !extension_trees.iter().any(|(dir, suffix)| {
                    if directory {
                        (path.starts_with(dir) || dir.starts_with(&path))
                            && matches!(suffix.as_str(), ".ts" | ".tsx")
                    } else {
                        path.starts_with(dir) && file.ends_with(suffix)
                    }
                })
                && !included.iter().any(|dir| {
                    (directory && dir.starts_with(&path))
                        || path.starts_with(dir) && (dir.extension().is_none() || dir == &path)
                })
            {
                return false;
            }
            if !excluded_basenames.is_empty()
                && let Some(first) = source.components().next()
            {
                let first = first.as_os_str().to_string_lossy().to_uppercase();
                if excluded_basenames.iter().any(|(prefix, suffix)| {
                    first
                        .strip_prefix(prefix)
                        .is_some_and(|rest| rest.ends_with(suffix))
                }) {
                    return false;
                }
            }
            if !excluded_children.is_empty()
                && let Some(parent) = path.parent()
            {
                let parent = folded(parent);
                if excluded_children.iter().any(|dir| parent.starts_with(dir)) {
                    return false;
                }
            }
            if !excluded_workspaces.is_empty() {
                let relative = folded(source);
                if excluded_workspaces.iter().any(|(parent, child)| {
                    relative.strip_prefix(parent).is_ok_and(|suffix| {
                        suffix
                            .components()
                            .nth(1)
                            .is_some_and(|c| c.as_os_str() == child.as_str())
                    })
                }) {
                    return false;
                }
            }
            if source.components().any(|c| {
                let part = c.as_os_str().to_string_lossy();
                part.starts_with('.')
                    || matches!(part.as_ref(), "bower_components" | "jspm_packages")
                    || !excluded_parts.is_empty() && {
                        let part = part.to_uppercase();
                        excluded_parts.iter().any(|(leading, text, trailing)| {
                            if *trailing {
                                part.contains(text)
                            } else if *leading {
                                part.ends_with(text)
                            } else {
                                part == *text
                            }
                        })
                    }
            }) || excluded.iter().any(|dir| path.starts_with(dir))
                || file.ends_with(".tsx")
                    && sources
                        .binary_search_by(|s| s.as_str().cmp(&file[..file.len() - 1]))
                        .is_ok()
            {
                return false;
            }
            (!directory
                || fs::symlink_metadata(path.join("tsconfig.json"))
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound))
                && no_nested_config(root, source)
        })
        .cloned()
        .collect()
}

struct ProjectConfig {
    file: String,
    path: PathBuf,
    source: String,
    raw: serde_json::Value,
}
impl ProjectConfig {
    fn single_root(&self, root: &RepositoryRoot) -> bool {
        let opts = &self.raw["compilerOptions"];
        self.path == root.path().join("tsconfig.json")
            && self.raw.get("extends").is_none()
            && self.raw.get("references").is_none()
            && opts.get("moduleSuffixes").is_none()
            && opts.get("rootDirs").is_none()
    }
    // A nested domain called build can be source when compiler output has
    // an explicit, separate location. Ambiguous settings keep exclusions.
    fn allows_nested_build(&self, root: &RepositoryRoot) -> bool {
        self.single_root(root)
            && self.raw["compilerOptions"]["outDir"]
                .as_str()
                .is_some_and(|v| {
                    let dir = v.strip_prefix("./").unwrap_or(v);
                    !dir.is_empty()
                        && !dir.eq_ignore_ascii_case("src")
                        && dir
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                        && match fs::symlink_metadata(root.path().join(dir)) {
                            Ok(meta) => meta.is_dir(),
                            Err(e) => e.kind() == io::ErrorKind::NotFound,
                        }
                })
    }
}

fn read_config(root: &RepositoryRoot) -> Result<Option<ProjectConfig>, String> {
    let Some(file) = discovery::discover_tsconfig(root)? else {
        return Ok(None);
    };
    let path = root.resolve(&file)?;
    let source =
        fs::read_to_string(&path).map_err(|_| "resolver config cannot be read".to_owned())?;
    // Oxc 11.24.3 drops moduleSuffixes during typed deserialization. Inspect
    // the same JSONC structurally before that information is lost.
    let mut json = source.trim_start_matches('\u{feff}').as_bytes().to_vec();
    json_strip_comments::strip_slice(&mut json)
        .map_err(|_| "resolver config cannot be parsed".to_owned())?;
    let raw: serde_json::Value = if json.iter().all(u8::is_ascii_whitespace) {
        serde_json::json!({})
    } else {
        serde_json::from_slice(&json).map_err(|_| "resolver config cannot be parsed".to_owned())?
    };
    Ok(Some(ProjectConfig {
        file,
        path,
        source,
        raw,
    }))
}

fn check_config(
    root: &RepositoryRoot,
    filesystem: &RootFileSystem,
    config: Option<ProjectConfig>,
    sources: &[String],
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<ConfigImpact, String> {
    let Some(ProjectConfig {
        file,
        path,
        source,
        raw,
    }) = config
    else {
        return Ok(ConfigImpact::plain(root, &serde_json::Value::Null, sources));
    };
    let site = SourceSite::start(&file);
    let module_suffixes = raw
        .get("compilerOptions")
        .and_then(serde_json::Value::as_object)
        .is_some_and(|options| options.contains_key("moduleSuffixes"));
    let config = TsConfig::parse(true, &path, &path, source)
        .map_err(|_| "resolver config cannot be parsed".to_owned())?;
    // Unevaluated inherited/project settings can change relative lookup too.
    // paths/baseUrl alone affect bare specifiers, not the supported relative lookup.
    // The supported config anchor is the project root. A symlink to a
    // nested config can move paths and baseUrl independently of the root.
    let custom = path.parent() != Some(root.path()) || module_suffixes;
    let virtual_roots = config.compiler_options.root_dirs.is_some();
    let inherited_or_custom = custom || config.extends.is_some() || virtual_roots;
    let relative = inherited_or_custom || !config.references.is_empty();
    let mut impact = ConfigImpact {
        inherited: !custom && config.extends.is_some() && !virtual_roots,
        written_sources: Default::default(),
        // An overlay can redirect a relative request. Cite only physical
        // matches with both files owned by this project. Never probe other roots.
        virtual_root_sources: if virtual_roots
            && !custom
            && config.extends.is_none()
            && config.references.is_empty()
        {
            project_sources(root, &raw, sources)
        } else {
            Default::default()
        },
        relative,
        identity: Vec::new(),
        scopes: None,
        bare: relative
            || config.compiler_options.base_url.is_some()
            || config.compiler_options.paths.is_some(),
    };
    if !impact.bare {
        return Ok(ConfigImpact::plain(root, &raw, sources));
    }
    // Do not follow unsupported config chains. Validate their direct path
    // boundaries without reading referenced configs or sources.
    // A project reference does not inherit compiler options or redirect
    // a scoped specifier. Keep its boundary diagnostic and withhold local
    // resolution, independently of the importing project's scope checks.
    let reference_violation = config
        .references
        .iter()
        .any(|r| filesystem.candidate(&root.path().join(&r.path)).is_err());
    if impact.inherited && !reference_violation {
        if config.references.is_empty() {
            impact.written_sources = project_sources(root, &raw, sources);
        } else if config.references.iter().all(|r| {
            let path = root.path().join(&r.path);
            path.parent() == Some(root.path())
                && path.extension().is_some_and(|e| e == "json")
                && fs::symlink_metadata(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        }) {
            // An isolated solution snapshot may omit all referenced configs.
            // Cite physical matches only, never infer ownership from empty
            // solution include/files lists. Keep any explicit exclusions.
            let mut scope = raw.clone();
            if let Some(object) = scope.as_object_mut() {
                for key in ["files", "include"] {
                    if object
                        .get(key)
                        .and_then(|v| v.as_array())
                        .is_some_and(Vec::is_empty)
                    {
                        object.remove(key);
                    }
                }
            }
            impact.written_sources = project_sources(root, &scope, sources);
        }
    }
    let mut candidates = Vec::new();
    if let Some(base) = &config.compiler_options.base_url {
        candidates.push(root.path().join(base));
    }
    if let Some(paths) = &config.compiler_options.paths {
        let base = root.path().join(
            config
                .compiler_options
                .base_url
                .as_deref()
                .unwrap_or(Path::new(".")),
        );
        for paths in paths.values() {
            for path in paths {
                candidates.push(base.join(path.to_string_lossy().split('*').next().unwrap_or("")));
            }
        }
    }
    if let Some(extends) = &config.extends {
        use oxc_resolver::ExtendsField;
        let values: Vec<&str> = match extends {
            ExtendsField::Single(s) => vec![s],
            ExtendsField::Multiple(v) => v.iter().map(String::as_str).collect(),
        };
        for value in values {
            if is_relative(value) || Path::new(value).is_absolute() {
                candidates.push(root.path().join(value));
            }
        }
    }
    let options_violation = candidates.iter().any(|p| filesystem.candidate(p).is_err());
    let violation = reference_violation || options_violation;
    if options_violation && !relative {
        // Out-of-scope paths/baseUrl prevent package resolution. Only
        // cite the literal package syntax in eligible project sources.
        // No alias target is opened and no external symbol is certified.
        impact.written_sources = project_sources(root, &raw, sources);
    }
    // A solution can delegate files under this root to another tsconfig
    // with its own aliases. Accept only disjoint project roots here.
    let separate_projects = config.references.iter().all(|r| {
        let project = normalized(&root.path().join(&r.path));
        !project.starts_with(root.path()) && !root.path().starts_with(project)
    });
    if !inherited_or_custom && !options_violation && separate_projects {
        let base = config
            .compiler_options
            .base_url
            .as_ref()
            .map(|path| root.path().join(path));
        let patterns = config
            .compiler_options
            .paths
            .as_ref()
            .map(|paths| paths.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        if base
            .as_ref()
            .is_none_or(|p| p.is_dir() && p.canonicalize().is_ok_and(|c| c == normalized(p)))
            && patterns.iter().all(|p| p.matches('*').count() <= 1)
        {
            // Only a single prefix with one literal local directory. An alias
            // observation does not resolve a graph import, even on a match.
            let source_alias = raw["compilerOptions"]["paths"]
                .as_object()
                .and_then(|paths| {
                    if paths.len() != 1 {
                        return None;
                    }
                    let (pattern, targets) = paths.iter().next()?;
                    let prefix = pattern.strip_suffix('*')?;
                    let [target] = targets.as_array()?.as_slice() else {
                        return None;
                    };
                    let dir = target.as_str()?.strip_suffix("/*")?;
                    let dir = dir.strip_prefix("./").unwrap_or(dir);
                    if !prefix.ends_with('/')
                        || !is_external_specifier(dir)
                        || !dir
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"./_-".contains(&b))
                    {
                        return None;
                    }
                    Some((
                        prefix.to_owned(),
                        base.as_deref().unwrap_or(root.path()).join(dir),
                    ))
                });
            impact.scopes = Some(ScopedImports {
                base,
                patterns,
                source_alias,
                owners: project_sources(root, &raw, sources),
            });
        }
    }
    // A wildcard, remapping, baseUrl or inherited option can also shadow
    // package imports. In those cases retain the conservative diagnostic.
    if !violation
        && !relative
        && config.compiler_options.base_url.is_none()
        && let Some(paths) = raw["compilerOptions"]["paths"].as_object()
        && !paths.is_empty()
        && let Some(identity) = paths
            .iter()
            .map(|(key, value)| {
                let dir = key.strip_suffix("/*")?;
                (!dir.is_empty()
                    && dir
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    && *value == serde_json::json!([format!("./{key}")]))
                .then(|| dir.to_owned())
            })
            .collect::<Option<Vec<_>>>()
    {
        impact.bare = false;
        impact.identity = identity;
        return Ok(impact);
    }
    diagnostics.push(diagnostic(
        &site,
        &if violation {
            UnresolvedReason::BoundaryViolation
        } else {
            UnresolvedReason::UnsupportedConfig
        },
    ));
    Ok(impact)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn filesystem_rejects_outside_and_excluded_bytes_before_reading() {
        let base = std::env::temp_dir().join(format!("resolver-fs-{}", std::process::id()));
        fs::create_dir_all(base.join("root/node_modules")).unwrap();
        fs::write(base.join("outside.ts"), [0xff]).unwrap();
        fs::write(base.join("root/node_modules/hidden.ts"), [0xff]).unwrap();
        std::os::unix::fs::symlink(base.join("outside.ts"), base.join("root/link.ts")).unwrap();
        let root = RepositoryRoot::open(&base.join("root")).unwrap();
        let filesystem = RootFileSystem {
            nested_build: false,
            root: root.clone(),
            denied: Arc::new(AtomicBool::new(false)),
        };
        for path in [
            base.join("outside.ts"),
            root.path().join("link.ts"),
            root.path().join("node_modules/hidden.ts"),
        ] {
            assert_eq!(
                filesystem.read(&path).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
            assert_eq!(
                filesystem.read_to_string(&path).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        }
        fs::remove_dir_all(base).unwrap();
    }
}

#[cfg(test)]
mod reference_lookup_tests {
    use super::*;

    #[test]
    fn duplicate_reference_keys_keep_first_match() {
        let path =
            std::env::temp_dir().join(format!("reference-duplicates-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        fs::write(
            path.join("main.ts"),
            "import {Token} from 'pkg'; class C { value = Token; }",
        )
        .unwrap();
        let mut resolver = ImportResolver::analyze(&RepositoryRoot::open(&path).unwrap()).unwrap();
        fs::remove_dir_all(&path).unwrap();
        let first = resolver.references[0].clone();
        let mut duplicate = first.clone();
        duplicate.consumer_id = None;
        resolver.references.insert(1, duplicate);
        assert_eq!(
            resolver.at_reference(&first.site.file, first.site.start),
            Some(&first)
        );
        assert_eq!(resolver.references().count(), 2);
    }

    #[test]
    fn merged_declaration_sites_are_retained_but_not_reference_targets() {
        for (index, declarations) in [
            "@Module({providers:[Service]}) class FeatureModule {} interface FeatureModule {}",
            "interface FeatureModule {} @Module({providers:[Service]}) class FeatureModule {}",
        ]
        .iter()
        .enumerate()
        {
            let path =
                std::env::temp_dir().join(format!("module-sites-{}-{index}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            let source = format!(
                "import {{Module}} from '@nestjs/common'; class Service {{}} {declarations}"
            );
            fs::write(path.join("main.ts"), &source).unwrap();
            let resolver = ImportResolver::analyze(&RepositoryRoot::open(&path).unwrap()).unwrap();
            let start = source.find("@Module").unwrap() as u32;
            let site = resolver.declaration_at("main.ts", start).unwrap();
            assert!(site.ambiguous);
            assert_eq!(
                site.id,
                GraphBuilder::node_id(NodeKind::Class, "main.ts", &[], "FeatureModule").unwrap()
            );
            let facts = parse_file("main.ts", &source);
            assert!(!facts.declarations.values().any(|d| d.id == site.id));
            fs::remove_dir_all(&path).unwrap();
        }
    }
}

#[cfg(test)]
mod class_value_tests {
    use super::*;

    #[test]
    fn class_value_requires_nonambient_source_and_restores_namespace_context() {
        for (file, source, values) in [
            (
                "main.ts",
                "abstract class Abstract {} declare class Ambient {} class Concrete {}",
                vec![true, false, true],
            ),
            ("main.d.ts", "class Ambient {}", vec![false]),
            (
                "main.ts",
                "declare namespace N { namespace Inner { class Ambient {} } } namespace M { class Concrete {} }",
                vec![false, true],
            ),
            (
                "main.ts",
                "declare module 'pkg' { class Ambient {} } class Concrete {}",
                vec![false, true],
            ),
            (
                "main.ts",
                "declare global { class Ambient {} } class Concrete {}",
                vec![false, true],
            ),
        ] {
            let facts = parse_file(file, source);
            assert_eq!(
                facts
                    .declaration_sites
                    .values()
                    .map(|d| d.class_value)
                    .collect::<Vec<_>>(),
                values,
                "{source}"
            );
        }
    }
}
