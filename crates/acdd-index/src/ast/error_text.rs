//! Error-binding tracking and rendered-error receiver detection driven by a profile's compiled error-text
//! declarations. An error is recognized only through a declared binding form of the same callable, by name.

use super::syntax::{first_operand, text};
use crate::languages::types::{
    CompiledErrorText, CompiledStringTests, CompiledSyntaxGrammar, StringRole,
};
use std::collections::BTreeSet;
use tree_sitter::Node as Syntax;

/// Adds the name `node` binds to `names` when it is a declared error-binding form.
pub(super) fn observe_binding(
    errors: &CompiledErrorText,
    node: Syntax<'_>,
    source: &str,
    names: &mut BTreeSet<String>,
) {
    for binding in errors.bindings.iter().filter(|b| b.kind == node.kind_id()) {
        let in_parent = binding
            .parent
            .is_none_or(|kind| node.parent().is_some_and(|up| up.kind_id() == kind));
        let tagged = binding.tag.is_none_or(|(field, tag)| {
            node.child_by_field_id(field)
                .is_some_and(|value| text(value, source) == tag)
        });
        if !(in_parent && tagged) {
            continue;
        }
        let children = std::iter::successors(node.child(0), |child| child.next_sibling());
        let mut after = false;
        for child in children.filter(|child| !child.is_extra()) {
            if after && child.kind_id() == binding.name {
                names.insert(text(child, source).to_owned());
            }
            after = child.kind_id() == binding.after;
        }
    }
}

/// `node` without the declared transparent grouping around it.
fn ungroup<'t>(groups: &[u16], mut node: Syntax<'t>) -> Syntax<'t> {
    while let Some(inner) = first_operand(node).filter(|_| groups.contains(&node.kind_id())) {
        node = inner;
    }
    node
}

/// The bare name `receiver`, seen through grouping, renders as text through a declared conversion.
pub(super) fn rendered_name<'s>(
    (grammar, tests, errors): (
        &CompiledSyntaxGrammar,
        &CompiledStringTests,
        &CompiledErrorText,
    ),
    receiver: Syntax<'_>,
    source: &'s str,
) -> Option<&'s str> {
    let declared = |name: Option<Syntax<'_>>, list: &[&str]| {
        name.is_some_and(|name| list.contains(&text(name, source)))
    };
    let bare = |operand: Option<Syntax<'_>>| {
        operand
            .map(|operand| ungroup(&errors.groups, operand))
            .filter(|name| name.kind_id() == errors.name)
            .map(|name| text(name, source))
    };
    let converts = |member: Syntax<'_>, list: &[&str]| {
        bare(first_operand(member))
            .filter(|_| declared(member.child_by_field_id(tests.member_name), list))
    };
    let (spec, receiver) = (errors.spec, ungroup(&errors.groups, receiver));
    let is_member =
        |node: Syntax<'_>| grammar.string_role(node.kind_id()) == Some(StringRole::Member);
    if is_member(receiver) {
        return converts(receiver, spec.properties);
    }
    let call = grammar.string_role(receiver.kind_id()) == Some(StringRole::Call);
    let callee = receiver.child_by_field_id(tests.callee).filter(|_| call)?;
    if is_member(callee) {
        converts(callee, spec.methods)
    } else {
        bare(Some(callee))
            .filter(|_| declared(Some(callee), spec.functions))
            .and(bare(
                receiver
                    .child_by_field_id(tests.args)
                    .and_then(first_operand),
            ))
    }
}
