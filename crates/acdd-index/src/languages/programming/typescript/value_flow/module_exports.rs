use crate::ast::syntax::{field, text, Syntax};
use crate::languages::programming::typescript::commonjs::required_module;
use crate::semantic::types::model::ExportBinding;
use std::collections::HashSet;

fn binding(
    name: &str,
    local: Option<&str>,
    module: Option<&str>,
    type_only: bool,
    star: bool,
) -> ExportBinding {
    ExportBinding {
        name: name.to_owned(),
        local: local.map(str::to_owned),
        module: module.map(str::to_owned),
        type_only,
        star,
    }
}

fn is_nested_commonjs_mutation(node: Syntax<'_>, root: Syntax<'_>, source: &str) -> bool {
    node.kind() == "assignment_expression"
        && field(node, source, "left").is_some_and(|left| {
            left == "module.exports"
                || left.starts_with("exports.")
                || left.starts_with("module.exports.")
        })
        && !node
            .parent()
            .and_then(|parent| parent.parent())
            .is_some_and(|parent| parent.id() == root.id())
}

fn is_type_only_import_node(node: Syntax<'_>, source: &str) -> bool {
    match node.kind() {
        "import_statement" => text(node, source).trim_start().starts_with("import type "),
        "import_specifier" => text(node, source).trim_start().starts_with("type "),
        _ => false,
    }
}

fn scan_export_imports_and_mutations<'a>(
    root: Syntax<'_>,
    source: &'a str,
) -> (bool, HashSet<&'a str>) {
    let mut commonjs_invalidated = false;
    let mut type_imports = HashSet::new();
    let mut pending = vec![(root, true, true, false)];
    while let Some((node, scan_mutations, scan_imports, inherited_type_only)) = pending.pop() {
        if scan_mutations && is_nested_commonjs_mutation(node, root, source) {
            commonjs_invalidated = true;
        }
        let type_only =
            scan_imports && (inherited_type_only || is_type_only_import_node(node, source));
        if type_only && node.kind() == "import_specifier" {
            if let Some(name) = field(node, source, "alias").or_else(|| field(node, source, "name"))
            {
                type_imports.insert(name);
            }
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            let child_mutations = scan_mutations
                && !matches!(
                    child.kind(),
                    "function_declaration"
                        | "function_expression"
                        | "arrow_function"
                        | "method_definition"
                        | "class_declaration"
                );
            let child_imports = scan_imports
                && matches!(
                    child.kind(),
                    "import_statement" | "import_clause" | "named_imports" | "import_specifier"
                );
            if child_mutations || child_imports {
                pending.push((child, child_mutations, child_imports, type_only));
            }
        }
    }
    (commonjs_invalidated, type_imports)
}

fn collect_es_export_clause(
    clause: Syntax<'_>,
    source: &str,
    module: Option<&str>,
    type_only: bool,
    result: &mut Vec<ExportBinding>,
) {
    let mut cursor = clause.walk();
    for item in clause.named_children(&mut cursor) {
        let Some(local) = field(item, source, "name") else {
            continue;
        };
        result.push(binding(
            field(item, source, "alias").unwrap_or(local),
            Some(local),
            module,
            type_only || text(item, source).trim_start().starts_with("type "),
            false,
        ));
    }
}

fn collect_es_variable_exports(
    decl: Syntax<'_>,
    source: &str,
    type_only: bool,
    result: &mut Vec<ExportBinding>,
) {
    let mut cursor = decl.walk();
    for declaration in decl.named_children(&mut cursor) {
        if let Some(name) = declaration
            .child_by_field_name("name")
            .filter(|name| name.kind() == "identifier")
        {
            let name = text(name, source);
            result.push(binding(name, Some(name), None, type_only, false));
        }
    }
}

fn collect_es_export_statement(node: Syntax<'_>, source: &str, result: &mut Vec<ExportBinding>) {
    let module = field(node, source, "source").map(|module| module.trim_matches(['\'', '"']));
    let trimmed = text(node, source).trim_start();
    let type_only = trimmed.starts_with("export type ");
    let default = trimmed.starts_with("export default ");
    if default {
        if let Some(local) = node
            .child_by_field_name("value")
            .filter(|value| value.kind() == "identifier")
        {
            result.push(binding(
                "default",
                Some(text(local, source)),
                None,
                false,
                false,
            ));
        }
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        // `export declare class A` wraps the exported declaration.
        let child = Some(child)
            .filter(|child| child.kind() == "ambient_declaration")
            .and_then(|ambient| ambient.named_child(0))
            .unwrap_or(child);
        match child.kind() {
            "export_clause" => collect_es_export_clause(child, source, module, type_only, result),
            "namespace_export" => {
                if let Some(name) = child.named_child(0) {
                    result.push(binding(text(name, source), None, module, type_only, false));
                }
            }
            "function_declaration"
            | "class_declaration"
            | "enum_declaration"
            | "interface_declaration"
            | "type_alias_declaration" => {
                if let Some(name) = field(child, source, "name") {
                    let is_type = type_only
                        || matches!(
                            child.kind(),
                            "interface_declaration" | "type_alias_declaration"
                        );
                    result.push(binding(
                        if default { "default" } else { name },
                        Some(name),
                        None,
                        is_type,
                        false,
                    ));
                }
            }
            "lexical_declaration" | "variable_declaration" => {
                collect_es_variable_exports(child, source, type_only, result);
            }
            _ => {}
        }
    }
    if module.is_some() && trimmed.starts_with("export * from") {
        result.push(binding("*", None, module, type_only, true));
    }
}

fn collect_commonjs_assignment(
    node: Syntax<'_>,
    source: &str,
    result: &mut Vec<ExportBinding>,
    module_replacements: &mut usize,
    commonjs_invalidated: &mut bool,
) {
    let Some(assignment) = node
        .named_child(0)
        .filter(|item| item.kind() == "assignment_expression")
    else {
        return;
    };
    let (Some(left), Some(right)) = (
        assignment.child_by_field_name("left"),
        assignment.child_by_field_name("right"),
    ) else {
        return;
    };
    let left = text(left, source).trim();
    if left == "module.exports" {
        *module_replacements += 1;
    }
    let function_local = |right: Syntax<'_>| {
        field(right, source, "name")
            .map(str::to_owned)
            .unwrap_or_else(|| {
                format!(
                    "anonymous@{}:{}",
                    right.start_position().row + 1,
                    right.start_position().column + 1
                )
            })
    };
    if let Some(name) = left
        .strip_prefix("exports.")
        .or_else(|| left.strip_prefix("module.exports."))
    {
        if right.kind() == "identifier" {
            result.push(binding(name, Some(text(right, source)), None, false, false));
        } else if let Some(module) = required_module(right, source) {
            result.push(binding(name, None, Some(&module), false, false));
        } else if matches!(right.kind(), "function_expression" | "arrow_function") {
            let local = function_local(right);
            result.push(binding(name, Some(&local), None, false, false));
        } else {
            result.push(binding(name, None, None, false, false));
        }
        return;
    }
    if left != "module.exports" {
        return;
    }
    if let Some(module) = required_module(right, source) {
        result.push(binding("*", None, Some(&module), false, true));
    } else if matches!(right.kind(), "function_expression" | "arrow_function") {
        let local = function_local(right);
        result.push(binding("default", Some(&local), None, false, false));
    } else if right.kind() == "object" {
        collect_commonjs_object_exports(right, source, result, commonjs_invalidated);
    } else {
        *commonjs_invalidated = true;
    }
}

fn collect_commonjs_object_exports(
    right: Syntax<'_>,
    source: &str,
    result: &mut Vec<ExportBinding>,
    commonjs_invalidated: &mut bool,
) {
    let mut cursor = right.walk();
    for item in right.named_children(&mut cursor) {
        if item.kind() == "spread_element" {
            *commonjs_invalidated = true;
        }
        if item.kind() == "shorthand_property_identifier" {
            result.push(binding(
                text(item, source),
                Some(text(item, source)),
                None,
                false,
                false,
            ));
        } else if let (Some(key), Some(value)) = (
            item.child_by_field_name("key"),
            item.child_by_field_name("value"),
        ) {
            if !matches!(key.kind(), "property_identifier" | "identifier" | "string") {
                *commonjs_invalidated = true;
            }
            if value.kind() == "identifier" {
                result.push(binding(
                    text(key, source).trim_matches(['\'', '"']),
                    Some(text(value, source)),
                    None,
                    false,
                    false,
                ));
            }
        }
    }
}

pub(in super::super) fn exports(
    root: Syntax<'_>,
    source: &str,
    bindings: &crate::ast::syntax::ScopeBindings,
) -> Vec<ExportBinding> {
    let mut result = Vec::new();
    let commonjs_shadowed = bindings
        .all
        .iter()
        .any(|name| matches!(name.as_str(), "module" | "exports"));
    let (mut commonjs_invalidated, type_imports) = scan_export_imports_and_mutations(root, source);
    let mut module_replacements = 0;
    let mut cursor = root.walk();
    for node in root.named_children(&mut cursor) {
        if node.kind() == "export_statement" {
            collect_es_export_statement(node, source, &mut result);
        } else if node.kind() == "expression_statement" && !commonjs_shadowed {
            collect_commonjs_assignment(
                node,
                source,
                &mut result,
                &mut module_replacements,
                &mut commonjs_invalidated,
            );
        }
    }
    if commonjs_invalidated || module_replacements > 1 {
        result.retain(|export| export.type_only);
    }
    for export in &mut result {
        if export.module.is_none()
            && export
                .local
                .as_deref()
                .is_some_and(|name| type_imports.contains(name))
        {
            export.type_only = true;
        }
    }
    result
}
