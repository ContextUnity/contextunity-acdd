//! Bounds and validity checks that typed fact ingress enforces on deserialized value-flow facts.

use super::framework_facts::{
    EndpointRequestFact, ExtractionRuleOrigin, FactoryResultFact, NamedBindingFact,
    NamedBindingRole, NamedDefinitionUncertainty, SymbolAttachmentFact, SymbolOperand,
};
use super::model::{scope_fact_count, CallableSignature, ValueExpr, ValueFlowFacts};
use super::primitives::{ObjectMember, ProjectionFact, SourcePosition, StaticString};
use crate::semantic::builtins::DEFAULT_FACTS_PER_SCOPE;
use serde::Deserialize;

impl ValueExpr {
    /// Whether the value stays within the nesting depth and name sizes extracted values must respect.
    pub(crate) fn within_nesting_bound(&self, depth: usize) -> bool {
        if depth >= 8 {
            return false;
        }
        match self {
            ValueExpr::Alias { name } | ValueExpr::Construct { callee: name } => {
                !name.is_empty() && name.len() <= 4_096
            }
            ValueExpr::Field { receiver, member } => {
                !receiver.is_empty()
                    && receiver.len() <= 4_096
                    && !member.is_empty()
                    && member.len() <= 4_096
            }
            ValueExpr::Call { callee, site } => {
                !callee.is_empty()
                    && callee.len() <= 4_096
                    && self.valid_call_sites(depth)
                    && site
                        .as_ref()
                        .and_then(|s| s.receiver.as_deref())
                        .is_none_or(|receiver| receiver.within_nesting_bound(depth + 1))
            }
            ValueExpr::Await { value: inner } | ValueExpr::RustProject { value: inner, .. } => {
                inner.within_nesting_bound(depth + 1)
            }
            ValueExpr::Scoped {
                value: inner,
                body_end,
            } => body_end.line > 0 && inner.within_nesting_bound(depth + 1),
            ValueExpr::Project {
                value: inner,
                member,
            }
            | ValueExpr::RustField {
                value: inner,
                member,
            } => {
                !member.is_empty() && member.len() <= 4_096 && inner.within_nesting_bound(depth + 1)
            }
            ValueExpr::BranchJoin { alternatives } => {
                !alternatives.is_empty()
                    && alternatives
                        .iter()
                        .all(|alt| alt.within_nesting_bound(depth + 1))
            }
            _ => true,
        }
    }
}

/// Strict typed-reference ingress, shared with canonical full facts.
pub(crate) fn deserialize_typed_call<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<ValueExpr, D::Error> {
    let value = ValueExpr::deserialize(deserializer)?;
    if !matches!(value, ValueExpr::Call { .. }) || !value.valid_call_sites(0) {
        return Err(serde::de::Error::custom(
            "typed call hint requires bounded call",
        ));
    }
    Ok(value)
}

fn projection_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.bytes().enumerate().all(|(index, byte)| {
            byte.is_ascii_alphabetic()
                || matches!(byte, b'_' | b'$')
                || (index > 0 && byte.is_ascii_digit())
        })
}
fn projection_origin(origin: &ExtractionRuleOrigin, position: SourcePosition) -> bool {
    !origin.pack.is_empty() && !origin.rule.is_empty() && position.line > 0
}
fn projection_operand(value: &SymbolOperand) -> bool {
    match value {
        SymbolOperand::Node { id } => !id.is_empty(),
        SymbolOperand::Name { expression } => {
            !expression.is_empty() && !expression.chars().any(char::is_control)
        }
        SymbolOperand::Unknown => true,
    }
}
impl ProjectionFact for ObjectMember {
    fn valid(&self) -> bool {
        projection_identifier(&self.name)
            && projection_identifier(self.declaration_name())
            && self.position.line > 0
    }
}
impl ProjectionFact for SymbolAttachmentFact {
    fn valid(&self) -> bool {
        projection_origin(&self.origin, self.position)
            && projection_operand(&self.source)
            && projection_operand(&self.target)
    }
}
impl ProjectionFact for FactoryResultFact {
    fn valid(&self) -> bool {
        let mut names = std::collections::HashSet::new();
        projection_origin(&self.origin, self.position)
            && projection_identifier(&self.binding)
            && self.configured_module.as_ref().is_none_or(|module| {
                !module.is_empty()
                    && module.len() <= 256
                    && !module.chars().any(char::is_whitespace)
            })
            && self.members.len() <= 128
            && self
                .members
                .iter()
                .all(|member| member.valid() && names.insert(&member.name))
    }
}
impl ProjectionFact for NamedBindingFact {
    fn valid(&self) -> bool {
        projection_origin(&self.origin, self.position)
            && projection_identifier(&self.domain)
            && match &self.role {
                NamedBindingRole::Definition { target, .. } => projection_operand(target),
                NamedBindingRole::RegistryDefinition { receiver, target } => {
                    projection_operand(receiver) && projection_operand(target)
                }
                NamedBindingRole::Reference => true,
            }
    }
}
impl ProjectionFact for EndpointRequestFact {
    fn valid(&self) -> bool {
        projection_origin(&self.origin, self.position)
            && match &self.method {
                StaticString::Literal { value } => matches!(
                    value.as_str(),
                    "GET"
                        | "POST"
                        | "PUT"
                        | "PATCH"
                        | "DELETE"
                        | "HEAD"
                        | "OPTIONS"
                        | "TRACE"
                        | "CONNECT"
                ),
                StaticString::Unknown => true,
            }
    }
}

impl NamedDefinitionUncertainty {
    pub fn valid(&self) -> bool {
        projection_identifier(&self.domain)
            && [&self.origin.pack, &self.origin.rule]
                .into_iter()
                .all(|s| !s.is_empty() && s.len() <= 4096 && !s.chars().any(char::is_control))
            && match &self.key {
                StaticString::Unknown => true,
                StaticString::Literal { value } => {
                    !value.is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
                }
            }
    }
}

impl ValueFlowFacts {
    pub fn valid_for_cache(&self) -> bool {
        if scope_fact_count(self) > DEFAULT_FACTS_PER_SCOPE {
            return false;
        }
        let values_are_valid = self
            .bindings
            .iter()
            .map(|fact| &fact.value)
            .chain(self.fields.iter().map(|fact| &fact.value))
            .chain(self.branch_joins.iter().map(|fact| &fact.value))
            .chain(self.return_value.iter())
            .all(|value| value.valid_call_sites(0));
        if !values_are_valid {
            return false;
        }
        self.framework.as_deref().is_none_or(|framework| {
            !framework.fact_limit_exceeded
                && framework.symbol_attachments().count() <= 128
                && framework.factory_results().count() <= 128
                && framework.named_bindings().count() <= 128
                && framework.endpoint_requests().count() <= 128
                && framework.symbol_attachments().all(ProjectionFact::valid)
                && framework.factory_results().all(ProjectionFact::valid)
                && framework.named_bindings().all(ProjectionFact::valid)
                && framework.endpoint_requests().all(ProjectionFact::valid)
                && framework
                    .callable_signature
                    .as_ref()
                    .is_none_or(CallableSignature::valid)
                && framework
                    .factory_results()
                    .all(|fact| fact.members.len() <= 128)
        })
    }
}
