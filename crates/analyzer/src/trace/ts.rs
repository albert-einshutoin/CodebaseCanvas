use super::{Kind, Trace, ident, sql};
use crate::{
    resolver::{ImportResolver, Resolution},
    typescript::LineIndex,
};
use oxc_ast::{AstKind, ast::*};
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::{Scoping, SemanticBuilder};
use oxc_span::{GetSpan, SourceType};
use oxc_syntax::scope::ScopeFlags;
use std::collections::BTreeMap;

pub(super) fn collect(out: &mut Trace, resolver: &ImportResolver, file: &str, src: &str) {
    let allocator = oxc_allocator::Allocator::default();
    let ty = if file.ends_with(".tsx") {
        SourceType::tsx()
    } else {
        SourceType::ts()
    };
    let parsed = oxc_parser::Parser::new(&allocator, src, ty.with_module(true)).parse();
    let lines = LineIndex::new(src);
    if parsed.panicked || !parsed.diagnostics.is_empty() {
        let line = parsed
            .diagnostics
            .iter()
            .flat_map(|d| &d.labels)
            .map(|l| lines.at(l.offset()))
            .min()
            .unwrap_or(1);
        out.unknown(file, line, file, "TypeScript parse error");
        return;
    }
    let semantic = SemanticBuilder::new()
        .with_check_syntax_error(true)
        .with_build_nodes(true)
        .build(&parsed.program);
    if !semantic.diagnostics.is_empty() {
        out.unknown(file, 1, file, "ambiguous TypeScript scope");
        return;
    }
    let mut visitor = Collector {
        file,
        lines,
        scopes: semantic.semantic.scoping(),
        nodes: semantic.semantic.nodes(),
        resolver,
        out,
        owner: String::new(),
        bindings: BTreeMap::new(),
        nested: 0,
        returning: false,
        instance: false,
        params: BTreeMap::new(),
    };
    for statement in &parsed.program.body {
        let exported = matches!(statement, Statement::ExportDeclaration(_));
        let decl = match statement {
            Statement::ExportDeclaration(e) => Some(&e.declaration),
            Statement::ExportDefaultDeclaration(e) => {
                match &e.declaration {
                    ExportDefaultDeclarationKind::ClassDeclaration(c) => visitor.class(c),
                    ExportDefaultDeclarationKind::FunctionDeclaration(f) => {
                        visitor.function(f, false)
                    }
                    _ => visitor.unknown(e.span.start, "unsupported default export"),
                }
                continue;
            }
            _ => statement.as_declaration(),
        };
        match decl {
            Some(Declaration::ClassDeclaration(c)) => {
                if exported && let Some(id) = &c.id {
                    visitor
                        .out
                        .exported_classes
                        .insert(format!("{file}::{}", id.name));
                }
                visitor.class(c)
            }
            Some(Declaration::FunctionDeclaration(f)) => visitor.function(f, exported),
            Some(Declaration::VariableDeclaration(v)) => {
                for item in &v.declarations {
                    let BindingPattern::BindingIdentifier(id) = &item.id else {
                        continue;
                    };
                    match &item.init {
                        Some(Expression::ArrowFunctionExpression(a)) => {
                            visitor.start(id.name.as_str(), id.span.start, &a.params, exported);
                            visitor.returning = a
                                .get_expression()
                                .is_some_and(|arg| visitor.return_value(arg));
                            visitor.visit_arrow_function_body(&a.body);
                            visitor.returning = false;
                            visitor.owner.clear();
                        }
                        Some(Expression::FunctionExpression(f)) => {
                            if let Some(b) = &f.body {
                                visitor.body(
                                    id.name.as_str(),
                                    id.span.start,
                                    &f.params,
                                    b,
                                    exported,
                                )
                            }
                        }
                        _ => (),
                    }
                }
            }
            Some(Declaration::TSInterfaceDeclaration(i)) => {
                for member in &i.body.body {
                    if let TSSignature::TSPropertySignature(p) = member
                        && !p.computed
                        && let Some(name) = key(&p.key)
                    {
                        let field = format!("{file}::{}.{name}", i.id.name);
                        visitor.add(
                            p.key.span().start,
                            Kind::Declare,
                            &field,
                            &field,
                            "interface field",
                        );
                    }
                }
            }
            _ => (),
        }
    }
}

struct Binding {
    ty: String,
    parameter: String,
    target: Option<String>,
    reason: String,
    written_type: Option<String>,
    entity: Option<String>,
    written_repo: bool,
    client: bool,
    written_client: bool,
    sql: bool,
    line: u64,
}
struct Collector<'s> {
    file: &'s str,
    lines: LineIndex,
    scopes: &'s Scoping,
    nodes: &'s oxc_semantic::AstNodes<'s>,
    resolver: &'s ImportResolver,
    out: &'s mut Trace,
    owner: String,
    bindings: BTreeMap<String, Binding>,
    nested: u32,
    returning: bool,
    instance: bool,
    params: BTreeMap<u32, usize>,
}

fn key<'a>(p: &'a PropertyKey<'_>) -> Option<&'a str> {
    match p {
        PropertyKey::StaticIdentifier(id) => Some(id.name.as_str()),
        PropertyKey::StringLiteral(s) if ident(s.value.as_str()) => Some(s.value.as_str()),
        _ => None,
    }
}
fn prop<'a>(p: &'a ObjectPropertyKind<'a>) -> Option<(&'a str, &'a ObjectProperty<'a>)> {
    let ObjectPropertyKind::ObjectProperty(p) = p else {
        return None;
    };
    if p.computed || p.method || p.kind != PropertyKind::Init {
        return None;
    }
    Some((key(&p.key)?, p))
}
fn string<'a>(e: &'a Expression<'_>) -> Option<&'a str> {
    if let Expression::StringLiteral(s) = e
        && ident(s.value.as_str())
    {
        Some(s.value.as_str())
    } else {
        None
    }
}
fn type_ref<'a>(ty: &'a TSType<'a>) -> Option<&'a IdentifierReference<'a>> {
    if let TSType::TSTypeReference(r) = ty
        && let TSTypeName::IdentifierReference(id) = &r.type_name
    {
        Some(id)
    } else {
        None
    }
}
fn access(e: &Expression<'_>) -> Option<String> {
    match e {
        Expression::Identifier(id) => Some(id.name.to_string()),
        Expression::ThisExpression(_) => Some("this".into()),
        Expression::StaticMemberExpression(m) if !m.optional => {
            Some(format!("{}.{}", access(&m.object)?, m.property.name))
        }
        _ => None,
    }
}
impl Collector<'_> {
    fn unknown(&mut self, at: u32, msg: &str) {
        let scope = if self.owner.is_empty() {
            self.file
        } else {
            &self.owner
        };
        self.out.unknown(self.file, self.lines.at(at), scope, msg)
    }
    fn add(&mut self, at: u32, kind: Kind, from: &str, to: &str, note: &str) {
        self.out
            .add(self.file, self.lines.at(at), kind, from, to, note)
    }
    fn unresolved(&self, id: &IdentifierReference<'_>) -> String {
        let Some(reference) = self.resolver.at_reference(self.file, id.span.start) else {
            return "no stable top-level binding".into();
        };
        let import = self.resolver.import_for(reference);
        if import.type_only {
            return "type-only import".into();
        }
        match &import.resolution {
            Resolution::Unresolved { reason } => format!("{reason:?}"),
            Resolution::ExternalSymbol { .. } => "external symbol".into(),
            Resolution::LocalSymbol { .. } => "unverified value export".into(),
        }
    }
    // A lexical match requires an actual import binding. For named free functions
    // compare the explicit relative specifier and direct export in this snapshot.
    fn refer(&self, id: &IdentifierReference<'_>) -> Option<(String, bool)> {
        let sym = self
            .scopes
            .get_reference(id.reference_id.get()?)
            .symbol_id()?;
        if self.scopes.symbol_scope_id(sym) != self.scopes.root_scope_id() {
            return None;
        }
        if !self.scopes.symbol_flags(sym).is_import() {
            if self
                .scopes
                .get_resolved_references(sym)
                .any(|r| r.is_write())
            {
                return None;
            }
            return Some((format!("{}::{}", self.file, id.name), false));
        }
        let binding = self
            .resolver
            .at_reference(self.file, id.span.start)
            .map(|r| self.resolver.import_for(r))?;
        if binding.type_only {
            return None;
        }
        if let Resolution::LocalSymbol {
            file,
            export_type_only: false,
            ..
        } = &binding.resolution
        {
            return Some((format!("{file}::{}", binding.exported_name), true));
        }
        let target = self
            .resolver
            .at_reference(self.file, id.span.start)?
            .value_module
            .as_ref()?;
        Some((format!("{target}::{}", binding.exported_name), true))
    }
    // An import's spelling and line are observable independently of
    // package resolution. Never turn this evidence into a binding.
    fn import_site(&self, id: &IdentifierReference<'_>) -> String {
        let Some(r) = self.resolver.at_reference(self.file, id.span.start) else {
            return String::new();
        };
        let imp = self.resolver.import_for(r);
        if imp.type_only || matches!(imp.exported_name.as_str(), "default" | "*") {
            return String::new();
        }
        let path = if crate::resolver::is_relative(&imp.specifier) {
            "relative"
        } else {
            "bare"
        };
        format!(" {path} named import L{}", imp.site.line)
    }
    fn written_export(&self, id: &IdentifierReference<'_>) -> Option<String> {
        let r = self.resolver.at_reference(self.file, id.span.start)?;
        Some(format!(
            "{}::{}",
            r.written_module.as_ref()?,
            self.resolver.import_for(r).exported_name
        ))
    }
    fn written_import(&self, id: &IdentifierReference<'_>, module: &str, name: &str) -> bool {
        self.resolver
            .at_reference(self.file, id.span.start)
            .is_some_and(|r| {
                let imp = self.resolver.import_for(r);
                r.inherited_syntax && imp.specifier == module && imp.exported_name == name
            })
    }
    fn origin(&self, id: &IdentifierReference<'_>, module: &str, name: &str) -> bool {
        self.resolver
            .at_reference(self.file, id.span.start)
            .is_some_and(|r| {
                let imp = self.resolver.import_for(r);
                imp.specifier == module
                    && imp.exported_name == name
                    && !imp.type_only
                    && matches!(imp.resolution, Resolution::ExternalSymbol { .. })
            })
    }
    fn decorator<'a>(
        &self,
        decorators: &'a [Decorator<'a>],
        name: &str,
    ) -> Option<&'a CallExpression<'a>> {
        decorators.iter().find_map(|d| {
            let Expression::CallExpression(c) = &d.expression else {
                return None;
            };
            let Expression::Identifier(id) = &c.callee else {
                return None;
            };
            (self.origin(id, "typeorm", name) && !c.optional).then_some(c.as_ref())
        })
    }
    fn orm_name(&self, c: &CallExpression<'_>, table: bool) -> Option<String> {
        for arg in &c.arguments {
            match arg.as_expression()? {
                Expression::StringLiteral(s) if table && ident(s.value.as_str()) => {
                    return Some(s.value.to_string());
                }
                Expression::ObjectExpression(o) => {
                    if o.properties.iter().any(|p| prop(p).is_none()) {
                        return None;
                    }
                    let names: Vec<_> = o
                        .properties
                        .iter()
                        .filter_map(prop)
                        .filter(|(k, _)| *k == "name")
                        .collect();
                    if let [(_, p)] = names.as_slice() {
                        return string(&p.value).map(str::to_owned);
                    }
                }
                _ => (),
            }
        }
        None
    }
    fn class(&mut self, c: &Class<'_>) {
        self.owner.clear();
        let Some(id) = &c.id else {
            self.unknown(c.span.start, "anonymous class");
            return;
        };
        let class = id.name.as_str();
        let full = format!("{}::{class}", self.file);
        self.add(id.span.start, Kind::Declare, &full, &full, "class");
        if let Some(Expression::Identifier(base)) = c.heritage.as_ref().map(|h| &h.expression) {
            if self.origin(base, "@prisma/client", "PrismaClient") {
                self.out.clients.insert(full.clone());
            } else if self.written_import(base, "@prisma/client", "PrismaClient") {
                self.out.written_clients.insert(full.clone());
            }
        }
        self.bindings.clear();
        let constructors = crate::nestjs_di::constructors(c);
        if let [ctor] = constructors.as_slice() {
            for p in &ctor.value.params.items {
                if !p.readonly && p.accessibility.is_none() {
                    continue;
                }
                let BindingPattern::BindingIdentifier(name) = &p.pattern else {
                    continue;
                };
                let Some(ty) = p.type_annotation.as_ref().map(|t| &t.type_annotation) else {
                    continue;
                };
                let Some(t) = type_ref(ty) else { continue };
                let mut entity = None;
                let mut written_repo = self.written_import(t, "typeorm", "Repository");
                if (written_repo || self.origin(t, "typeorm", "Repository"))
                    && let TSType::TSTypeReference(r) = ty
                    && let Some(params) = &r.type_arguments
                    && let [first] = params.params.as_slice()
                    && let Some(model) = type_ref(first)
                {
                    entity = self.refer(model).map(|p| p.0).or_else(|| {
                        let candidate = self.written_export(model);
                        written_repo |= candidate.is_some();
                        candidate
                    });
                }
                for d in &p.decorators {
                    if let Expression::CallExpression(call) = &d.expression
                        && let Expression::Identifier(inject) = &call.callee
                        && (self.origin(inject, "@nestjs/typeorm", "InjectRepository")
                            || self.written_import(inject, "@nestjs/typeorm", "InjectRepository"))
                        && let [arg] = call.arguments.as_slice()
                        && let Some(Expression::Identifier(e)) = arg.as_expression()
                    {
                        written_repo |=
                            self.written_import(inject, "@nestjs/typeorm", "InjectRepository");
                        let token = self.refer(e).map(|p| p.0).or_else(|| {
                            let candidate = self.written_export(e);
                            written_repo |= candidate.is_some();
                            candidate
                        });
                        if entity.is_some() && entity != token {
                            entity = None;
                            self.out.unknown(
                                self.file,
                                self.lines.at(name.span.start),
                                &full,
                                "conflicting repository token and type",
                            );
                        } else {
                            entity = token
                        }
                    }
                }
                self.bindings.insert(
                    name.name.to_string(),
                    Binding {
                        ty: t.name.to_string(),
                        parameter: format!(
                            "{} parameter{} field {} L{}",
                            if p.decorators.is_empty() {
                                "undecorated"
                            } else {
                                "decorated"
                            },
                            self.import_site(t),
                            name.name,
                            self.lines.at(name.span.start)
                        ),
                        target: self.refer(t).map(|p| p.0),
                        reason: self.unresolved(t),
                        client: self.origin(t, "@prisma/client", "PrismaClient"),
                        written_client: self.written_import(t, "@prisma/client", "PrismaClient"),
                        written_type: self.written_export(t),
                        written_repo,
                        sql: (entity.is_some() && !written_repo)
                            || self.origin(t, "typeorm", "DataSource")
                            || self.origin(t, "typeorm", "EntityManager"),
                        entity,
                        line: self.lines.at(t.span.start),
                    },
                );
            }
        }
        let table = self.decorator(&c.decorators, "Entity");
        let physical = table.and_then(|d| self.orm_name(d, true));
        for item in &c.body.body {
            match item {
                ClassElement::MethodDefinition(m)
                    if m.kind == MethodDefinitionKind::Method && m.value.body.is_some() =>
                {
                    if m.computed || key(&m.key).is_none() {
                        self.out.unknown(
                            self.file,
                            self.lines.at(m.span.start),
                            &full,
                            "computed or private method",
                        );
                        continue;
                    }
                    let name = format!("{class}.{}", key(&m.key).unwrap());
                    self.instance = !m.r#static;
                    if self.instance {
                        self.out
                            .instance_methods
                            .insert(format!("{}::{name}", self.file));
                    }
                    self.body(
                        &name,
                        m.key.span().start,
                        &m.value.params,
                        m.value.body.as_ref().unwrap(),
                        false,
                    );
                    self.instance = false;
                }
                ClassElement::PropertyDefinition(p) if !p.computed => {
                    let Some(name) = key(&p.key) else { continue };
                    let field = format!("{full}.{name}");
                    let at = p.key.span().start;
                    const COLUMN_DECORATORS: &[&str] = &[
                        "Column",
                        "PrimaryColumn",
                        "PrimaryGeneratedColumn",
                        "UpdateDateColumn",
                        "CreateDateColumn",
                        "DeleteDateColumn",
                        "VersionColumn",
                    ];
                    let col = COLUMN_DECORATORS
                        .iter()
                        .find_map(|kind| self.decorator(&p.decorators, kind).map(|d| (*kind, d)));
                    if let Some((kind, call)) = col {
                        let column = self.orm_name(call, false);
                        let mapping = match (&physical, &column) {
                            (Some(t), Some(k)) => format!("{t}.{k}"),
                            _ => field.clone(),
                        };
                        self.add(
                            at,
                            Kind::Column,
                            &field,
                            &mapping,
                            &format!("TypeORM {kind}"),
                        );
                        if physical.is_none() || column.is_none() {
                            self.out.unknown(
                                self.file,
                                self.lines.at(at),
                                &field,
                                "physical name depends on TypeORM naming strategy",
                            );
                        }
                    } else if let Some(kind) = p.decorators.iter().find_map(|d| {
                        let Expression::CallExpression(c) = &d.expression else {
                            return None;
                        };
                        let Expression::Identifier(id) = &c.callee else {
                            return None;
                        };
                        let r = self.resolver.at_reference(self.file, id.span.start)?;
                        let name = self.resolver.import_for(r).exported_name.as_str();
                        (!c.optional
                            && COLUMN_DECORATORS.contains(&name)
                            && self.written_import(id, "typeorm", name))
                        .then(|| name.to_owned())
                    }) {
                        self.add(
                            at,
                            Kind::Declare,
                            &field,
                            &field,
                            &format!("property with {kind} syntax"),
                        );
                        self.out.unknown(
                            self.file,
                            self.lines.at(at),
                            &field,
                            "UnsupportedConfig TypeORM decorator origin and mapping unknown",
                        );
                    } else if let Some(rel) = ["OneToOne", "OneToMany", "ManyToOne", "ManyToMany"]
                        .into_iter()
                        .find(|k| self.decorator(&p.decorators, k).is_some())
                    {
                        self.add(at, Kind::Relation, &field, &field, rel);
                        self.out.unknown(
                            self.file,
                            self.lines.at(at),
                            &field,
                            "relation target and join columns unresolved",
                        );
                    } else {
                        let dto = field;
                        self.add(at, Kind::Declare, &dto, &dto, "property");
                    }
                }
                _ => (),
            }
        }
        self.bindings.clear();
        self.owner.clear();
    }
    fn function(&mut self, f: &Function<'_>, exported: bool) {
        if let (Some(id), Some(body)) = (&f.id, &f.body) {
            self.body(id.name.as_str(), id.span.start, &f.params, body, exported);
        }
    }
    fn body(
        &mut self,
        name: &str,
        at: u32,
        p: &FormalParameters<'_>,
        body: &FunctionBody<'_>,
        exported: bool,
    ) {
        self.start(name, at, p, exported);
        self.returning = false;
        self.visit_function_body(body);
        self.returning = false;
        self.owner.clear();
    }
    fn start(&mut self, name: &str, at: u32, p: &FormalParameters<'_>, exported: bool) {
        self.owner = format!("{}::{name}", self.file);
        self.params.clear();
        if exported {
            self.out.exports.insert(self.owner.clone());
        }
        self.out.add(
            self.file,
            self.lines.at(at),
            Kind::Declare,
            &self.owner,
            &self.owner,
            "function",
        );
        for (i, param) in p.items.iter().enumerate() {
            if let BindingPattern::BindingIdentifier(id) = &param.pattern {
                if id.symbol_id.get().is_some_and(|sym| self.direct_use(sym)) {
                    self.params.insert(id.span.start, i + 1);
                }
                let ty = param
                    .type_annotation
                    .as_ref()
                    .and_then(|t| type_ref(&t.type_annotation))
                    .map(|id| id.name.as_str())
                    .unwrap_or("?");
                self.out.add(
                    self.file,
                    self.lines.at(id.span.start),
                    Kind::Argument,
                    &self.owner,
                    &format!("{}#{}", self.owner, i + 1),
                    &format!("parameter {} {ty}", id.name),
                );
            } else {
                self.unknown(param.span.start, "destructured parameter")
            }
        }
    }
}

struct Query<'s> {
    receiver: &'s str,
    model: &'s str,
    op: &'s str,
    line: u64,
    prisma: bool,
}
impl Collector<'_> {
    // Only a single direct call or return can consume the parameter. Multiple
    // field reads for one object literal are fine. Do not reason about execution
    // order, aliases or mutations across statements, loops or closures.
    fn direct_use(&self, sym: oxc_semantic::SymbolId) -> bool {
        let mut site = None;
        for reference in self.scopes.get_resolved_references(sym) {
            if reference.is_write() {
                return false;
            }
            let id = reference.node_id();
            let at = self.nodes.get_node(id).span().start;
            let mut use_site = None;
            for parent in self.nodes.ancestors(id) {
                match parent.kind() {
                    AstKind::Function(_) | AstKind::ArrowFunctionExpression(_) => {
                        use_site.get_or_insert(parent.span());
                        break;
                    }
                    AstKind::ForStatement(_)
                    | AstKind::ForInStatement(_)
                    | AstKind::ForOfStatement(_)
                    | AstKind::WhileStatement(_)
                    | AstKind::DoWhileStatement(_) => return false,
                    _ if use_site.is_some() => continue,
                    AstKind::StaticMemberExpression(_)
                    | AstKind::ObjectProperty(_)
                    | AstKind::ObjectExpression(_)
                    | AstKind::ArrayExpression(_) => continue,
                    AstKind::CallExpression(call) if at >= call.callee.span().end => (),
                    AstKind::ReturnStatement(_) => (),
                    _ => return false,
                }
                use_site = Some(parent.span());
            }
            if use_site.is_none() || (site.is_some() && site != use_site) {
                return false;
            }
            site = use_site;
        }
        site.is_some()
    }
    fn flow_source(&mut self, value: &Expression<'_>) -> Option<String> {
        let mut base = value;
        while let Expression::StaticMemberExpression(m) = base {
            base = &m.object;
        }
        let Expression::Identifier(id) = base else {
            return None;
        };
        let sym = self
            .scopes
            .get_reference(id.reference_id.get()?)
            .symbol_id()?;
        let i = self.params.get(&self.scopes.symbol_span(sym).start)?;
        let written = access(value)?;
        let base = format!("{}#{i}", self.owner);
        let field = format!("{base}{}", written.strip_prefix(id.name.as_str())?);
        if field != base {
            self.out.add(
                self.file,
                self.lines.at(value.span().start),
                Kind::Argument,
                &base,
                &field,
                "parameter property access",
            );
        }
        Some(field)
    }
    // A concise arrow body and a return statement have the same flow rules.
    // Only propagate a direct call result, never a nested call in a transform.
    fn return_value(&mut self, value: &Expression<'_>) -> bool {
        let arg = match value {
            Expression::AwaitExpression(a) => &a.argument,
            _ => value,
        };
        if matches!(arg, Expression::CallExpression(_)) {
            return true;
        }
        if let Some(v) = access(arg) {
            if let Some(param) = self.flow_source(arg) {
                self.out.add(
                    self.file,
                    self.lines.at(arg.span().start),
                    Kind::Return,
                    &param,
                    &format!("{}#result", self.owner),
                    &format!("returns {v}"),
                );
            } else {
                self.unknown(
                    arg.span().start,
                    "returned local, mutated or possibly aliased binding",
                );
            }
        } else if !arg.is_literal() {
            self.unknown(arg.span().start, "derived return value");
        }
        false
    }

    fn database(
        &mut self,
        call: &CallExpression<'_>,
        m: &StaticMemberExpression<'_>,
        receiver: &str,
    ) -> bool {
        let op = m.property.name.as_str();
        let at = m.property.span.start;
        let line = self.lines.at(at);
        let Some(rest) = receiver.strip_prefix("this.").filter(|_| self.instance) else {
            return false;
        };
        let (param, delegate) = rest
            .split_once('.')
            .map_or((rest, None), |(a, b)| (a, Some(b)));
        let Some(binding) = self.bindings.get(param) else {
            return false;
        };
        if matches!(op, "query" | "$queryRawUnsafe" | "$executeRawUnsafe")
            && (binding.sql || binding.client)
        {
            if !(delegate.is_none()
                && ((op == "query" && binding.sql)
                    || (binding.client && matches!(op, "$executeRawUnsafe" | "$queryRawUnsafe"))))
            {
                self.unknown(at, "unverified SQL receiver");
                return true;
            }
            if let Some(Expression::StringLiteral(s)) =
                call.arguments.first().and_then(Argument::as_expression)
                && s.span.end - s.span.start == s.value.len() as u32 + 2
            {
                sql::collect(
                    self.out,
                    self.file,
                    self.lines.at(s.span.start),
                    &self.owner,
                    s.value.as_str(),
                );
            } else {
                self.unknown(at, "dynamic SQL text or escaping")
            }
            return true;
        }
        let prisma = delegate.is_some()
            && (binding.client
                || binding.written_client
                || binding.target.is_some()
                || binding.written_type.is_some());
        let start = self.out.facts.len();
        let requires_client = prisma && !binding.client && !binding.written_client;
        let direct_unverified = prisma && binding.written_client;
        let client = binding
            .target
            .clone()
            .or_else(|| binding.written_type.clone());
        let written_repo = binding.written_repo;
        let unresolved_import = binding.written_type.is_some();
        let model = if prisma {
            let name = delegate.unwrap();
            let mut matched = self.out.models.iter().filter(|model| {
                let mut d = (*model).clone();
                d[..1].make_ascii_lowercase();
                d == name
            });
            let Some(model) = matched.next() else {
                self.unknown(at, "Prisma delegate has no unique schema model");
                return true;
            };
            if matched.next().is_some() {
                self.unknown(at, "ambiguous Prisma delegate");
                return true;
            }
            let Some(schema) = &self.out.schema else {
                self.unknown(at, "ambiguous Prisma schema");
                return true;
            };
            format!("{schema}::{model}")
        } else if let Some(entity) = &binding.entity
            && delegate.is_none()
        {
            entity.clone()
        } else {
            return false;
        };
        self.out.add(
            self.file,
            binding.line,
            Kind::Inject,
            &self.owner,
            &model,
            &format!("this.{param} {} repository type", binding.ty),
        );
        let q = Query {
            receiver,
            model: &model,
            op,
            line,
            prisma,
        };
        let mut handled = false;
        for (i, arg) in call.arguments.iter().enumerate() {
            let Some(expr) = arg.as_expression() else {
                self.unknown(at, "spread query arguments");
                continue;
            };
            let direct = if prisma {
                None
            } else {
                match (op, i) {
                    (
                        "findOneBy" | "findOneByOrFail" | "findBy" | "countBy" | "existsBy"
                        | "delete" | "softDelete" | "update" | "restore",
                        0,
                    ) => Some(("where", Kind::Filter)),
                    ("update", 1) => Some(("data", Kind::Update)),
                    ("insert", 0) => Some(("data", Kind::Insert)),
                    ("save" | "upsert" | "create", 0) => Some(("data", Kind::Write)),
                    _ => None,
                }
            };
            if let Some((role, kind)) = direct {
                handled = true;
                if op == "create" && !prisma {
                    self.unknown(
                        at,
                        "TypeORM create constructs an object; persistence unknown",
                    );
                    continue;
                }
                self.fields(&q, expr, role, kind, 0);
                continue;
            }
            if i != 0
                || !(matches!(
                    op,
                    "find"
                        | "findAndCount"
                        | "findOne"
                        | "findOneOrFail"
                        | "findFirst"
                        | "findFirstOrThrow"
                        | "findUnique"
                        | "findUniqueOrThrow"
                        | "findMany"
                        | "count"
                        | "exists"
                        | "aggregate"
                        | "groupBy"
                ) || prisma
                    && matches!(
                        op,
                        "update"
                            | "create"
                            | "createMany"
                            | "createManyAndReturn"
                            | "updateMany"
                            | "delete"
                            | "deleteMany"
                            | "upsert"
                    ))
            {
                continue;
            }
            let Expression::ObjectExpression(obj) = expr else {
                self.unknown(at, "query options are not literal");
                continue;
            };
            for pair in &obj.properties {
                let Some((role, option)) = prop(pair) else {
                    self.unknown(pair.span().start, "spread or dynamic query option");
                    continue;
                };
                let kind = match role {
                    "where" => Kind::Filter,
                    "select" => Kind::Select,
                    "order" | "orderBy" => Kind::Order,
                    "create" | "data" if op.starts_with("create") || role == "create" => {
                        Kind::Insert
                    }
                    "data" | "update" => Kind::Update,
                    "include" | "relations" | "omit" | "distinct" | "by" | "having" => {
                        self.unknown(
                            pair.span().start,
                            "relation, projection or grouping options unresolved",
                        );
                        continue;
                    }
                    _ => continue,
                };
                handled = true;
                self.fields(&q, &option.value, role, kind, 0);
            }
        }
        if !handled {
            self.unknown(
                at,
                &format!("{model}.{op} implicit columns or unsupported query shape"),
            );
        }
        if matches!(op, "delete" | "deleteMany" | "softDelete") {
            self.out
                .add(self.file, line, Kind::Delete, &self.owner, &model, op);
        }
        let range = start..self.out.facts.len();
        if requires_client {
            self.out.client_queries.push(super::ClientQuery {
                range,
                client,
                unresolved_import,
            });
        } else if direct_unverified || (!prisma && written_repo) {
            super::unverified_query(&mut self.out.facts[range], true);
        }
        true
    }

    fn fields(&mut self, q: &Query<'_>, value: &Expression<'_>, role: &str, kind: Kind, depth: u8) {
        let at = value.span().start;
        if depth > 6 {
            self.unknown(at, "nested query depth limit");
            return;
        }
        match value {
            Expression::ObjectExpression(obj) => {
                for pair in &obj.properties {
                    let pos = pair.span().start;
                    let Some((name, p)) = prop(pair) else {
                        self.unknown(pos, &format!("{} {role} spread or computed column", q.op));
                        continue;
                    };
                    if q.prisma && kind == Kind::Filter && matches!(name, "AND" | "OR" | "NOT") {
                        self.fields(q, &p.value, role, kind, depth + 1);
                        continue;
                    }
                    if kind == Kind::Select {
                        match &p.value {
                            Expression::BooleanLiteral(v) if !v.value => continue,
                            Expression::BooleanLiteral(_) => (),
                            _ => {
                                self.unknown(pos, "conditional or nested selection");
                                continue;
                            }
                        }
                    }
                    if depth == 0 {
                        self.column(q, role, kind, name, pos);
                    } else {
                        self.column(
                            q,
                            &format!("{role} in array or condition group"),
                            kind,
                            name,
                            pos,
                        );
                    }
                    if matches!(
                        kind,
                        Kind::Insert | Kind::Update | Kind::Write | Kind::Filter
                    ) && let Some(input) = access(&p.value)
                    {
                        if let Some(param) = self.flow_source(&p.value) {
                            self.out.add(
                                self.file,
                                self.lines.at(pos),
                                Kind::Argument,
                                &param,
                                &format!("{}.{name}", q.model),
                                &format!("{role} from {input}"),
                            );
                        } else {
                            self.unknown(
                                p.value.span().start,
                                "field source may be local, mutated or aliased; local flow unresolved",
                            );
                        }
                    } else if matches!(
                        kind,
                        Kind::Insert | Kind::Update | Kind::Write | Kind::Filter
                    ) && !matches!(
                        &p.value,
                        Expression::BooleanLiteral(_)
                            | Expression::NumericLiteral(_)
                            | Expression::StringLiteral(_)
                            | Expression::NullLiteral(_)
                    ) {
                        self.unknown(pos, "derived field value unresolved");
                    }
                    if matches!(p.value, Expression::ObjectExpression(_)) {
                        self.unknown(pos, "nested field operator or relation data");
                    }
                }
            }
            Expression::ArrayExpression(list) => {
                for elem in &list.elements {
                    if let Some(expr) = elem.as_expression() {
                        self.fields(q, expr, role, kind, depth + 1)
                    } else {
                        self.unknown(elem.span().start, "spread or array hole")
                    }
                }
            }
            Expression::StringLiteral(s) if !q.prisma && kind == Kind::Select => {
                if depth == 1 && ident(s.value.as_str()) {
                    self.column(q, "select string projection", kind, s.value.as_str(), at)
                } else {
                    self.unknown(at, "unsupported TypeORM string projection shape or name");
                }
            }
            _ => self.unknown(at, &format!("{} {role} nonliteral columns", q.op)),
        }
    }
    fn column(&mut self, q: &Query<'_>, role: &str, kind: Kind, name: &str, pos: u32) {
        let to = format!("{}.{name}", q.model);
        let operation = format!("{} L{} {role}", q.op, q.line);
        let mut note = format!("{}.{operation}", q.receiver);
        if note.len()
            + "written item  UnsupportedConfig nested arrow callback execution unknown".len()
            > 1024
        {
            note = format!("{operation} - receiver omitted at display limit");
        }
        self.out
            .add(self.file, self.lines.at(pos), kind, &self.owner, &to, &note);
    }

    fn direct(&mut self, c: &CallExpression<'_>) {
        let at = c.span.start;
        // Only an arrow preserves the surrounding instance. Keep raw
        // SQL, dynamic receivers and nested functions outside this scope.
        let nested_receiver = self.nested > 0
            && self.instance
            && matches!(&c.callee,Expression::StaticMemberExpression(m)
            if !m.optional && !matches!(m.property.name.as_str(),"query" | "$queryRawUnsafe" | "$executeRawUnsafe")
            && access(&m.object).is_some_and(|s|s.starts_with("this.")));
        if (self.nested > 0 && !nested_receiver) || c.optional {
            self.unknown(
                at,
                if self.nested > 0 {
                    "nested callback or closure"
                } else {
                    "optional call"
                },
            );
            return;
        }
        let arguments = {
            let count = c.arguments.len();
            let spread = if c.arguments.iter().any(|a| a.as_expression().is_none()) {
                " including spread - arity unknown"
            } else {
                ""
            };
            let method = match &c.callee {
                Expression::StaticMemberExpression(m)
                    if self.lines.at(at) != self.lines.at(m.property.span.start) =>
                {
                    format!(" callee L{}", self.lines.at(m.property.span.start))
                }
                _ => String::new(),
            };
            format!("written argument count {count}{spread}{method}")
        };
        let (target, description) = match &c.callee {
            Expression::Identifier(id) => {
                let Some((target, imported)) = self.refer(id) else {
                    if let Some(target) = self.written_export(id) {
                        let note = format!(
                            "written call import {}{} {} UnsupportedConfig",
                            id.name,
                            self.import_site(id),
                            arguments
                        );
                        self.out.add(
                            self.file,
                            self.lines.at(at),
                            Kind::Unknown,
                            &self.owner,
                            &target,
                            if note.len() > 1024 {
                                "written call import with oversized alias UnsupportedConfig"
                            } else {
                                &note
                            },
                        );
                        return;
                    }
                    self.unknown(
                        at,
                        &format!(
                            "unresolved function binding {} ({})",
                            id.name,
                            self.unresolved(id)
                        ),
                    );
                    return;
                };
                (
                    target,
                    if imported {
                        format!("import {}{}", id.name, self.import_site(id))
                    } else {
                        format!("local {}", id.name)
                    },
                )
            }
            Expression::StaticMemberExpression(m) if !m.optional => {
                let Some(receiver) = access(&m.object) else {
                    self.unknown(at, "computed or chained receiver");
                    return;
                };
                if receiver == "this" {
                    let Some((class, _)) = self.owner.rsplit_once('.') else {
                        self.unknown(at, "this binding outside a class method");
                        return;
                    };
                    match self
                        .out
                        .same_owner
                        .get(self.file)
                        .and_then(|sites| sites.get(&at))
                    {
                        Some(Ok(())) => (format!("{class}.{}", m.property.name), "this".to_owned()),
                        Some(Err(reason)) => {
                            self.unknown(at, &reason.clone());
                            return;
                        }
                        None => {
                            self.unknown(at, "no supported same-class binding at call site");
                            return;
                        }
                    }
                } else {
                    if self.database(c, m, &receiver) {
                        if self.returning {
                            self.unknown(at, "query result shape and returned values unresolved");
                        }
                        return;
                    }
                    let Some(name) = receiver.strip_prefix("this.").filter(|_| self.instance)
                    else {
                        self.unknown(at, "unresolved external or dynamic receiver");
                        return;
                    };
                    let Some(b) = self.bindings.get(name) else {
                        if let Some((param, _)) = name.split_once('.')
                            && let Some(base) = self.bindings.get(param)
                        {
                            let detail = if base.target.is_none() && !base.client {
                                format!(" import unresolved {}", base.reason)
                            } else {
                                String::new()
                            };
                            self.unknown(at,&format!("{receiver}.{} nested receiver through {} L{}{} cannot establish delegate",m.property.name,base.ty,base.line,detail));
                        } else {
                            self.unknown(at, "receiver has no constructor property");
                        }
                        return;
                    };
                    self.out.add(
                        self.file,
                        b.line,
                        Kind::Inject,
                        &self.owner,
                        b.target.as_deref().unwrap_or("?"),
                        &format!("receiver {name} type {} runtime binding unknown", b.ty),
                    );
                    let mut citation = format!(
                        "{receiver}.{} constructor type {} L{} {}",
                        m.property.name, b.ty, b.line, b.parameter
                    );
                    // Leave room for either the binding diagnostic or the
                    // runtime qualification. Display detail must not erase a site.
                    if citation.len()
                        + arguments.len()
                        + "written call   UnsupportedConfig nested arrow callback execution unknown"
                            .len()
                        > 1024
                    {
                        citation = format!(
                            "constructor type L{} - receiver omitted at display limit",
                            b.line
                        );
                    }
                    let Some(class) = &b.target else {
                        if let Some(class) = &b.written_type {
                            self.out.add(
                                self.file,
                                self.lines.at(at),
                                Kind::Unknown,
                                &self.owner,
                                &format!("{class}.{}", m.property.name),
                                &format!("written call {citation} {arguments} UnsupportedConfig"),
                            );
                            return;
                        }
                        self.unknown(at, &format!("{citation} import unresolved {}", b.reason));
                        return;
                    };
                    (
                        format!("{class}.{}", m.property.name),
                        format!("{citation} runtime unknown"),
                    )
                }
            }
            _ => {
                self.unknown(at, "computed, optional or indirect call");
                return;
            }
        };
        self.out.add(
            self.file,
            self.lines.at(at),
            if description == "this" || matches!(c.callee, Expression::Identifier(_)) {
                Kind::Call
            } else {
                Kind::TypedCall
            },
            &self.owner,
            &target,
            &format!("{description} {arguments}"),
        );
        if self.returning {
            self.out.add(
                self.file,
                self.lines.at(at),
                Kind::Return,
                &format!("{target}#result"),
                &format!("{}#result", self.owner),
                "returned call result",
            );
        }
        for (i, arg) in c.arguments.iter().enumerate() {
            let Some(e) = arg.as_expression() else {
                self.unknown(arg.span().start, "spread changes argument positions");
                break;
            };
            if let Some(value) = access(e) {
                if let Some(param) = self.flow_source(e) {
                    self.out.add(
                        self.file,
                        self.lines.at(arg.span().start),
                        Kind::Argument,
                        &param,
                        &format!("{target}#{}", i + 1),
                        &format!("passes {value}"),
                    );
                } else {
                    self.unknown(
                        arg.span().start,
                        "argument comes from a local, mutated or possibly aliased binding",
                    );
                }
            } else if !e.is_literal() {
                self.unknown(arg.span().start, "constructed argument flow unresolved");
            }
        }
    }
}
impl<'a> Visit<'a> for Collector<'_> {
    fn visit_call_expression(&mut self, c: &CallExpression<'a>) {
        let start = self.out.facts.len();
        self.direct(c);
        if self.nested > 0 && start < self.out.facts.len() {
            self.out.callback_sites.push(start..self.out.facts.len());
        }
        let before = std::mem::take(&mut self.returning);
        walk::walk_call_expression(self, c);
        self.returning = before;
    }
    fn visit_return_statement(&mut self, r: &ReturnStatement<'a>) {
        let before = self.returning;
        self.returning = self.nested == 0
            && r.argument
                .as_ref()
                .is_some_and(|arg| self.return_value(arg));
        walk::walk_return_statement(self, r);
        self.returning = before;
    }
    fn visit_function(&mut self, f: &Function<'a>, flags: ScopeFlags) {
        self.nested += 1;
        let before = std::mem::take(&mut self.instance);
        walk::walk_function(self, f, flags);
        self.instance = before;
        self.nested -= 1;
    }
    fn visit_arrow_function_expression(&mut self, f: &ArrowFunctionExpression<'a>) {
        self.nested += 1;
        walk::walk_arrow_function_expression(self, f);
        self.nested -= 1;
    }
    fn visit_class(&mut self, c: &Class<'a>) {
        self.unknown(c.span.start, "nested class")
    }
    fn visit_tagged_template_expression(&mut self, t: &TaggedTemplateExpression<'a>) {
        self.unknown(t.span.start, "tagged template or dynamic SQL");
    }
}
