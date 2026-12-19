use crate::ast::syntax::{text, Syntax};

pub(crate) fn collect_use(
    node: Syntax<'_>,
    source: &str,
    prefix: &str,
    out: &mut Vec<(String, String)>,
) {
    fn joined(prefix: &str, name: &str) -> String {
        if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}::{name}")
        }
    }
    match node.kind() {
        "scoped_use_list" => {
            if let (Some(path), Some(list)) = (
                node.child_by_field_name("path"),
                node.child_by_field_name("list"),
            ) {
                collect_use(list, source, &joined(prefix, text(path, source)), out);
            }
        }
        "use_list" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_use(child, source, prefix, out);
            }
        }
        "use_as_clause" => {
            if let (Some(path), Some(alias)) = (
                node.child_by_field_name("path"),
                node.child_by_field_name("alias"),
            ) {
                let path = text(path, source);
                let name = if path == "self" {
                    prefix.to_owned()
                } else {
                    joined(prefix, path)
                };
                if !name.is_empty() {
                    out.push((name, text(alias, source).to_owned()));
                }
            }
        }
        "use_wildcard" => {
            let path = node.named_child(0).map(|child| text(child, source));
            let name = path.map_or_else(|| prefix.to_owned(), |path| joined(prefix, path));
            out.push((format!("{name}::*"), "*".into()));
        }
        "self" if !prefix.is_empty() => {
            out.push((
                prefix.to_owned(),
                prefix.rsplit("::").next().unwrap_or(prefix).into(),
            ));
        }
        "identifier" | "scoped_identifier" | "crate" | "super" | "self" => {
            let name = joined(prefix, text(node, source));
            out.push((
                name.clone(),
                name.rsplit("::").next().unwrap_or(&name).into(),
            ));
        }
        _ => {}
    }
}

/// Adds the lowercase names a `use` declaration binds (the importable function-value shapes) and
/// `*` for a glob import, whose members are resolved by the linker.
pub(crate) fn imported_callable_names(
    decl: Syntax<'_>,
    source: &str,
    out: &mut std::collections::HashSet<String>,
) {
    let Some(argument) = decl.child_by_field_name("argument") else {
        return;
    };
    let mut bound = Vec::new();
    collect_use(argument, source, "", &mut bound);
    out.extend(bound.into_iter().map(|(_, local)| local).filter(|local| {
        local == "*" || local.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
    }));
}

/// A scoped path joined from its parsed name components with the profile separator, skipping every
/// type-argument subtree (`Row::<fn() -> i32>::parse` -> `Row::parse`), so neither comments, literals,
/// nor operators inside generic arguments reach the lookup key.
pub(crate) fn path_without_generics(node: Syntax<'_>, source: &str) -> String {
    fn components<'a>(node: Syntax<'_>, source: &'a str, out: &mut Vec<&'a str>) {
        let field = |name: &str| node.child_by_field_name(name);
        let inner = match node.kind() {
            "scoped_identifier" | "scoped_type_identifier" => {
                field("path").inspect(|path| components(*path, source, out));
                field("name")
            }
            "generic_type" | "generic_type_with_turbofish" => field("type"),
            "generic_function" => field("function"),
            _ => {
                out.push(text(node, source).trim());
                None
            }
        };
        if let Some(inner) = inner {
            components(inner, source, out);
        }
    }
    let mut parts = Vec::new();
    components(node, source, &mut parts);
    parts.join(super::RUST_TYPE_SYNTAX.separator)
}
