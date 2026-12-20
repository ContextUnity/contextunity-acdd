//! Test-runner detection: imported and configured runners and callback-style test helpers.

use super::scope_facts::collect_pattern_binding_names;
use crate::ast::bindings::scope_bindings;
use crate::ast::syntax::{field, text, Syntax};
use crate::languages::context::FileContext;
use crate::languages::manifests;
use acdd_core::contracts::facts::TestRole;

fn type_only_import(node: Syntax<'_>) -> bool {
    let mut cursor = node.walk();
    let found = node
        .children(&mut cursor)
        .any(|child| child.kind() == "type");
    found
}
fn walk_import_specifiers<'a>(
    root: Syntax<'a>,
    source: &'a str,
    mut visit: impl FnMut(&'a str, &'a str, &'a str),
) {
    let mut cursor = root.walk();
    for import in root
        .named_children(&mut cursor)
        .filter(|node| node.kind() == "import_statement")
    {
        if type_only_import(import) {
            continue;
        }
        let Some(module) = field(import, source, "source").map(|v| v.trim_matches(['\'', '"']))
        else {
            continue;
        };
        let mut pending = vec![import];
        while let Some(node) = pending.pop() {
            if node.kind() == "import_specifier" {
                if type_only_import(node) {
                    continue;
                }
                let imported = field(node, source, "name").unwrap_or_default();
                let local = field(node, source, "alias").unwrap_or(imported);
                visit(module, imported, local);
                continue;
            }
            let mut cursor = node.walk();
            pending.extend(node.named_children(&mut cursor));
        }
    }
}

pub(super) fn imported_test_runners(root: Syntax<'_>, source: &str, file: &mut FileContext) {
    walk_import_specifiers(root, source, |module, imported, local| {
        if module != "node:test" {
            return;
        }
        match imported {
            "test" | "it" => {
                file.state
                    .typescript_mut()
                    .test_case_imports
                    .insert(local.to_owned());
            }
            "beforeEach" | "before" | "afterEach" | "after" => {
                file.state
                    .typescript_mut()
                    .test_fixture_imports
                    .insert(local.to_owned());
            }
            _ => {}
        }
    });
}

fn block_binds_name(block: Syntax<'_>, source: &str, name: &str) -> bool {
    let mut cursor = block.walk();
    let found = block
        .named_children(&mut cursor)
        .any(|statement| match statement.kind() {
            "lexical_declaration" | "variable_declaration" => {
                let mut declaration_cursor = statement.walk();
                let bound = statement
                    .named_children(&mut declaration_cursor)
                    .filter(|declarator| declarator.kind() == "variable_declarator")
                    .any(|declarator| {
                        declarator
                            .child_by_field_name("name")
                            .is_some_and(|pattern| {
                                let mut bindings = Vec::new();
                                collect_pattern_binding_names(pattern, source, &mut bindings);
                                bindings.iter().any(|binding| binding == name)
                            })
                    });
                bound
            }
            "function_declaration" | "class_declaration" => statement
                .child_by_field_name("name")
                .is_some_and(|binding| text(binding, source).trim() == name),
            _ => false,
        });
    found
}

fn collect_imported_name_counts(
    root: Syntax<'_>,
    source: &str,
) -> std::collections::HashMap<String, usize> {
    let mut imported_names = std::collections::HashMap::<String, usize>::new();
    let mut cursor = root.walk();
    for import in root
        .named_children(&mut cursor)
        .filter(|node| node.kind() == "import_statement")
    {
        let mut pending = vec![import];
        while let Some(node) = pending.pop() {
            if node.kind() == "import_specifier" {
                if let Some(name) =
                    field(node, source, "alias").or_else(|| field(node, source, "name"))
                {
                    *imported_names.entry(name.to_owned()).or_default() += 1;
                }
                continue;
            }
            if node.kind() == "identifier"
                && node.parent().is_some_and(|parent| {
                    matches!(parent.kind(), "import_clause" | "namespace_import")
                })
            {
                *imported_names
                    .entry(text(node, source).to_owned())
                    .or_default() += 1;
            }
            let mut cursor = node.walk();
            pending.extend(node.named_children(&mut cursor));
        }
    }
    imported_names
}

fn is_lexical_for_in(node: Syntax<'_>) -> bool {
    if node.kind() != "for_in_statement" {
        return false;
    }
    let mut cursor = node.walk();
    let found = node
        .children(&mut cursor)
        .any(|child| matches!(child.kind(), "const" | "let"));
    found
}

fn prune_mutated_runner_imports(
    root: Syntax<'_>,
    source: &str,
    test_case_imports: &mut std::collections::HashSet<String>,
    test_fixture_imports: &mut std::collections::HashSet<String>,
) {
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        let is_mutation = matches!(
            node.kind(),
            "assignment_expression"
                | "augmented_assignment_expression"
                | "update_expression"
                | "for_in_statement"
        );
        if is_mutation && !is_lexical_for_in(node) {
            if let Some(target) = node
                .child_by_field_name("left")
                .or_else(|| node.child_by_field_name("argument"))
            {
                let mut names = Vec::new();
                collect_pattern_binding_names(target, source, &mut names);
                for name in names {
                    test_case_imports.remove(&name);
                    test_fixture_imports.remove(&name);
                }
            }
        }
        let mut cursor = node.walk();
        pending.extend(node.named_children(&mut cursor));
    }
}

pub(super) fn configured_test_runners(root: Syntax<'_>, source: &str, file: &mut FileContext) {
    use manifests::syntax::SyntaxOperation;
    walk_import_specifiers(root, source, |module, imported, local| {
        if file.rules.syntax_rules.iter().any(|rule| matches!(&rule.operation,
            SyntaxOperation::TestRunner { modules, members }
                if modules.iter().any(|value| value == module) && members.iter().any(|value| value == imported))) {
            file.state
                .typescript_mut()
                .test_case_imports
                .insert(local.to_owned());
        }
    });
    let ts_state = file.state.typescript_mut();
    if ts_state.test_case_imports.is_empty() && ts_state.test_fixture_imports.is_empty() {
        return;
    }
    let imported_names = collect_imported_name_counts(root, source);
    ts_state
        .test_case_imports
        .retain(|name| imported_names.get(name) == Some(&1));
    ts_state
        .test_fixture_imports
        .retain(|name| imported_names.get(name) == Some(&1));
    prune_mutated_runner_imports(
        root,
        source,
        &mut ts_state.test_case_imports,
        &mut ts_state.test_fixture_imports,
    );
}

fn is_callback_callee_shadowed(call: Syntax<'_>, source: &str, local: &str) -> bool {
    let mut scope = call.parent();
    while let Some(ancestor) = scope {
        if ancestor.kind() == "for_in_statement" {
            if let Some(target) = ancestor.child_by_field_name("left") {
                let mut names = Vec::new();
                collect_pattern_binding_names(target, source, &mut names);
                if names.iter().any(|name| name == local) {
                    return true;
                }
            }
        }
        if (matches!(ancestor.kind(), "statement_block" | "program")
            && block_binds_name(ancestor, source, local))
            || (matches!(
                ancestor.kind(),
                "function_declaration"
                    | "function_expression"
                    | "arrow_function"
                    | "method_definition"
            ) && scope_bindings(
                ancestor,
                source,
                Some(super::grammar::ts_syntax_for_language(&ancestor.language())),
            )
            .all
            .iter()
            .any(|binding| binding == local))
        {
            return true;
        }
        scope = ancestor.parent();
    }
    false
}

fn resolve_callback_call_role(
    arguments_node: Syntax<'_>,
    callback: Syntax<'_>,
    source: &str,
    file: &FileContext,
) -> Option<TestRole> {
    let ts_state = file.state.typescript()?;
    let call = arguments_node
        .parent()
        .filter(|candidate| candidate.kind() == "call_expression")?;
    let callee = call
        .child_by_field_name("function")
        .filter(|candidate| candidate.kind() == "identifier")?;
    let local = text(callee, source).trim();
    if ts_state.test_case_imports.contains(local) {
        let mut cursor = arguments_node.walk();
        let arguments: Vec<_> = arguments_node.named_children(&mut cursor).collect();
        if arguments.len() != 2
            || arguments[0].kind() != "string"
            || arguments[1].id() != callback.id()
        {
            return None;
        }
    }
    if is_callback_callee_shadowed(call, source, local) {
        return None;
    }
    if ts_state.test_case_imports.contains(local) {
        return Some(TestRole::TestCase);
    }
    if ts_state.test_fixture_imports.contains(local) {
        return Some(TestRole::TestFixture);
    }
    None
}

pub(super) fn callback_runner(
    node: Syntax<'_>,
    source: &str,
    file: &FileContext,
) -> Option<TestRole> {
    let ts_state = file.state.typescript()?;
    if ts_state.test_case_imports.is_empty() && ts_state.test_fixture_imports.is_empty() {
        return None;
    }
    let mut current = node;
    while let Some(parent) = current.parent() {
        if parent.kind() == "arguments" {
            return resolve_callback_call_role(parent, current, source, file);
        }
        if current.id() != node.id()
            && matches!(
                current.kind(),
                "function_declaration" | "function_expression" | "arrow_function"
            )
        {
            return None;
        }
        current = parent;
    }
    None
}
