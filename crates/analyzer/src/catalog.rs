//! Opt-in declaration index. Facts describe syntax and conventions, never runtime edges.
use crate::{
    discovery::{self, RepositoryRoot},
    resolver::ImportResolver,
    source_index::{FileDigest, SourceIndex, digest},
    typescript::LineIndex,
};
use oxc_ast::ast::{
    BindingPattern, Declaration, ExportDefaultDeclarationKind, Expression, Statement,
    VariableDeclaration,
};
use oxc_span::{GetSpan, SourceType};
use serde::{Deserialize, Serialize};
use std::io::Read;

mod rails;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Import,
    Function,
    Type,
    Class,
    NextRoute,
    NextPage,
    RailsRoute,
    RailsResource,
    ControllerMethod,
    Association,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub file: String,
    #[serde(deserialize_with = "crate::integer")]
    pub line: u64,
    pub kind: Kind,
    pub name: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::present"
    )]
    pub target: Option<String>,
}
impl Fact {
    pub(crate) fn valid_text(&self) -> bool {
        let valid = |s: &str| !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control);
        valid(&self.name) && self.target.as_deref().is_none_or(valid)
    }
}

struct File<'a> {
    path: &'a str,
    facts: &'a mut Vec<Fact>,
}

impl File<'_> {
    fn add(&mut self, line: u64, kind: Kind, name: &str, target: Option<&str>) {
        let mut fact = Fact {
            file: self.path.to_owned(),
            line,
            kind,
            name: name.to_owned(),
            target: target.map(str::to_owned),
        };
        if !fact.valid_text() {
            fact.kind = Kind::Unknown;
            fact.name = "Unsupported or oversized declaration".into();
            fact.target = None;
        }
        self.facts.push(fact);
    }
}

pub(crate) fn collect(
    root: &RepositoryRoot,
    resolver: &ImportResolver,
    index: &mut SourceIndex,
) -> Result<(), String> {
    let mut facts = Vec::new();
    for (path, source) in resolver.sources() {
        typescript(
            &mut File {
                path,
                facts: &mut facts,
            },
            source,
        );
    }
    let (paths, diagnostics) = discovery::discover_rails(root)?;
    // The TypeScript discovery pass reports ignored aliases on the same root.
    if diagnostics
        .iter()
        .any(|d| d.severity == crate::Severity::Error)
    {
        return Err("Rails discovery incomplete".into());
    }
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_ruby::LANGUAGE.into())
        .map_err(|_| "Cannot initialize Ruby grammar")?;
    for path in paths {
        let resolved = root.resolve(&path)?;
        if root.relative_path(&resolved)? != path || !resolved.is_file() {
            return Err("Rails input changed during analysis".into());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(resolved)
            .and_then(|f| f.take(4_194_305).read_to_end(&mut bytes))
            .map_err(|_| format!("Cannot read {path}"))?;
        if bytes.len() > 4_194_304 {
            return Err(format!("Rails file exceeds 4 MiB: {path}"));
        }
        index.files.push(FileDigest {
            file: path.clone(),
            sha256: digest(&bytes),
        });
        let mut file = File {
            path: &path,
            facts: &mut facts,
        };
        if let Ok(source) = std::str::from_utf8(&bytes) {
            rails::parse(&mut file, &mut parser, source)?;
        } else {
            file.add(1, Kind::Unknown, "Ruby source is not UTF-8", None);
        }
    }
    rails::verify_routes(&mut facts);
    index.files.sort_by(|a, b| a.file.cmp(&b.file));
    facts.sort();
    index.catalog = Some(facts);
    Ok(())
}

pub(crate) fn rails_facts(
    parser: &mut tree_sitter::Parser,
    path: &str,
    source: &str,
) -> Result<Vec<Fact>, String> {
    let mut facts = Vec::new();
    rails::parse(
        &mut File {
            path,
            facts: &mut facts,
        },
        parser,
        source,
    )?;
    Ok(facts)
}

fn functions<'a>(vars: &'a VariableDeclaration<'a>) -> impl Iterator<Item = (&'a str, u32)> {
    vars.declarations.iter().filter_map(|d| {
        if let BindingPattern::BindingIdentifier(id) = &d.id
            && matches!(
                d.init,
                Some(Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_))
            )
        {
            Some((id.name.as_str(), id.span.start))
        } else {
            None
        }
    })
}

fn typescript(file: &mut File<'_>, source: &str) {
    let allocator = oxc_allocator::Allocator::default();
    let ty = if file.path.ends_with(".tsx") {
        SourceType::tsx()
    } else {
        SourceType::ts()
    };
    let parsed = oxc_parser::Parser::new(&allocator, source, ty.with_module(true)).parse();
    let lines = LineIndex::new(source);
    if parsed.panicked || !parsed.diagnostics.is_empty() {
        let line = parsed
            .diagnostics
            .iter()
            .flat_map(|d| &d.labels)
            .map(|label| lines.at(label.offset()))
            .min()
            .unwrap_or(1);
        file.add(line, Kind::Unknown, "TypeScript parse error", None);
        return;
    }
    let mut exports = Vec::new();
    let mut default = None;
    for statement in &parsed.program.body {
        let line = lines.at(statement.span().start);
        if let Statement::ImportDeclaration(i) = statement {
            let spec = i.source.value.as_str();
            if spec
                .chars()
                .all(|c| c.is_alphanumeric() || "@./_-".contains(c))
            {
                file.add(line, Kind::Import, spec, None);
            } else {
                file.add(line, Kind::Unknown, "Unlisted import specifier", None);
            }
            continue;
        }
        if let Statement::ExportDefaultDeclaration(d) = statement {
            let name = match &d.declaration {
                ExportDefaultDeclarationKind::FunctionDeclaration(f) => {
                    f.id.as_ref().map(|id| id.name.as_str())
                }
                ExportDefaultDeclarationKind::ClassDeclaration(c) => {
                    c.id.as_ref().map(|id| id.name.as_str())
                }
                ExportDefaultDeclarationKind::Identifier(i) => Some(i.name.as_str()),
                ExportDefaultDeclarationKind::ArrowFunctionExpression(_) => None,
                _ => continue,
            }
            .unwrap_or("default");
            default = Some((name, line));
            file.add(
                line,
                match &d.declaration {
                    ExportDefaultDeclarationKind::ClassDeclaration(_) => Kind::Class,
                    ExportDefaultDeclarationKind::FunctionDeclaration(_)
                    | ExportDefaultDeclarationKind::ArrowFunctionExpression(_) => Kind::Function,
                    _ => continue,
                },
                name,
                None,
            );
            continue;
        }
        let exported = matches!(statement, Statement::ExportDeclaration(_));
        let decl = match statement {
            Statement::ExportDeclaration(e) => Some(&e.declaration),
            _ => statement.as_declaration(),
        };
        let mut function = |name, at| {
            file.add(at, Kind::Function, name, None);
            if exported {
                exports.push((name, at))
            }
        };
        match decl {
            Some(Declaration::FunctionDeclaration(f)) if f.body.is_some() => {
                if let Some(id) = &f.id {
                    function(id.name.as_str(), line)
                }
            }
            Some(Declaration::VariableDeclaration(vars)) => {
                for (name, start) in functions(vars) {
                    function(name, lines.at(start))
                }
            }
            Some(Declaration::ClassDeclaration(c)) => {
                if let Some(id) = &c.id {
                    file.add(line, Kind::Class, id.name.as_str(), None)
                }
            }
            Some(Declaration::TSInterfaceDeclaration(i)) => {
                file.add(line, Kind::Type, i.id.name.as_str(), None)
            }
            Some(Declaration::TSTypeAliasDeclaration(t)) => {
                file.add(line, Kind::Type, t.id.name.as_str(), None)
            }
            _ => {}
        }
    }
    let path = file.path.strip_prefix("src/").unwrap_or(file.path);
    let Some((path, _)) = path.rsplit_once('.') else {
        return;
    };
    if let Some(app) = path.strip_prefix("app/")
        && let Some(last @ ("route" | "page")) = app.rsplit('/').next()
    {
        let mut parts = Vec::new();
        for part in app.split('/').take(app.matches('/').count()) {
            if part.starts_with('(') && part.ends_with(')') {
                continue;
            }
            if part.starts_with(['@', '_', '(']) {
                file.add(1, Kind::Unknown, "Unsupported Next.js segment", None);
                return;
            }
            parts.push(part);
        }
        let route = format!("/{}", parts.join("/"));
        if last == "route" {
            let before = file.facts.len();
            for verb in ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"] {
                let mut matching = exports.iter().filter(|(name, _)| *name == verb);
                if let Some((_, line)) = matching.next()
                    && matching.next().is_none()
                {
                    file.add(
                        *line,
                        Kind::NextRoute,
                        &format!("{verb} {route}"),
                        Some(verb),
                    );
                } else if let Some(span) = parsed.module_record.exported_bindings.get(verb) {
                    file.add(
                        lines.at(span.start),
                        Kind::Unknown,
                        &format!("Indirect or unsupported {verb} export"),
                        None,
                    );
                }
            }
            for entry in &parsed.module_record.star_export_entries {
                if !entry.is_type {
                    file.add(
                        lines.at(entry.span.start),
                        Kind::Unknown,
                        "Unexpanded route exports",
                        None,
                    )
                }
            }
            if file.facts.len() == before {
                file.add(1, Kind::Unknown, "No direct HTTP function export", None)
            }
        } else {
            page(file, default, &route)
        }
    } else if let Some(pages) = path.strip_prefix("pages/") {
        if pages.starts_with('_') || pages.ends_with(".d") {
            return;
        }
        let route = if pages == "index" {
            "/".into()
        } else {
            format!("/{}", pages.strip_suffix("/index").unwrap_or(pages))
        };
        if pages.starts_with("api/") {
            if let Some((name, line)) = default {
                file.add(line, Kind::NextRoute, &route, Some(name))
            } else {
                file.add(1, Kind::Unknown, "No direct API default export", None)
            }
        } else {
            page(file, default, &route)
        }
    }
}

fn page(file: &mut File<'_>, default: Option<(&str, u64)>, route: &str) {
    if let Some((name, line)) = default {
        file.add(line, Kind::NextPage, route, Some(name))
    } else {
        file.add(1, Kind::Unknown, "No direct page default export", None)
    }
}
