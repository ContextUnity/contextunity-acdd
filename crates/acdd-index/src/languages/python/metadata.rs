//! Python symbol metadata: signatures, receivers, decorators, overloads, and stub detection.

use crate::ast::syntax::{field, text, Syntax};
use crate::languages::context::FileContext;
use crate::languages::types::{PythonFileState, SymbolMetadata};
use std::collections::HashMap;

pub(super) fn metadata_from_ancestors(
    node: Syntax<'_>,
    node_kind: &str,
    ancestors: Option<&[Syntax<'_>]>,
    source: &str,
    name: &str,
    file: &FileContext,
) -> SymbolMetadata {
    let (decorated_parent, class_owner, is_conditional, in_module_scope) = match ancestors {
        Some(ancestors) => collect_python_ancestor_info(ancestors.iter().rev().copied()),
        None => collect_python_ancestor_info(std::iter::successors(node.parent(), |n| n.parent())),
    };
    let decorators = decorated_parent
        .map(|p| {
            let mut c = p.walk();
            p.named_children(&mut c)
                .filter(|n| n.kind() == "decorator")
                .map(|n| text(n, source).to_owned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let (mut param_types, mut params) = (std::collections::BTreeMap::new(), Vec::new());
    if let Some(parameters) = node.child_by_field_name("parameters") {
        let mut cursor = parameters.walk();
        for parameter in parameters.named_children(&mut cursor) {
            let direct = parameter
                .child_by_field_name("name")
                .or_else(|| parameter.named_child(0))
                .unwrap_or(parameter);
            let pname = match direct.kind() {
                "list_splat_pattern" | "dictionary_splat_pattern" => direct.named_child(0),
                _ => Some(direct),
            };
            let Some(pname) = pname.filter(|n| n.kind() == "identifier") else {
                continue;
            };
            params.push(text(pname, source).to_owned());
            let Some(annotation) = field(parameter, source, "type") else {
                continue;
            };
            if direct.kind() == "identifier" {
                let annotation = annotation.trim();
                let annotation = annotation
                    .strip_prefix('\'')
                    .and_then(|value| value.strip_suffix('\''))
                    .or_else(|| {
                        annotation
                            .strip_prefix('"')
                            .and_then(|value| value.strip_suffix('"'))
                    })
                    .unwrap_or(annotation);
                param_types.insert(text(pname, source).to_owned(), annotation.to_owned());
            }
        }
    }
    let is_instance_method = class_owner.is_some()
        && !decorators
            .iter()
            .any(|decorator| is_static_decorator(decorator));
    let receiver_name = params
        .first()
        .filter(|name| is_instance_method && matches!(name.as_str(), "self" | "cls"))
        .cloned();
    if receiver_name.is_some() {
        params.remove(0);
    }
    let receiver_type = class_owner
        .and_then(|owner| field(owner, source, "name"))
        .map(str::to_owned);
    let is_method = class_owner.is_some().then_some(true);
    let is_static = class_owner.is_some().then_some(receiver_name.is_none());
    let is_overload = decorators.iter().any(|decorator| {
        let d = decorator.trim_start_matches('@').trim();
        let name = d.split('(').next().unwrap_or(d).trim();
        name == "overload"
            || name == "typing.overload"
            || name == "typing_extensions.overload"
            || name.ends_with(".overload")
    });
    let is_stub = is_overload
        || file
            .state
            .python()
            .is_some_and(|state| is_inside_type_checking(node, ancestors, source, state))
        || (node_kind == "function_definition" && is_python_stub_body(node, source));
    SymbolMetadata {
        receiver_name,
        decorators,
        bases: field(node, source, "superclasses").map(str::to_owned),
        receiver_type,
        is_method,
        is_static,
        params,
        param_types,
        is_async: text(node, source).trim_start().starts_with("async "),
        is_overload,
        is_stub,
        is_conditional,
        is_public: Some(in_module_scope && !name.starts_with('_')),
        ..Default::default()
    }
}

fn is_static_decorator(decorator: &str) -> bool {
    let decorator = decorator
        .trim()
        .strip_prefix('@')
        .unwrap_or(decorator.trim());
    decorator
        .split('(')
        .next()
        .unwrap_or_default()
        .trim()
        .rsplit('.')
        .next()
        == Some("staticmethod")
}

pub(super) fn is_inside_type_checking(
    node: Syntax<'_>,
    ancestors: Option<&[Syntax<'_>]>,
    source: &str,
    state: &PythonFileState,
) -> bool {
    if !state.has_type_checking {
        return false;
    }
    let check_parent = |parent: Syntax<'_>, curr_id: usize| -> Option<bool> {
        let pkind = parent.kind();
        if pkind == "function_definition" || pkind == "class_definition" {
            return Some(false);
        }
        if pkind == "if_statement"
            && parent
                .child_by_field_name("consequence")
                .is_some_and(|cons| cons.id() == curr_id)
        {
            if let Some(cond) = parent.child_by_field_name("condition") {
                let cond_text = text(cond, source).trim();
                let clean = cond_text.split('(').next().unwrap_or(cond_text).trim();
                if clean == "TYPE_CHECKING"
                    || clean == "typing.TYPE_CHECKING"
                    || clean == "typing_extensions.TYPE_CHECKING"
                    || clean.ends_with(".TYPE_CHECKING")
                    || is_type_checking_alias(
                        &state.type_checking_aliases,
                        parent.start_byte(),
                        clean,
                    )
                {
                    return Some(true);
                }
            }
        }
        None
    };
    if let Some(ancestors) = ancestors {
        let mut curr_id = node.id();
        for &parent in ancestors.iter().rev() {
            if let Some(result) = check_parent(parent, curr_id) {
                return result;
            }
            curr_id = parent.id();
        }
        return false;
    }
    let mut curr = node;
    while let Some(parent) = curr.parent() {
        if let Some(result) = check_parent(parent, curr.id()) {
            return result;
        }
        curr = parent;
    }
    false
}

/// `from typing import TYPE_CHECKING as TC` proves `if TC:` until that name is rebound.
fn is_type_checking_alias(
    aliases: &HashMap<String, Vec<(usize, bool)>>,
    position: usize,
    name: &str,
) -> bool {
    if name.is_empty() || name.contains('.') {
        return false;
    }
    let Some(events) = aliases.get(name) else {
        return false;
    };
    let prior = events.partition_point(|(event_position, _)| *event_position < position);
    prior > 0 && events[prior - 1].1
}

fn is_python_stub_body(node: Syntax<'_>, source: &str) -> bool {
    let Some(body) = node.child_by_field_name("body") else {
        return false;
    };
    let mut cursor = body.walk();
    let mut saw_non_comment = false;
    for child in body.named_children(&mut cursor) {
        let ckind = child.kind();
        if ckind == "comment" {
            continue;
        }
        let first = !saw_non_comment;
        saw_non_comment = true;
        if first
            && ckind == "expression_statement"
            && child.named_child(0).is_some_and(|n| n.kind() == "string")
        {
            continue;
        }
        if ckind == "pass_statement" {
            continue;
        }
        if ckind == "expression_statement" {
            let t = text(child, source).trim();
            if t == "..."
                || t == "Ellipsis"
                || child
                    .named_child(0)
                    .is_some_and(|inner| inner.kind() == "ellipsis")
            {
                continue;
            }
        }
        return false;
    }
    true
}

pub(super) fn collect_python_ancestor_info<'a>(
    parents: impl Iterator<Item = Syntax<'a>>,
) -> (Option<Syntax<'a>>, Option<Syntax<'a>>, bool, bool) {
    let mut decorated_parent = None;
    let mut class_owner = None;
    let mut conditional = false;
    let mut is_conditional_member = false;
    let mut in_module_scope = false;
    let mut stage = 0u8;
    for (idx, parent) in parents.enumerate() {
        let pkind = parent.kind();
        if idx == 0 && pkind == "decorated_definition" {
            decorated_parent = Some(parent);
            continue;
        }
        if stage == 0 {
            stage = if pkind == "block" { 1 } else { 2 };
        } else if stage == 1 {
            if pkind == "class_definition" {
                class_owner = Some(parent);
            }
            stage = 2;
        }
        match pkind {
            "class_definition" => {
                is_conditional_member = conditional;
                break;
            }
            "function_definition" | "lambda" => break,
            "module" => {
                in_module_scope = true;
                break;
            }
            "if_statement" | "elif_clause" | "else_clause" | "for_statement"
            | "while_statement" | "try_statement" | "except_clause" | "finally_clause"
            | "with_statement" | "match_statement" | "case_clause" => {
                conditional = true;
            }
            _ => {}
        }
    }
    (
        decorated_parent,
        class_owner,
        is_conditional_member,
        in_module_scope,
    )
}
