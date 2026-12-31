//! Script-bearing attributes (`on*`, `@x`, `x-data`): classification, enclosing object scope and
//! island extraction.

use super::common::{for_each_tag_attribute, is_html_entity};
use super::javascript::{extract_island, Island, ScriptExtraction};
use crate::ast::syntax::{text, Syntax};
use crate::languages::context::LanguageContext;
use crate::languages::manifests;
use crate::languages::template::TemplateMasker;
use crate::models::Diagnostic;
use anyhow::Result;
use serde_json::{json, Value};

fn named_attribute_bindings<'a>(
    rules: &'a LanguageContext,
    name: &'a str,
) -> impl Iterator<
    Item = (
        usize,
        &'a manifests::syntax::SyntaxRule,
        &'a String,
        &'a String,
        &'a str,
    ),
> + 'a {
    rules
        .syntax_rules
        .iter()
        .enumerate()
        .filter_map(move |(index, rule)| {
            let manifests::syntax::SyntaxOperation::NamedBinding {
                domain,
                binding:
                    manifests::projections::NamedBindingForm::AttributeDefinition { prefix, scope },
            } = &rule.operation
            else {
                return None;
            };
            name.get(..prefix.len())
                .filter(|value| value.eq_ignore_ascii_case(prefix))
                .map(|_| (index, rule, domain, scope, &name[prefix.len()..]))
        })
}

fn classify_handler_attribute(
    context: &ScriptExtraction<'_>,
    attribute: Syntax<'_>,
    name: &str,
    named_rule_index: Option<usize>,
) -> Option<(
    String,
    bool,
    Option<crate::semantic::types::framework_facts::ExtractionRuleOrigin>,
)> {
    if name.len() > 2 && name.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("on")) {
        return Some(("handler".to_owned(), false, None));
    }
    if let Some((kind, is_object_scope, origin)) =
        context.rules.syntax_rules.iter().find_map(|rule| {
            let manifests::syntax::SyntaxOperation::HtmlScriptAttributes {
                event_prefixes,
                object_attribute,
                event_scope,
                object_scope,
            } = &rule.operation
            else {
                return None;
            };
            let matched = if event_prefixes.iter().any(|prefix| {
                name.get(..prefix.len())
                    .is_some_and(|value| value.eq_ignore_ascii_case(prefix))
            }) {
                Some((event_scope.as_str(), false))
            } else if name.eq_ignore_ascii_case(object_attribute) {
                let val = attribute
                    .named_child(1)
                    .map(|value| text(value, context.source).trim())
                    .unwrap_or("");
                (val.contains('{')
                    || val.contains("()")
                    || val.contains("=>")
                    || val.contains("function"))
                .then_some((object_scope.as_str(), true))
            } else {
                None
            };
            matched.map(|(kind, is_object_scope)| {
                (
                    kind,
                    is_object_scope,
                    crate::semantic::types::framework_facts::ExtractionRuleOrigin {
                        pack: rule.pack.clone(),
                        rule: rule.id.to_string(),
                    },
                )
            })
        })
    {
        return Some((kind.to_owned(), is_object_scope, Some(origin)));
    }
    let index = named_rule_index?;
    let rule = context.rules.syntax_rules.get(index)?;
    let manifests::syntax::SyntaxOperation::NamedBinding {
        binding: manifests::projections::NamedBindingForm::AttributeDefinition { scope, .. },
        ..
    } = &rule.operation
    else {
        return None;
    };
    Some((scope.clone(), false, None))
}

fn enrich_handler_named_bindings(
    context: &mut ScriptExtraction<'_>,
    attribute: Syntax<'_>,
    name: &str,
    owner: &str,
    node_index: usize,
    named_static: bool,
    origin: Option<&crate::semantic::types::framework_facts::ExtractionRuleOrigin>,
) {
    let rules = context.rules;
    let (facts, flows) = context.facts_and_flows_mut();
    let Some(node) = facts.nodes_mut().get_mut(node_index) else {
        return;
    };
    let enrich = |flow: &mut crate::semantic::types::model::ValueFlowFacts| {
        if let Some(origin) = origin {
            flow.push(origin.clone());
        }
        for (_, rule, domain, _, key) in named_attribute_bindings(rules, name) {
            use crate::semantic::types::{
                framework_facts::{
                    ExtractionRuleOrigin, NamedBindingFact, NamedBindingRole, NamedTargetKind,
                    SymbolOperand,
                },
                primitives::{SourcePosition, StaticString},
            };
            if !named_static
                || key.is_empty()
                || key.len() > 256
                || !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':'))
            {
                continue;
            }
            if flow.named_bindings().count() == 128 {
                flow.fact_limit_exceeded = true;
                break;
            }
            flow.push(NamedBindingFact {
                origin: ExtractionRuleOrigin {
                    pack: rule.pack.clone(),
                    rule: rule.id.to_string(),
                },
                position: SourcePosition {
                    line: attribute.start_position().row + 1,
                    column: attribute.start_position().column,
                },
                domain: (*domain).clone(),
                key: StaticString::Literal { value: key.into() },
                role: NamedBindingRole::Definition {
                    target: SymbolOperand::Node {
                        id: owner.to_owned(),
                    },
                    target_kind: NamedTargetKind::ListenerScope,
                },
            });
        }
    };
    if let Some(flows) = flows {
        if let Some(flow) = flows.get_mut(owner) {
            enrich(flow);
        } else {
            node.set_detail(
                crate::models::details::NodeDetailKey::VALUE_FLOW,
                Value::Null,
            );
            let mut flow = crate::semantic::types::model::ValueFlowFacts::default();
            enrich(&mut flow);
            flows.insert(owner.to_owned(), flow);
        }
    } else {
        let mut flow = node
            .detail_get(crate::models::details::NodeDetailKey::VALUE_FLOW)
            .filter(|value| !value.is_null())
            .map(|value| {
                serde_json::from_value::<crate::semantic::types::model::ValueFlowFacts>(
                    value.clone(),
                )
                .expect("parser-owned script flow")
            })
            .unwrap_or_default();
        enrich(&mut flow);
        node.set_detail(
            crate::models::details::NodeDetailKey::VALUE_FLOW,
            json!(flow),
        );
    }
}

/// `.<object scope>@<start>` of the nearest element whose object attribute (Alpine `x-data`)
/// encloses `tag`, so its handlers bind that object's members lexically.
fn enclosing_object_scope(context: &ScriptExtraction<'_>, tag: Syntax<'_>) -> Option<String> {
    let (attribute, scope) = context.rules.syntax_rules.iter().find_map(|rule| {
        let manifests::syntax::SyntaxOperation::HtmlScriptAttributes {
            object_attribute,
            object_scope,
            ..
        } = &rule.operation
        else {
            return None;
        };
        Some((object_attribute, object_scope))
    })?;
    std::iter::successors(tag.parent(), |element| element.parent()).find_map(|element| {
        let tag = element
            .named_child(0)
            .filter(|child| matches!(child.kind(), "start_tag" | "self_closing_tag"))?;
        let start = super::common::find_attribute(tag, context.source, attribute, |found| {
            found.named_child(1).map(|value| {
                let quoted = text(value, context.source).starts_with(['\'', '"']);
                value.start_byte() + usize::from(quoted)
            })
        })
        .flatten()?;
        Some(format!(".{scope}@{start}"))
    })
}

pub(super) fn extract_handlers(context: &mut ScriptExtraction<'_>, tag: Syntax<'_>) -> Result<()> {
    let enclosing = enclosing_object_scope(context, tag);
    for_each_tag_attribute(tag, |attribute| {
        let Some(name) = attribute
            .named_child(0)
            .map(|node| text(node, context.source))
        else {
            return Ok(std::ops::ControlFlow::Continue(()));
        };
        let named_rule_index = named_attribute_bindings(context.rules, name)
            .next()
            .map(|(index, _, _, _, _)| index);
        let Some((kind, object_literal, origin)) =
            classify_handler_attribute(context, attribute, name, named_rule_index)
        else {
            return Ok(std::ops::ControlFlow::Continue(()));
        };
        let Some(value) = attribute.named_child(1) else {
            return Ok(std::ops::ControlFlow::Continue(()));
        };
        let raw = text(value, context.source);
        let quoted = raw.starts_with(['\'', '"']);
        let start = value.start_byte() + usize::from(quoted);
        let end = value.end_byte().saturating_sub(usize::from(quoted));
        if end < start {
            return Ok(std::ops::ControlFlow::Continue(()));
        }
        if context.source[start..end]
            .match_indices('&')
            .any(|(offset, _)| is_html_entity(&context.source[start + offset..end]))
        {
            let line = value.start_position().row + 1;
            let end_line = (value.end_position().row + 1).max(line);
            context.facts.push_error(Diagnostic {
                path: context.path.into(),
                line,
                end_line,
                message: "HTML-encoded JavaScript handler requires decoding".into(),
            });
            return Ok(std::ops::ControlFlow::Continue(()));
        }
        let mut position = value.start_position();
        position.column += usize::from(quoted);
        let errors_before = context.facts.errors.len();
        let Some(node_index) = extract_island(
            context,
            Island {
                start,
                end,
                position,
                kind: &kind,
                object_literal,
                within: enclosing.as_deref().filter(|_| !object_literal),
            },
        )?
        else {
            return Ok(std::ops::ControlFlow::Continue(()));
        };
        let named_static = context.facts.errors.len() == errors_before
            && !context.source[start..end].trim().is_empty()
            && matches!(
                TemplateMasker::mask(&context.source[start..end], |_| {}, None),
                std::borrow::Cow::Borrowed(_)
            );
        if origin.is_some() || named_rule_index.is_some() {
            let owner = format!("html-js:{}:{start}:{kind}", context.path);
            enrich_handler_named_bindings(
                context,
                attribute,
                name,
                &owner,
                node_index,
                named_static,
                origin.as_ref(),
            );
        }
        Ok(std::ops::ControlFlow::Continue(()))
    })
}
