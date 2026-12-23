use crate::ast::syntax::{text, Syntax};
use crate::models::Facts;
use crate::semantic::types::model::ExportBinding;
use std::collections::HashSet;

fn source_key(node: Syntax<'_>, line_offset: usize) -> (usize, usize) {
    let position = node.start_position();
    (position.row + 1 + line_offset, position.column)
}

fn collect_module_declaration<'tree>(
    node: Syntax<'tree>,
    source: &str,
    declarations: &mut Vec<(String, Syntax<'tree>)>,
) {
    match node.kind() {
        "function_declaration"
        | "class_declaration"
        | "enum_declaration"
        | "interface_declaration"
        | "type_alias_declaration" => {
            if let Some(name) = node.child_by_field_name("name") {
                declarations.push((text(name, source).to_owned(), node));
            }
        }
        "lexical_declaration" | "variable_declaration" => {
            let mut cursor = node.walk();
            for declaration in node.named_children(&mut cursor) {
                if declaration.kind() != "variable_declarator" {
                    continue;
                }
                let Some(name) = declaration
                    .child_by_field_name("name")
                    .filter(|name| name.kind() == "identifier")
                else {
                    continue;
                };
                let name = text(name, source).to_owned();
                declarations.push((name.clone(), declaration));
                if let Some(value) = declaration.child_by_field_name("value") {
                    if matches!(
                        value.kind(),
                        "function_expression" | "arrow_function" | "class"
                    ) || super::value_flow::namespaces::namespace_name(value, source).is_some()
                    {
                        declarations.push((name, value));
                    }
                }
            }
        }
        _ => {}
    }
}

fn module_declarations<'tree>(root: Syntax<'tree>, source: &str) -> Vec<(String, Syntax<'tree>)> {
    let mut declarations = Vec::new();
    let mut cursor = root.walk();
    // Only visit declarations owned by the module. In particular, do not enter statement blocks.
    for statement in root.named_children(&mut cursor) {
        if statement.kind() == "export_statement" {
            let mut export_cursor = statement.walk();
            for declaration in statement.named_children(&mut export_cursor) {
                collect_module_declaration(declaration, source, &mut declarations);
            }
        } else {
            collect_module_declaration(statement, source, &mut declarations);
            if statement.kind() == "expression_statement" {
                if let Some(value) = statement
                    .named_child(0)
                    .filter(|node| node.kind() == "assignment_expression")
                    .and_then(|assignment| assignment.child_by_field_name("right"))
                    .filter(|value| matches!(value.kind(), "function_expression" | "class"))
                {
                    if let Some(name) = value.child_by_field_name("name") {
                        declarations.push((text(name, source).to_owned(), value));
                    }
                }
            }
        }
    }
    declarations
}

/// Namespace callables are reachable through the exported binding.
fn export_namespace_members(
    declaration: Syntax<'_>,
    line_offset: usize,
    exported_declarations: &mut HashSet<(usize, usize)>,
    exported_class_members: &mut HashSet<(usize, usize)>,
) {
    if declaration.kind() != "object" {
        return;
    }
    for member in declaration.named_children(&mut declaration.walk()) {
        let callable = member.child_by_field_name("value").unwrap_or(member);
        exported_declarations.insert(source_key(callable, line_offset));
        exported_class_members.insert(source_key(callable, line_offset));
    }
}

pub(super) fn finalize_file_visibility(
    root: Syntax<'_>,
    source: &str,
    facts: &mut Facts,
    exports: &[ExportBinding],
) {
    let exported_locals = exports
        .iter()
        .filter(|export| !export.type_only && export.module.is_none())
        .filter_map(|export| export.local.as_deref())
        .collect::<HashSet<_>>();
    if exported_locals.is_empty() {
        for node in facts
            .nodes
            .iter_mut()
            .filter(|node| node.kind != crate::models::tags::NodeKind::Field)
        {
            node.set_detail(
                crate::models::details::NodeDetailKey::IS_PUBLIC,
                serde_json::json!(false),
            );
        }
        return;
    }
    let module_line = facts
        .nodes
        .iter()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module)
        .map(|node| node.line)
        .unwrap_or(1);
    let line_offset = module_line.saturating_sub(root.start_position().row + 1);
    let mut exported_declarations = HashSet::new();
    let mut exported_class_members = HashSet::new();
    for (name, declaration) in module_declarations(root, source) {
        if !exported_locals.contains(name.as_str()) {
            continue;
        }
        exported_declarations.insert(source_key(declaration, line_offset));
        export_namespace_members(
            declaration,
            line_offset,
            &mut exported_declarations,
            &mut exported_class_members,
        );
        if matches!(declaration.kind(), "class_declaration" | "class") {
            // The class declaration's actual members carry its owner identity, even when a
            // block-local class happens to share its name and qualified name.
            if let Some(body) = declaration.child_by_field_name("body").or_else(|| {
                let mut cursor = declaration.walk();
                let body = declaration
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "class_body");
                body
            }) {
                let mut cursor = body.walk();
                exported_class_members.extend(
                    body.named_children(&mut cursor)
                        .map(|member| source_key(member, line_offset)),
                );
            }
        }
    }
    if exported_declarations.is_empty() {
        for node in facts
            .nodes
            .iter_mut()
            .filter(|node| node.kind != crate::models::tags::NodeKind::Field)
        {
            node.set_detail(
                crate::models::details::NodeDetailKey::IS_PUBLIC,
                serde_json::json!(false),
            );
        }
        return;
    }
    for node in facts
        .nodes
        .iter_mut()
        .filter(|node| node.kind != crate::models::tags::NodeKind::Field)
    {
        let position = node
            .detail_get(crate::models::details::NodeDetailKey::COLUMN)
            .and_then(serde_json::Value::as_u64)
            .map(|column| (node.line, crate::models::json_usize(column)));
        let is_public = match node.kind.as_str() {
            "class" => position.is_some_and(|position| exported_declarations.contains(&position)),
            "method" => position.is_some_and(|position| {
                exported_class_members.contains(&position)
                    && *node.detail_entry(crate::models::details::NodeDetailKey::IS_PUBLIC)
                        != serde_json::Value::Bool(false)
            }),
            _ => position.is_some_and(|position| exported_declarations.contains(&position)),
        };
        node.set_detail(
            crate::models::details::NodeDetailKey::IS_PUBLIC,
            serde_json::json!(is_public),
        );
    }
}
