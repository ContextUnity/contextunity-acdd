//! Object literals bound to module-level `const`s, owning the callables they declare.

use crate::ast::syntax::{field, text, Syntax};
use crate::languages::context::FileContext;
use crate::models::{tags::NodeKind, Facts};
use std::collections::HashSet;

/// Whether `object` declares callables that nothing written after them can replace; a later
/// spread, computed key or duplicate key might.
fn owns_callables(object: Syntax<'_>, source: &str) -> bool {
    let mut callables = false;
    let mut keys = HashSet::new();
    for member in object.named_children(&mut object.walk()) {
        let value = member.child_by_field_name("value");
        let key = member
            .child_by_field_name("key")
            .or_else(|| member.child_by_field_name("name"));
        if member.kind() == "spread_element" && callables {
            return false;
        }
        if let Some(key) = key {
            let name = text(key, source).trim_matches(['\'', '"']);
            // A getter and setter pair shares a key without replacing each other.
            let accessor = member
                .child(0)
                .is_some_and(|child| matches!(text(child, source), "get" | "set"));
            if (key.kind() == "computed_property_name" && callables)
                || (!accessor && !keys.insert(name))
            {
                return false;
            }
        }
        callables |= member.kind() == "method_definition"
            || value.is_some_and(|value| {
                matches!(
                    value.kind(),
                    "arrow_function" | "function_expression" | "object"
                )
            });
    }
    callables
}

/// The name under which `object` would own its callables, judged from the literal and its holder
/// alone; [`is_value_namespace`] also accounts for the literals around it.
pub(in super::super) fn namespace_name<'s>(object: Syntax<'_>, source: &'s str) -> Option<&'s str> {
    let holder = object.parent().filter(|node| {
        object.kind() == "object" && node.child_by_field_name("value") == Some(object)
    })?;
    let name = match holder.kind() {
        "pair" => holder.child_by_field_name("key"),
        "variable_declarator" if field(holder.parent()?, source, "kind") == Some("const") => {
            holder.child_by_field_name("name")
        }
        _ => None,
    }?;
    (matches!(name.kind(), "identifier" | "property_identifier") && owns_callables(object, source))
        .then(|| text(name, source))
}

/// Module-level namespaces with their names, for every declarator of a statement.
fn module_namespaces<'s, 't>(root: Syntax<'t>, source: &'s str) -> Vec<(&'s str, Syntax<'t>)> {
    let mut found = Vec::new();
    for statement in root.named_children(&mut root.walk()) {
        let declaration = statement
            .child_by_field_name("declaration")
            .unwrap_or(statement);
        for declarator in declaration.named_children(&mut declaration.walk()) {
            if declarator.kind() == "variable_declarator" {
                push_namespace(declarator, source, &mut found);
            }
        }
    }
    found
}

fn push_namespace<'s, 't>(
    holder: Syntax<'t>,
    source: &'s str,
    found: &mut Vec<(&'s str, Syntax<'t>)>,
) {
    if let Some(object) = holder.child_by_field_name("value") {
        found.extend(namespace_name(object, source).map(|name| (name, object)));
    }
}

/// Records the file's namespaces top-down, so each literal's members are read once.
pub(in super::super) fn collect(root: Syntax<'_>, source: &str, file: &mut FileContext) {
    let mut owned = HashSet::new();
    let mut pending = module_namespaces(root, source);
    while let Some((_, object)) = pending.pop() {
        owned.insert(object.id());
        for member in object.named_children(&mut object.walk()) {
            push_namespace(member, source, &mut pending);
        }
    }
    file.state.typescript_mut().value_namespaces = owned.into();
}

/// Whether [`collect`] accepted `object`; without a prepared file, whether it could.
pub(in super::super) fn is_value_namespace(
    object: Syntax<'_>,
    source: &str,
    file: Option<&FileContext>,
) -> bool {
    match file.and_then(|file| file.state.typescript()) {
        Some(state) => state.value_namespaces.contains(&object.id()),
        None => namespace_name(object, source).is_some(),
    }
}

/// Records `name.member` as a module rebinding for every write that can replace a member of
/// a value namespace, so importers stop treating the namespace as the owner of what it declared.
pub(in super::super) fn record_member_writes(root: Syntax<'_>, source: &str, facts: &mut Facts) {
    let namespaces: HashSet<&str> = module_namespaces(root, source)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    if namespaces.is_empty() {
        return;
    }
    let mut writes = Vec::new();
    crate::ast::walk::walk_in_order(root, false, &mut |node, entering| {
        let target = match node.kind() {
            "assignment_expression" | "augmented_assignment_expression" if entering => {
                node.child_by_field_name("left")
            }
            "unary_expression" if entering && text(node, source).starts_with("delete ") => {
                node.child_by_field_name("argument")
            }
            _ => None,
        };
        let Some(target) =
            target.filter(|t| matches!(t.kind(), "member_expression" | "subscript_expression"))
        else {
            return;
        };
        if let Some(object) = target.child_by_field_name("object") {
            let name = text(object, source);
            if namespaces.contains(name) {
                let member = target
                    .child_by_field_name("property")
                    .map_or("[]", |property| text(property, source));
                writes.push(format!("{name}.{member}"));
            }
        }
    });
    let module = facts.nodes.iter_mut().find(|n| n.kind == NodeKind::Module);
    if let Some(module) = module.filter(|_| !writes.is_empty()) {
        let bindings = module.binding_names().map(str::to_owned).collect();
        writes.extend(module.rebinding_names().map(str::to_owned));
        writes.sort_unstable();
        writes.dedup();
        module.set_bindings(bindings, writes);
    }
}
