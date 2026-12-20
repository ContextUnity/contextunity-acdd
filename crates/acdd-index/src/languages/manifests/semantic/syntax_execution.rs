use crate::languages::manifests::projections::{Api, Slot};
use crate::semantic::types::{
    framework_facts::{
        ExtractionRuleOrigin, FactoryResultFact, NamedBindingFact, NamedBindingRole,
        NamedTargetKind, SymbolOperand, TemplateContextFact,
    },
    model::ValueFlowFacts,
    primitives::{ObjectMember, SourcePosition, StaticString},
};
use anyhow::Result;
pub(crate) enum ProjectionPayload {
    Factory {
        binding: String,
        members: Vec<ObjectMember>,
    },
    Named {
        key: StaticString,
        target: Option<(SourcePosition, Option<String>)>,
    },
}

pub(crate) fn syntax_rule_api(
    rule: &crate::languages::manifests::syntax::SyntaxRule,
) -> Option<Result<&Api, &str>> {
    use crate::languages::manifests::{projections::NamedBindingForm, syntax::SyntaxOperation};
    match &rule.operation {
        SyntaxOperation::FactoryMembers { callee, .. }
        | SyntaxOperation::NamedBinding {
            binding:
                NamedBindingForm::CallDefinition { callee, .. }
                | NamedBindingForm::CallReference { callee, .. },
            ..
        } => Some(Ok(callee)),
        SyntaxOperation::NamedBinding {
            binding: NamedBindingForm::MemberReference { root },
            ..
        } => Some(Err(root)),
        _ => None,
    }
}

pub(crate) fn bind_receiver_type(
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    position: SourcePosition,
    payload: ProjectionPayload,
    facts: &crate::models::Facts,
    flow: &mut ValueFlowFacts,
) {
    use crate::languages::manifests::syntax::SyntaxOperation;
    match (&rule.operation, payload) {
        (
            SyntaxOperation::FactoryMembers {
                configured_module, ..
            },
            ProjectionPayload::Factory { binding, members },
        ) => flow.push(FactoryResultFact {
            origin: ExtractionRuleOrigin::new(&rule.pack, rule.id.as_str()),
            position,
            binding,
            configured_module: configured_module.clone(),
            members,
        }),
        (
            SyntaxOperation::NamedBinding { domain, binding },
            ProjectionPayload::Named { key, target },
        ) => flow.push(emit_named_binding(
            NamedBindingRequest {
                rule,
                position,
                domain,
                binding,
                key,
                target,
            },
            facts,
        )),
        _ => {}
    }
}

struct NamedBindingRequest<'a> {
    rule: &'a crate::languages::manifests::syntax::SyntaxRule,
    position: SourcePosition,
    domain: &'a str,
    binding: &'a crate::languages::manifests::projections::NamedBindingForm,
    key: StaticString,
    target: Option<(SourcePosition, Option<String>)>,
}

fn emit_named_binding(
    req: NamedBindingRequest<'_>,
    facts: &crate::models::Facts,
) -> NamedBindingFact {
    let role = if let crate::languages::manifests::projections::NamedBindingForm::CallDefinition {
        target_kind,
        ..
    } = req.binding
    {
        let kind = match target_kind {
            crate::languages::manifests::projections::DefinitionKind::Object => {
                NamedTargetKind::Object
            }
            crate::languages::manifests::projections::DefinitionKind::Callable => {
                NamedTargetKind::Callable
            }
        };
        let operand = req
            .target
            .map_or(SymbolOperand::Unknown, |(position, name)| {
                if let Some(expression) = name {
                    return SymbolOperand::Name { expression };
                }
                let mut nodes = facts.nodes.iter().filter(|node| {
                    node.line == position.line
                        && node
                            .detail_entry(crate::models::details::NodeDetailKey::COLUMN)
                            .as_u64()
                            .unwrap_or(0)
                            == position.column as u64
                        && match kind {
                            NamedTargetKind::Object => {
                                node.kind == crate::models::tags::NodeKind::Object
                            }
                            NamedTargetKind::Callable => {
                                matches!(node.kind.as_str(), "function" | "method")
                            }
                            NamedTargetKind::ListenerScope => false,
                        }
                });
                let Some(node) = nodes.next() else {
                    return SymbolOperand::Unknown;
                };
                if nodes.next().is_some() {
                    SymbolOperand::Unknown
                } else {
                    SymbolOperand::Node {
                        id: node.id.clone(),
                    }
                }
            });
        NamedBindingRole::Definition {
            target: operand,
            target_kind: kind,
        }
    } else {
        NamedBindingRole::Reference
    };
    NamedBindingFact {
        origin: ExtractionRuleOrigin::new(&req.rule.pack, req.rule.id.as_str()),
        position: req.position,
        domain: req.domain.to_owned(),
        key: req.key,
        role,
    }
}

pub(crate) struct SyntaxRuleInput<'a> {
    pub(crate) rule: &'a crate::languages::manifests::syntax::SyntaxRule,
    pub(crate) is_call: bool,
    pub(crate) callee: &'a str,
    pub(crate) offset: usize,
}

type FactoryMembersResolver<'a> =
    &'a dyn Fn(usize, &str, &str) -> Option<(String, Vec<ObjectMember>, Vec<ObjectMember>)>;
type SlotTargetResolver<'a> = &'a dyn Fn(&Slot) -> Option<(SourcePosition, Option<String>)>;

pub(crate) struct SyntaxRuleResolvers<'a> {
    pub(crate) api_shape: &'a dyn Fn(&Api, &str) -> bool,
    pub(crate) outermost_member: &'a dyn Fn() -> bool,
    pub(crate) factory: FactoryMembersResolver<'a>,
    pub(crate) setup: &'a dyn Fn(usize) -> Option<(String, Vec<ObjectMember>)>,
    pub(crate) argument: SlotTargetResolver<'a>,
    pub(crate) literal: &'a dyn Fn(&Slot) -> Option<StaticString>,
}

pub(crate) fn prepare_syntax_rule(
    input: SyntaxRuleInput<'_>,
    resolvers: &SyntaxRuleResolvers<'_>,
) -> Option<ProjectionPayload> {
    use crate::languages::manifests::{projections::NamedBindingForm, syntax::SyntaxOperation};
    match &input.rule.operation {
        SyntaxOperation::FactoryMembers {
            callee: api,
            argument,
            state_member,
            actions_member,
            shape,
            ..
        } if input.is_call && (resolvers.api_shape)(api, input.callee) => {
            let (binding, mut members) =
                if *shape == crate::languages::manifests::syntax::FactoryShape::SetupReturn {
                    (resolvers.setup)(*argument)?
                } else {
                    let (binding, mut members, methods) =
                        (resolvers.factory)(*argument, state_member, actions_member)?;
                    if members.len() + methods.len() > 128
                        || methods
                            .iter()
                            .any(|method| members.iter().any(|field| field.name == method.name))
                    {
                        return None;
                    }
                    members.extend(methods);
                    (binding, members)
                };
            for member in &mut members {
                member.position.line += input.offset;
            }
            Some(ProjectionPayload::Factory { binding, members })
        }
        SyntaxOperation::NamedBinding {
            binding:
                NamedBindingForm::CallDefinition {
                    callee: api,
                    key,
                    target,
                    ..
                },
            ..
        } if input.is_call && (resolvers.api_shape)(api, input.callee) => {
            Some(ProjectionPayload::Named {
                key: (resolvers.literal)(key)?,
                target: (resolvers.argument)(target),
            })
        }
        SyntaxOperation::NamedBinding {
            binding:
                NamedBindingForm::CallReference {
                    callee: api, key, ..
                },
            ..
        } if input.is_call && (resolvers.api_shape)(api, input.callee) => {
            Some(ProjectionPayload::Named {
                key: (resolvers.literal)(key)?,
                target: None,
            })
        }
        SyntaxOperation::NamedBinding {
            binding: NamedBindingForm::MemberReference { root },
            ..
        } if input.callee.split('.').count() >= 2
            && input.callee.split('.').next() == Some(root)
            && (resolvers.outermost_member)() =>
        {
            Some(ProjectionPayload::Named {
                key: StaticString::Literal {
                    value: input
                        .callee
                        .split('.')
                        .nth(1)
                        .expect("member path")
                        .to_owned(),
                },
                target: None,
            })
        }
        _ => None,
    }
}

pub(crate) fn execute_reference_rule<'rules>(
    rule: &'rules crate::languages::manifests::syntax::SyntaxRule,
    position: SourcePosition,
    facts: &crate::models::Facts,
    api: impl Fn(&'rules Api) -> bool,
    key: impl Fn(&Slot) -> Result<Option<StaticString>, ()>,
) -> Option<NamedBindingFact> {
    let crate::languages::manifests::syntax::SyntaxOperation::NamedBinding {
        domain,
        binding:
            binding @ crate::languages::manifests::projections::NamedBindingForm::CallReference {
                callee,
                key: selected,
                ..
            },
    } = &rule.operation
    else {
        return None;
    };
    if !api(callee) {
        return None;
    }
    let key = match key(selected) {
        Ok(None) => return None,
        Ok(Some(value)) => value,
        Err(()) => StaticString::Unknown,
    };
    Some(emit_named_binding(
        NamedBindingRequest {
            rule,
            position,
            domain,
            binding,
            key,
            target: None,
        },
        facts,
    ))
}

pub(crate) struct ContextKeyRequest<'a> {
    pub(crate) rules: &'a [crate::languages::manifests::syntax::SyntaxRule],
    pub(crate) candidates: &'a [usize],
    pub(crate) argument_count: usize,
    pub(crate) alias: &'a str,
    pub(crate) position: SourcePosition,
}

pub(crate) struct ContextKeyResolvers<'a> {
    pub(crate) context_shape: &'a dyn Fn(usize) -> bool,
    pub(crate) literal: &'a dyn Fn(usize) -> Option<String>,
    pub(crate) imported: &'a dyn Fn(&str, &str) -> bool,
    pub(crate) context_keys: &'a dyn Fn(usize) -> Option<Vec<String>>,
}

pub(crate) fn project_context_key(
    req: ContextKeyRequest<'_>,
    resolvers: &ContextKeyResolvers<'_>,
) -> Option<TemplateContextFact> {
    use crate::languages::manifests::syntax::SyntaxOperation;
    let (rule, target_index, context_index) = req.candidates.iter().find_map(|&index| {
        let rule = &req.rules[index];
        let SyntaxOperation::RenderContext {
            module,
            export,
            target_argument,
            context_argument,
            argument_count: expected,
            ..
        } = &rule.operation
        else {
            return None;
        };
        (req.argument_count == *expected && (resolvers.imported)(module, export)).then_some((
            rule,
            *target_argument,
            *context_argument,
        ))
    })?;
    let target = (resolvers.literal)(target_index)?;
    if target.is_empty() || target.len() > 256 || !(resolvers.context_shape)(context_index) {
        return None;
    }
    let keys = (resolvers.context_keys)(context_index)?;
    if keys.is_empty() || keys.len() > 32 {
        return None;
    }
    let mut unique = std::collections::HashSet::new();
    if keys.iter().any(|key| {
        key.is_empty()
            || key.len() > 128
            || !key.chars().enumerate().all(|(index, ch)| {
                ch == '_'
                    || if index == 0 {
                        ch.is_alphabetic()
                    } else {
                        ch.is_alphanumeric()
                    }
            })
            || !unique.insert(key)
    }) {
        return None;
    }
    Some(TemplateContextFact {
        origin: Some(ExtractionRuleOrigin::new(&rule.pack, rule.id.as_str())),
        import_alias: req.alias.to_owned(),
        target,
        target_path: None,
        keys,
        position: req.position,
    })
}
