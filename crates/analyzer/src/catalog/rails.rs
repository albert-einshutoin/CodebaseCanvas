//! Read only direct Rails DSL statements. Do not expand inflections, resource
//! routes, callbacks, conditional code, or arbitrary Ruby into runtime edges.
use super::{Fact, File, Kind};
use tree_sitter::{Node, Parser};

fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    &source[node.byte_range()]
}
fn field<'a>(node: Node<'_>, key: &str, source: &'a str) -> Option<&'a str> {
    Some(text(node.child_by_field_name(key)?, source))
}
fn literal<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    match node.kind() {
        "simple_symbol" => text(node, source).strip_prefix(':'),
        "string"
            if node.named_child_count() == 1
                && node.named_child(0)?.kind() == "string_content"
                && text(node, source).starts_with(['\'', '"']) =>
        {
            Some(text(node.named_child(0)?, source))
        }
        _ => None,
    }
}
fn statements(body: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..body.named_child_count())
        .filter_map(move |i| body.named_child(i as u32))
        .filter(|n| n.kind() != "comment")
}
fn line(node: Node<'_>) -> u64 {
    node.start_position().row as u64 + 1
}
fn block(call: Node<'_>) -> Option<Node<'_>> {
    let b = call.child_by_field_name("block")?;
    if b.child_by_field_name("parameters").is_some() {
        return None;
    }
    b.child_by_field_name("body")
}
fn name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
fn constant(s: &str) -> Option<String> {
    let mut result = String::new();
    for word in s.split('_') {
        let mut chars = word.chars();
        let first = chars.next()?;
        if !first.is_ascii_lowercase()
            || !chars
                .clone()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        {
            return None;
        }
        result.push(first.to_ascii_uppercase());
        result.extend(chars)
    }
    Some(result)
}
fn route(
    file: &mut File<'_>,
    source: &str,
    node: Node<'_>,
    prefix: &str,
    namespace: &str,
    depth: u8,
) -> Option<()> {
    if node.kind() != "call" || node.child_by_field_name("receiver").is_some() {
        return None;
    }
    let verb = field(node, "method", source)?;
    let args = node.child_by_field_name("arguments")?;
    let first = literal(args.named_child(0)?, source)?;
    let at = line(node);
    if verb == "namespace" && args.named_child_count() == 1 && depth < 8 {
        let scope = format!("{namespace}{}::", constant(first)?);
        let path = format!("{prefix}/{first}");
        for inner in statements(block(node)?) {
            if route(file, source, inner, &path, &scope, depth + 1).is_none() {
                file.add(
                    line(inner),
                    Kind::Unknown,
                    "Unsupported namespaced route",
                    None,
                )
            }
        }
        return Some(());
    }
    if node.child_by_field_name("block").is_some() {
        return None;
    }
    if matches!(verb, "resource" | "resources") && args.named_child_count() == 1 && name(first) {
        file.add(
            at,
            Kind::RailsResource,
            &format!("{verb} {prefix}/{first}"),
            None,
        );
        return Some(());
    }
    if !matches!(
        verb,
        "get" | "post" | "put" | "patch" | "delete" | "head" | "options"
    ) || args.named_child_count() != 2
        || !first
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/_:-.".contains(c))
        || first.contains("//")
    {
        return None;
    }
    let pair = args.named_child(1)?;
    if pair.kind() != "pair" || field(pair, "key", source)? != "to" {
        return None;
    }
    let action = literal(pair.child_by_field_name("value")?, source)?;
    let (controller, method) = action.split_once('#')?;
    if !name(method) {
        return None;
    }
    let owner = controller
        .split('/')
        .map(constant)
        .collect::<Option<Vec<_>>>()?
        .join("::");
    let path = format!(
        "{} {prefix}/{}",
        verb.to_ascii_uppercase(),
        first.trim_start_matches('/')
    );
    let handler = format!("{namespace}{owner}Controller.{method}");
    file.add(at, Kind::RailsRoute, &path, Some(&handler));
    Some(())
}

fn declaration(
    file: &mut File<'_>,
    source: &str,
    node: Node<'_>,
    ns: &str,
    depth: u8,
) -> Option<()> {
    if depth > 8 {
        return None;
    }
    let class = field(node, "name", source)?;
    if !class.split("::").all(name) {
        return None;
    }
    let owner = format!("{ns}{class}");
    if node.kind() == "module" {
        for item in statements(node.child_by_field_name("body")?) {
            if declaration(file, source, item, &format!("{owner}::"), depth + 1).is_none() {
                file.add(
                    line(item),
                    Kind::Unknown,
                    "Unsupported Ruby namespace member",
                    None,
                )
            }
        }
        return Some(());
    }
    if node.kind() != "class" {
        return None;
    }
    file.add(line(node), Kind::Class, &owner, None);
    let Some(body) = node.child_by_field_name("body") else {
        return Some(());
    };
    let controller = file.path.starts_with("app/controllers/");
    for item in statements(body) {
        if controller
            && item.kind() == "method"
            && let Some(method) = field(item, "name", source)
            && name(method)
        {
            file.add(
                line(item),
                Kind::ControllerMethod,
                &format!("{owner}.{method}"),
                None,
            );
        } else if !controller
            && item.kind() == "call"
            && item.child_by_field_name("receiver").is_none()
            && let Some(
                macro_name @ ("belongs_to" | "has_many" | "has_one" | "has_and_belongs_to_many"),
            ) = field(item, "method", source)
            && let Some(args) = item.child_by_field_name("arguments")
            && let Some(value) = args
                .named_child(0)
                .and_then(|n| literal(n, source))
                .filter(|v| name(v))
        {
            file.add(
                line(item),
                Kind::Association,
                &format!("{owner} {macro_name}"),
                Some(value),
            );
            if args.named_child_count() > 1 || item.child_by_field_name("block").is_some() {
                file.add(
                    line(item),
                    Kind::Unknown,
                    "Association options or scope",
                    None,
                )
            }
        } else if item.kind() != "method"
            && !matches!(text(item, source), "private" | "protected" | "public")
        {
            file.add(
                line(item),
                Kind::Unknown,
                "Unexpanded Ruby class member",
                None,
            )
        }
    }
    Some(())
}
pub(super) fn parse(file: &mut File<'_>, parser: &mut Parser, source: &str) -> Result<(), String> {
    let tree = parser
        .parse(source, None)
        .ok_or("Ruby parser interrupted")?;
    let root = tree.root_node();
    for node in statements(root) {
        if node.has_error() {
            let mut error = node;
            while let Some(child) = error.children(&mut error.walk()).find(|n| n.has_error()) {
                error = child;
            }
            file.add(line(error), Kind::Unknown, "Ruby parse error", None);
            continue;
        }
        if file.path == "config/routes.rb" {
            if node.kind() == "call"
                && field(node, "receiver", source) == Some("Rails.application.routes")
                && field(node, "method", source) == Some("draw")
                && node.child_by_field_name("arguments").is_none()
                && let Some(body) = block(node)
            {
                for item in statements(body) {
                    if route(file, source, item, "", "", 0).is_none() {
                        file.add(
                            line(item),
                            Kind::Unknown,
                            "Unsupported or dynamic Rails route",
                            None,
                        )
                    }
                }
            } else {
                file.add(
                    line(node),
                    Kind::Unknown,
                    "Unsupported route container",
                    None,
                )
            }
        } else if declaration(file, source, node, "", 0).is_none() {
            file.add(
                line(node),
                Kind::Unknown,
                "Unsupported Ruby declaration",
                None,
            );
        }
    }
    Ok(())
}

// Inflection can be customized. Only show a conventional pairing if it
// actually has one declaration in the selected controller files.
pub(super) fn verify_routes(facts: &mut Vec<Fact>) {
    let mut methods = std::collections::HashMap::new();
    for fact in facts.iter().filter(|f| f.kind == Kind::ControllerMethod) {
        *methods.entry(fact.name.clone()).or_insert(0usize) += 1;
    }
    let mut gaps = Vec::new();
    for route in facts.iter_mut().filter(|f| f.kind == Kind::RailsRoute) {
        let Some(handler) = route.target.as_ref() else {
            continue;
        };
        if methods.get(handler) != Some(&1) {
            route.target = None;
            gaps.push(Fact {
                file: route.file.clone(),
                line: route.line,
                kind: Kind::Unknown,
                name: "Missing or ambiguous controller declaration".into(),
                target: Some(route.name.clone()),
            });
        }
    }
    facts.extend(gaps);
}
