use super::{Kind, Trace, ident};
use tree_sitter::{Node, Parser};
fn text<'s>(n: Node<'_>, s: &'s str) -> &'s str {
    &s[n.byte_range()]
}
fn literal<'s>(n: Node<'_>, s: &'s str) -> Option<&'s str> {
    let raw = text(n, s);
    let name = match n.kind() {
        "simple_symbol" => raw.strip_prefix(':')?,
        "hash_key_symbol" => raw,
        "string" if n.named_child_count() == 1 && n.named_child(0)?.kind() == "string_content" => {
            text(n.named_child(0)?, s)
        }
        _ => return None,
    };
    ident(name).then_some(name)
}
#[derive(Default)]
pub(super) struct Bindings {
    routes: Vec<crate::catalog::Fact>,
    columns: Vec<(String, String, String, u64)>,
    nested_constants: std::collections::BTreeSet<String>,
    tables: std::collections::BTreeMap<String, Vec<String>>,
    controllers: std::collections::BTreeMap<String, Vec<String>>,
}
impl Bindings {
    pub(super) fn collect(
        &mut self,
        out: &mut Trace,
        parser: &mut Parser,
        file: &str,
        s: &str,
    ) -> Result<(), String> {
        let tree = parser.parse(s, None).ok_or("Cannot parse Ruby input")?;
        let root = tree.root_node();
        // Collect lexical conflicts independently. Even an unsupported outer
        // namespace or a branch skipped by the recognizer can shadow a model.
        let mut scope = vec![(root, false, false)];
        while let Some((node, nested, lhs)) = scope.pop() {
            let namespace = matches!(node.kind(), "module" | "class");
            let declaration = if namespace {
                node.child_by_field_name("name")
            } else if matches!(node.kind(), "assignment" | "operator_assignment") {
                node.child_by_field_name("left")
            } else {
                None
            };
            if lhs && node.kind() == "constant" {
                self.nested_constants.insert(text(node, s).into());
            }
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                let defines = Some(child) == declaration
                    && (nested || !namespace || child.kind() != "constant");
                scope.push((child, nested || namespace, lhs || defines));
            }
        }
        if file == "config/routes.rb" {
            self.routes = crate::catalog::rails_facts(parser, file, s)?;
            return Ok(());
        }
        if root.has_error() {
            out.unknown(file, 1, file, "Ruby parse error");
            return Ok(());
        }
        let mut stack = vec![(root, String::new(), file.to_string())];
        while let Some((n, mut class, mut owner)) = stack.pop() {
            let line = n.start_position().row as u64 + 1;
            let attr = |key| n.child_by_field_name(key).map(|c| text(c, s));
            match n.kind() {
                "module" | "class" => {
                    let Some(name) = attr("name").filter(|v| ident(v)) else {
                        out.unknown(file, line, &owner, "dynamic Ruby namespace");
                        continue;
                    };
                    if !class.is_empty() {
                        class.push('.');
                    }
                    class.push_str(name);
                    owner = format!("{file}::{class}");
                    if file.starts_with("app/models/")
                        && let Some(body) = n.child_by_field_name("body")
                    {
                        let mut cursor = body.walk();
                        for item in body
                            .named_children(&mut cursor)
                            .filter(|n| n.kind() == "assignment")
                        {
                            if item
                                .child_by_field_name("left")
                                .is_some_and(|v| text(v, s) == "self.table_name")
                            {
                                let table = item
                                    .child_by_field_name("right")
                                    .and_then(|v| literal(v, s))
                                    .unwrap_or("");
                                self.tables
                                    .entry(class.clone())
                                    .or_default()
                                    .push(table.into());
                            }
                        }
                    }
                }
                "method" | "singleton_method" => {
                    let Some(name) = attr("name").filter(|v| ident(v)) else {
                        out.unknown(file, line, &owner, "unresolved Ruby method");
                        continue;
                    };
                    owner = format!("{file}::{class}.{name}");
                    out.add(file, line, Kind::Declare, &owner, &owner, "Ruby method");
                    if n.kind() == "method" && file.starts_with("app/controllers/") {
                        self.controllers
                            .entry(format!("{class}.{name}"))
                            .or_default()
                            .push(owner.clone());
                    }
                }
                "call" => {
                    let method = attr("method").unwrap_or("");
                    let args = n.child_by_field_name("arguments");
                    let arg = |i| literal(args?.named_child(i)?, s);
                    let receiver = attr("receiver");
                    let mut record = |kind, model: &str, field: &str, at| {
                        out.add(file, at, kind, &owner, &format!("{model}.{field}"), method);
                    };
                    match method {
                        "create_table" if file == "db/schema.rb" && receiver.is_none() => {
                            let block = n.child_by_field_name("block");
                            let variable = block
                                .and_then(|b| b.child_by_field_name("parameters"))
                                .and_then(|p| p.named_child(0));
                            let body = block.and_then(|b| b.child_by_field_name("body"));
                            if let (Some(table), Some(var), Some(body)) = (arg(0), variable, body) {
                                let mut cursor = body.walk();
                                for col in body.named_children(&mut cursor) {
                                    let at = col.start_position().row as u64 + 1;
                                    let receiver =
                                        col.child_by_field_name("receiver").map(|r| text(r, s));
                                    let ty = col.child_by_field_name("method").map(|r| text(r, s));
                                    if receiver == Some(text(var, s))
                                        && matches!(
                                            ty,
                                            Some(
                                                "integer"
                                                    | "string"
                                                    | "text"
                                                    | "bigint"
                                                    | "decimal"
                                                    | "datetime"
                                                    | "date"
                                                    | "boolean"
                                                    | "float"
                                                    | "json"
                                                    | "jsonb"
                                                    | "uuid"
                                                    | "binary"
                                            )
                                        )
                                        && let Some(field) = col
                                            .child_by_field_name("arguments")
                                            .and_then(|a| a.named_child(0))
                                            .and_then(|v| literal(v, s))
                                    {
                                        self.columns.push((
                                            file.into(),
                                            table.into(),
                                            field.into(),
                                            at,
                                        ));
                                        let key = format!("{table}.{field}");
                                        out.add(
                                            file,
                                            at,
                                            Kind::Declare,
                                            &key,
                                            &key,
                                            "Rails schema column",
                                        );
                                    } else if col.kind() != "comment" {
                                        out.unknown(
                                            file,
                                            at,
                                            table,
                                            "unsupported schema declaration",
                                        )
                                    }
                                }
                            } else {
                                out.unknown(file, line, owner.as_str(), "dynamic table definition")
                            }
                            continue;
                        }
                        "add_column" | "remove_column" | "rename_column" | "change_column"
                            if file.starts_with("db/") && receiver.is_none() =>
                        {
                            if let (Some(table), Some(col)) = (arg(0), arg(1)) {
                                record(Kind::Alter, table, col, line);
                                if method == "rename_column" {
                                    if let Some(new) = arg(2) {
                                        record(Kind::Alter, table, new, line)
                                    } else {
                                        out.unknown(file, line, &owner, "dynamic rename target")
                                    }
                                }
                            } else {
                                out.unknown(file, line, &owner, "dynamic migration column")
                            }
                        }
                        "where" | "find_by" | "select" | "pluck" | "order" | "create"
                        | "create!" | "update_all" => {
                            if let (Some(model), Some(args)) = (
                                receiver.filter(|s| {
                                    !class.contains('.')
                                        && ident(s)
                                        && s.starts_with(|c: char| c.is_ascii_uppercase())
                                }),
                                args,
                            ) {
                                let kind = match method {
                                    "select" | "pluck" => Kind::Select,
                                    "order" => Kind::Order,
                                    "create" | "create!" => Kind::Insert,
                                    "update_all" => Kind::Update,
                                    _ => Kind::Filter,
                                };
                                let mut cursor = args.walk();
                                for pair in args.named_children(&mut cursor) {
                                    let key = pair.child_by_field_name("key").unwrap_or(pair);
                                    let at = key.start_position().row as u64 + 1;
                                    if let Some(field) = literal(key, s).filter(|_| {
                                        pair.kind() == "pair"
                                            || matches!(method, "select" | "pluck" | "order")
                                    }) {
                                        out.add(
                                            file,
                                            at,
                                            kind,
                                            &owner,
                                            &format!("rails::{model}.{field}"),
                                            &format!("ActiveRecord syntax {method}"),
                                        );
                                    } else {
                                        out.unknown(file, at, &owner, "dynamic ActiveRecord column")
                                    }
                                }
                            } else {
                                out.unknown(
                                    file,
                                    line,
                                    &owner,
                                    "dynamic ActiveRecord receiver or namespaced scope",
                                )
                            }
                        }
                        "send" | "public_send" | "execute" | "find_by_sql" | "method_missing" => {
                            out.unknown(file, line, &owner, "dynamic Ruby dispatch or SQL")
                        }
                        _ if receiver.is_some() => out.unknown(
                            file,
                            line,
                            &owner,
                            "Ruby call receiver or dispatch unresolved",
                        ),
                        _ => (),
                    }
                }
                _ => (),
            }
            let mut cursor = n.walk();
            for child in n.named_children(&mut cursor) {
                if child.start_position().row > u32::MAX as usize {
                    return Err("Ruby location overflow".into());
                }
                stack.push((child, class.clone(), owner.clone()));
            }
        }
        Ok(())
    }
    pub(super) fn resolve(self, out: &mut Trace) {
        // Ruby resolves a bare constant through its lexical nesting. Without
        // loading Ruby we cannot choose between same-named declarations.
        for fact in &mut out.facts {
            if let Some((model, _)) = fact
                .to
                .strip_prefix("rails::")
                .and_then(|s| s.split_once('.'))
                && self.nested_constants.contains(model)
            {
                fact.kind = Kind::Unknown;
                fact.note = "ambiguous Ruby constant in nested lexical scope".into();
            }
        }
        for route in self.routes {
            if route.kind == crate::catalog::Kind::RailsRoute
                && let Some(target) = route.target
                && let Some([owner]) = self
                    .controllers
                    .get(&target.replace("::", "."))
                    .map(Vec::as_slice)
            {
                out.add(
                    &route.file,
                    route.line,
                    Kind::Route,
                    &format!("{}:{}::{}", route.file, route.line, route.name),
                    owner,
                    "Rails convention, runtime unknown",
                );
            } else {
                out.unknown(
                    &route.file,
                    route.line,
                    &format!("{}:{}::{}", route.file, route.line, route.name),
                    "unsupported Rails route or ambiguous action",
                )
            }
        }
        for (model, tables) in self.tables {
            if let [table] = tables.as_slice()
                && !table.is_empty()
            {
                for (file, t, col, line) in &self.columns {
                    if table == t {
                        out.add(
                            file,
                            *line,
                            Kind::Column,
                            &format!("rails::{model}.{col}"),
                            &format!("{t}.{col}"),
                            "Rails explicit table and schema",
                        );
                    }
                }
            }
        }
    }
}
