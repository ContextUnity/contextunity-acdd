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

fn is_object_freeze_or_seal(call: Syntax<'_>, source: &str) -> bool {
    if call.kind() != "call_expression" {
        return false;
    }
    let Some(func) = call
        .child_by_field_name("function")
        .filter(|f| f.kind() == "member_expression")
    else {
        return false;
    };
    let is_object = func
        .child_by_field_name("object")
        .is_some_and(|o| o.kind() == "identifier" && text(o, source) == "Object");
    let is_freeze_or_seal = func.child_by_field_name("property").is_some_and(|p| {
        p.kind() == "property_identifier" && matches!(text(p, source), "freeze" | "seal")
    });
    is_object && is_freeze_or_seal
}

fn unwrap_object_value<'t>(value: Syntax<'t>, source: &str) -> Option<Syntax<'t>> {
    if value.kind() == "object" {
        return Some(value);
    }
    if !is_object_freeze_or_seal(value, source) {
        return None;
    }
    let args = value.child_by_field_name("arguments")?;
    let mut cursor = args.walk();
    let mut named = args.named_children(&mut cursor);
    let only = named.next()?;
    (named.next().is_none() && only.kind() == "object").then_some(only)
}

fn object_holder<'t>(object: Syntax<'t>, source: &str) -> Option<Syntax<'t>> {
    if object.kind() != "object" {
        return None;
    }
    let parent = object.parent()?;
    if parent.child_by_field_name("value") == Some(object) {
        return Some(parent);
    }
    if parent.kind() == "arguments" && parent.named_child_count() == 1 {
        let call = parent.parent()?;
        if is_object_freeze_or_seal(call, source) {
            let holder = call.parent()?;
            if holder.child_by_field_name("value") == Some(call) {
                return Some(holder);
            }
        }
    }
    None
}

fn is_static_class_field(node: Syntax<'_>, source: &str) -> bool {
    if node.kind() != "public_field_definition" {
        return false;
    }
    let mut cursor = node.walk();
    let is_static = node
        .children(&mut cursor)
        .take_while(|child| child.kind() != "property_identifier")
        .any(|child| text(child, source) == "static");
    is_static
}

/// The name under which `object` would own its callables, judged from the literal and its holder
/// alone; [`is_value_namespace`] also accounts for the literals around it.
pub(in super::super) fn namespace_name<'s>(object: Syntax<'_>, source: &'s str) -> Option<&'s str> {
    let holder = object_holder(object, source)?;
    let name = match holder.kind() {
        "pair" => holder.child_by_field_name("key"),
        "variable_declarator" if field(holder.parent()?, source, "kind") == Some("const") => {
            holder.child_by_field_name("name")
        }
        "public_field_definition" if is_static_class_field(holder, source) => {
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
        if declaration.kind() == "class_declaration" {
            if let Some(body) = declaration.child_by_field_name("body") {
                for member in body.named_children(&mut body.walk()) {
                    if is_static_class_field(member, source) {
                        push_namespace(member, source, &mut found);
                    }
                }
            }
            continue;
        }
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
    if let Some(object) = holder
        .child_by_field_name("value")
        .and_then(|value| unwrap_object_value(value, source))
    {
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
