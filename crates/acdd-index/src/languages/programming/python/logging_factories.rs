use crate::ast::syntax::{field, text};
use tree_sitter::Node as Syntax;

fn is_safe_logging_identifier(
    node: Syntax<'_>,
    source: &str,
    setters: &[&str],
    name: &str,
) -> bool {
    let mut value = node;
    let mut factory_changed = setters.contains(&name);
    while let Some(parent) = value.parent().filter(|parent| {
        (parent.kind() == "attribute" && parent.child_by_field_name("object") == Some(value))
            || parent.kind() == "parenthesized_expression"
    }) {
        factory_changed |= field(parent, source, "attribute") == Some("setLoggerClass");
        value = parent;
    }
    let level_constant = value.kind() == "attribute"
        && matches!(
            field(value, source, "attribute"),
            Some("CRITICAL" | "ERROR" | "WARNING" | "INFO" | "DEBUG" | "NOTSET")
        )
        && value
            .parent()
            .is_some_and(|parent| matches!(parent.kind(), "argument_list" | "keyword_argument"));
    let type_annotation = value.kind() == "attribute"
        && matches!(
            field(value, source, "attribute"),
            Some("Logger" | "LoggerAdapter")
        )
        && is_in_type_annotation(value);
    level_constant
        || type_annotation
        || value.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                "dotted_name" | "aliased_import" | "import_statement" | "import_from_statement"
            ) || (parent.kind() == "call"
                && parent.child_by_field_name("function") == Some(value)
                && !factory_changed)
        })
}

fn is_in_type_annotation(value: Syntax<'_>) -> bool {
    let mut anc = value.parent();
    while let Some(parent) = anc {
        if parent.kind() == "type" {
            return true;
        }
        if matches!(
            parent.kind(),
            "function_definition"
                | "class_definition"
                | "lambda"
                | "block"
                | "module"
                | "expression_statement"
                | "assignment"
                | "augmented_assignment"
                | "default_parameter"
                | "typed_default_parameter"
                | "typed_parameter"
                | "return_statement"
        ) {
            return false;
        }
        anc = parent.parent();
    }
    false
}

fn collect_logging_imports<'a>(
    root: Syntax<'_>,
    source: &'a str,
) -> (Vec<(&'a str, tree_sitter::Point, bool)>, Vec<&'a str>) {
    let mut imports = Vec::new();
    let mut setters = Vec::new();
    let mut cursor = root.walk();
    for statement in root.named_children(&mut cursor) {
        if !matches!(
            statement.kind(),
            "import_statement" | "import_from_statement"
        ) {
            continue;
        }
        let from = statement.kind() == "import_from_statement";
        if from && field(statement, source, "module_name") != Some("logging") {
            continue;
        }
        let expected = if from { "getLogger" } else { "logging" };
        let mut names = statement.walk();
        for child in statement.children_by_field_name("name", &mut names) {
            let name = field(child, source, "name").unwrap_or_else(|| text(child, source));
            if from && name == "setLoggerClass" {
                setters.push(field(child, source, "alias").unwrap_or(name));
            }
            if name == expected {
                let alias = field(child, source, "alias").unwrap_or(name);
                imports.push((alias, statement.start_position(), true));
            }
        }
    }
    (imports, setters)
}

fn invalidate_unsafe_logging_imports(
    root: Syntax<'_>,
    source: &str,
    imports: &mut [(&str, tree_sitter::Point, bool)],
    setters: &[&str],
) {
    let mut cursor = root.walk();
    let mut visited = 0usize;
    loop {
        let node = cursor.node();
        visited += 1;
        if visited > 65_536 {
            for (_, _, safe) in imports.iter_mut() {
                *safe = false;
            }
            break;
        }
        if node.kind() == "identifier" {
            let name = text(node, source);
            if (imports.iter().any(|(alias, _, _)| *alias == name) || setters.contains(&name))
                && !is_safe_logging_identifier(node, source, setters, name)
            {
                for (_, _, safe) in imports.iter_mut() {
                    *safe = false;
                }
            }
        }
        if !crate::ast::syntax::advance_cursor(&mut cursor, true) {
            break;
        }
    }
}

/// Sparse eligibility for finite logging factory contracts. Nested same-named
/// shadows conservatively block inference when their namespace escapes.
pub(super) fn collect(root: Syntax<'_>, source: &str, offset: usize) -> serde_json::Value {
    let (mut imports, setters) = collect_logging_imports(root, source);
    if imports.is_empty() {
        return serde_json::Value::Null;
    }
    invalidate_unsafe_logging_imports(root, source, &mut imports, &setters);
    serde_json::json!(imports
        .into_iter()
        .map(|(alias, position, safe)| {
            serde_json::json!({"alias": alias, "line": position.row + offset + 1,
            "column": position.column, "safe": safe})
        })
        .collect::<Vec<_>>())
}
