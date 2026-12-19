//! Structural validity limits for value-flow facts and type expressions.

use super::types::SemanticLimits;
use crate::models::Node;
use crate::semantic::types::{
    model::{ValueExpr, ValueFlowFacts},
    primitives::TypeExpr,
};

fn valid_immutable_initializers(facts: &ValueFlowFacts) -> bool {
    if facts.immutable_initializers.is_empty() {
        return true;
    }
    if facts
        .immutable_initializers
        .windows(2)
        .any(|pair| pair[0] >= pair[1])
    {
        return false;
    }
    let mut next = 0;
    for binding in &facts.bindings {
        let Some(&position) = facts.immutable_initializers.get(next) else {
            break;
        };
        if binding.position > position {
            return false;
        }
        if binding.position == position {
            if binding.conditional || matches!(&binding.value, ValueExpr::Unknown) {
                return false;
            }
            next += 1;
        }
    }
    next == facts.immutable_initializers.len()
}

fn valid_facts(facts: &ValueFlowFacts, limits: SemanticLimits) -> bool {
    let text = |name: &str| !name.is_empty() && name.len() <= limits.name_bytes;
    valid_immutable_initializers(facts)
        && facts
            .bindings
            .len()
            .saturating_add(facts.branch_joins.len())
            .saturating_add(facts.fields.len())
            .saturating_add(facts.collection_elements().count())
            .saturating_add(facts.vue_slots().count())
            <= limits.facts_per_scope
        && facts.collection_elements().all(|fact| {
            text(&fact.name) && fact.position.line > 0 && valid_type(&fact.element_type, limits, 0)
        })
        && facts.vue_slots().all(|fact| {
            text(&fact.slot)
                && text(&fact.binding)
                && fact.position.line > 0
                && valid_type(&fact.type_expr, limits, 0)
        })
        && facts.bindings.iter().all(|fact| {
            text(&fact.name) && fact.position.line > 0 && valid_value(&fact.value, limits, 0)
        })
        && facts.branch_joins.len() <= limits.facts_per_scope
        && facts.branch_joins.iter().all(|fact| {
            text(&fact.name) && fact.position.line > 0 && valid_value(&fact.value, limits, 0)
        })
        && facts.fields.iter().all(|fact| {
            text(&fact.name) && fact.position.line > 0 && valid_value(&fact.value, limits, 0)
        })
        && facts
            .return_type
            .as_ref()
            .is_none_or(|ty| valid_type(ty, limits, 0))
        && facts
            .alias_type
            .as_ref()
            .is_none_or(|ty| valid_type(ty, limits, 0))
        && facts.return_value.as_ref().is_none_or(|returned| {
            valid_value(returned, limits, 0)
                && facts
                    .return_position
                    .is_some_and(|position| position.line > 0)
        })
}

pub(super) fn valid_value(expr: &ValueExpr, limits: SemanticLimits, depth: usize) -> bool {
    if depth >= 8 {
        return false;
    }
    let text = |name: &str| !name.is_empty() && name.len() <= limits.name_bytes;
    match expr {
        ValueExpr::Alias { name } => text(name),
        ValueExpr::Annotated { type_expr } => valid_type(type_expr, limits, 0),
        ValueExpr::Unknown | ValueExpr::RustClosure => true,
        ValueExpr::Construct { callee } => text(callee),
        ValueExpr::Call { callee, site } => {
            text(callee)
                && expr.valid_call_sites(depth)
                && site
                    .as_ref()
                    .and_then(|site| site.receiver.as_deref())
                    .is_none_or(|receiver| valid_value(receiver, limits, depth + 1))
        }
        ValueExpr::Await { value: inner } | ValueExpr::RustProject { value: inner, .. } => {
            valid_value(inner, limits, depth + 1)
        }
        ValueExpr::LoopElement { iterable, body_end } => text(iterable) && body_end.line > 0,
        ValueExpr::Scoped {
            value: inner,
            body_end,
        } => body_end.line > 0 && valid_value(inner, limits, depth + 1),
        ValueExpr::BranchJoin { alternatives } => {
            !alternatives.is_empty()
                && alternatives.len() <= limits.facts_per_scope
                && alternatives
                    .iter()
                    .all(|alternative| valid_value(alternative, limits, depth + 1))
        }
        ValueExpr::Field { receiver, member } => text(receiver) && text(member),
        ValueExpr::Project {
            value: inner,
            member,
        }
        | ValueExpr::RustField {
            value: inner,
            member,
        } => text(member) && valid_value(inner, limits, depth + 1),
        ValueExpr::CallbackParam { callee, .. } => valid_value(callee, limits, depth + 1),
        ValueExpr::Object { members, .. } => {
            members.len() <= limits.facts_per_scope
                && members.iter().all(|member| {
                    text(&member.name)
                        && text(member.declaration_name())
                        && member.position.line > 0
                })
        }
    }
}

pub(crate) fn valid_scope(node: &Node, facts: &ValueFlowFacts, limits: SemanticLimits) -> bool {
    if !valid_facts(facts, limits) {
        return false;
    }
    if facts.vue_slots().next().is_some()
        && (node.kind != crate::models::tags::NodeKind::Module
            || !facts.component_macros().any(|fact| {
                fact.role == crate::semantic::types::framework_facts::ComponentMacroRole::Slots
            }))
    {
        return false;
    }
    if matches!(
        node.kind.as_str(),
        "function" | "method" | "lambda" | "template_scope"
    ) && (node.binding_count() > limits.facts_per_scope
        || node
            .binding_names()
            .any(|name| name.len() > limits.name_bytes))
    {
        return false;
    }
    node.parameter_count()
        .saturating_add(crate::typed_facts::scope_fact_count(facts))
        <= limits.facts_per_scope
        && node
            .parameter_types()
            .all(|(name, _)| name.len() <= limits.name_bytes)
}

pub(super) fn valid_type(expression: &TypeExpr, limits: SemanticLimits, depth: usize) -> bool {
    if depth >= limits.alias_depth {
        return false;
    }
    let name = |name: &str| !name.is_empty() && name.len() <= limits.name_bytes;
    match expression {
        TypeExpr::Named { name: text } => name(text),
        TypeExpr::Applied { base, args } => {
            name(base)
                && args.len() <= limits.facts_per_scope
                && args.iter().all(|arg| valid_type(arg, limits, depth + 1))
        }
        TypeExpr::RustRange { item } | TypeExpr::RustArray { item } => {
            valid_type(item, limits, depth + 1)
        }
        TypeExpr::RustCallArguments { args } => {
            args.len() <= limits.facts_per_scope
                && args.iter().all(|arg| valid_type(arg, limits, depth + 1))
        }
        TypeExpr::Path { segments, args, .. } => {
            segments.iter().all(|segment| name(segment))
                && args.len() <= limits.facts_per_scope
                && args.iter().all(|arg| valid_type(arg, limits, depth + 1))
        }
        TypeExpr::Unknown => true,
    }
}
