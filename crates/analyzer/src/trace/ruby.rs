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
pub(super) fn collect(
    out: &mut Trace,
    parser: &mut Parser,
    file: &str,
    s: &str,
) -> Result<(), String> {
    let tree = parser.parse(s, None).ok_or("Cannot parse Ruby input")?;
    let root = tree.root_node();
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
            }
            "method" | "singleton_method" => {
                let Some(name) = attr("name").filter(|v| ident(v)) else {
                    out.unknown(file, line, &owner, "unresolved Ruby method");
                    continue;
                };
                owner = format!("{file}::{class}.{name}");
                out.add(file, line, Kind::Declare, &owner, &owner, "Ruby method");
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
                    "where" | "find_by" | "select" | "pluck" | "order" | "create" | "create!"
                    | "update_all" => {
                        if let (Some(model), Some(args)) = (
                            receiver.filter(|s| {
                                ident(s) && s.starts_with(|c: char| c.is_ascii_uppercase())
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
                                if let Some(field) = literal(key, s) {
                                    out.add(
                                        file,
                                        at,
                                        kind,
                                        &owner,
                                        &format!("{model}.{field}"),
                                        &format!("ActiveRecord syntax {method}"),
                                    );
                                } else {
                                    out.unknown(file, at, &owner, "dynamic ActiveRecord column")
                                }
                            }
                            out.unknown(
                                file,
                                line,
                                &owner,
                                "ActiveRecord runtime model and table mapping unresolved",
                            );
                        } else {
                            out.unknown(
                                file,
                                line,
                                &owner,
                                "dynamic ActiveRecord receiver or scope",
                            )
                        }
                    }
                    "send" | "public_send" | "execute" | "find_by_sql" | "method_missing" => {
                        out.unknown(file, line, &owner, "dynamic Ruby dispatch or SQL")
                    }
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
