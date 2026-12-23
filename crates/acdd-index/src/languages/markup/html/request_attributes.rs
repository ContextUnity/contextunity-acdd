use super::common::{for_each_tag_attribute, source_node, Map, NodeFields};
use crate::ast::syntax::{self as ast, bounded_expression, text, Syntax};
use crate::languages::manifests;
use crate::models::Facts;
use serde_json::{json, Value};

struct RequestAttribute<'a> {
    value: &'a str,
    line: usize,
    end_line: usize,
}

pub(super) fn extract_request_attributes(
    tag: Syntax<'_>,
    source: &str,
    path: &str,
    module: &str,
    facts: &mut Facts,
    rule: &manifests::syntax::SyntaxRule,
) {
    let manifests::syntax::SyntaxOperation::HtmlRequestAttributes {
        request_node,
        context_node,
        namespace,
        context_label,
        prefixes,
        methods,
        contexts,
        values: values_attribute,
        value_dynamic_prefixes,
    } = &rule.operation
    else {
        return;
    };
    let origin = crate::semantic::types::framework_facts::ExtractionRuleOrigin {
        pack: rule.pack.clone(),
        rule: rule.id.to_string(),
    };
    let mut values = std::collections::BTreeMap::new();
    let Ok(()) = for_each_tag_attribute(tag, |attribute| -> Result<_, std::convert::Infallible> {
        let Some(name) = attribute.named_child(0).map(|node| text(node, source)) else {
            return Ok(std::ops::ControlFlow::Continue(()));
        };
        let Some((priority, prefix)) = prefixes.iter().enumerate().find(|(_, prefix)| {
            name.get(..prefix.len())
                .is_some_and(|value| value.eq_ignore_ascii_case(prefix))
        }) else {
            return Ok(std::ops::ControlFlow::Continue(()));
        };
        let Some(attribute_key) = name.get(prefix.len()..) else {
            return Ok(std::ops::ControlFlow::Continue(()));
        };
        let key = methods
            .keys()
            .find(|key| attribute_key.eq_ignore_ascii_case(key))
            .map(String::as_str)
            .or_else(|| {
                contexts
                    .iter()
                    .find(|key| attribute_key.eq_ignore_ascii_case(key))
                    .map(String::as_str)
            })
            .or_else(|| {
                values_attribute
                    .as_deref()
                    .filter(|key| attribute_key.eq_ignore_ascii_case(key))
            });
        let Some(key) = key else {
            return Ok(std::ops::ControlFlow::Continue(()));
        };
        let primary = priority == 0;
        let value = attribute
            .named_child(1)
            .map(|node| text(node, source).trim_matches(['\'', '"']).trim())
            .unwrap_or("");
        if primary || !values.contains_key(key) {
            values.insert(
                key.to_owned(),
                RequestAttribute {
                    value,
                    line: attribute.start_position().row + 1,
                    end_line: attribute.end_position().row + 1,
                },
            );
        }
        Ok(std::ops::ControlFlow::Continue(()))
    });
    if values.is_empty() {
        return;
    }
    let mut context = Map::new();
    context.insert(
        "value_flow".into(),
        json!(crate::semantic::types::model::ValueFlowFacts {
            framework: Some(Box::new(
                crate::semantic::types::model::FrameworkScopeFacts {
                    facts: vec![crate::semantic::types::model::FrameworkFact::RuleOrigin(
                        origin
                    )],
                    ..Default::default()
                }
            )),
            ..Default::default()
        }),
    );
    for key in contexts {
        if let Some(attribute) = values.get(key) {
            context.insert(key.into(), json!(ast::bounded_expression(attribute.value)));
        }
    }
    if let Some(attribute_name) = values_attribute.as_deref() {
        if let Some(attribute) = values.get(attribute_name) {
            let value = attribute.value;
            let status_key = format!("{attribute_name}_status");
            if value_dynamic_prefixes
                .iter()
                .any(|prefix| value.starts_with(prefix))
            {
                context.insert(status_key, json!("dynamic"));
            } else if let Ok(Value::Object(object)) = serde_json::from_str::<Value>(value) {
                context.insert(status_key, json!("static_json"));
                context.insert(format!("{attribute_name}_key_count"), json!(object.len()));
            } else {
                context.insert(status_key, json!("invalid_or_non_object_json"));
            }
        }
    }
    let mut found_request = false;
    for (method, verb) in methods {
        let Some(attribute) = values.get(method) else {
            continue;
        };
        found_request = true;
        let id = crate::models::NodeId::new(namespace, path, tag.start_byte(), method).to_string();
        let mut details = context.clone();
        details.insert(
            crate::models::details::NodeDetailKey::REQUEST_NODE_ROLE.into(),
            json!(request_node),
        );
        details.insert(
            "url_status".into(),
            json!(request_url_status(attribute.value, namespace)),
        );
        facts.push_deferred_node(source_node(
            path,
            "html",
            NodeFields {
                id: id.clone(),
                kind: crate::models::tags::NodeKind::HtmlRequest.as_str().into(),
                name: format!("{} {}", verb, bounded_expression(attribute.value)),
                qualname: format!("{module}.{namespace}.{}.{method}", tag.start_byte()),
                line: attribute.line,
                end_line: attribute.end_line,
                details: Value::Object(details),
            },
        ));
        facts.push_edge(crate::models::Edge {
            src: format!("module:{path}"),
            dst: id,
            kind: "contains".into(),
            path: path.into(),
            line: attribute.line,
            evidence: format!("{}{method}", prefixes[0]),
            confidence: "exact".into(),
            in_loop: false,
        });
    }
    if !found_request {
        let id =
            crate::models::NodeId::new(namespace, path, tag.start_byte(), "context").to_string();
        let line = tag.start_position().row + 1;
        context.insert(
            crate::models::details::NodeDetailKey::REQUEST_NODE_ROLE.into(),
            json!(context_node),
        );
        facts.push_deferred_node(source_node(
            path,
            "html",
            NodeFields {
                id: id.clone(),
                kind: crate::models::tags::NodeKind::HtmlContext.as_str().into(),
                name: context_label.clone(),
                qualname: format!("{module}.{namespace}.{}.context", tag.start_byte()),
                line,
                end_line: tag.end_position().row + 1,
                details: Value::Object(context),
            },
        ));
        facts.push_edge(crate::models::Edge {
            src: format!("module:{path}"),
            dst: id,
            kind: "contains".into(),
            path: path.into(),
            line,
            evidence: format!("{namespace} attributes"),
            confidence: "exact".into(),
            in_loop: false,
        });
    }
}

pub(super) fn request_url_status(value: &str, namespace: &str) -> &'static str {
    if value.is_empty() || value.starts_with('#') {
        "current_page"
    } else if value.starts_with("//")
        || value.starts_with("http://")
        || value.starts_with("https://")
    {
        "remote"
    } else if value.contains(':')
        || value.contains('\\')
        || value.contains('<')
        || value.contains('>')
        || value.contains('$')
    {
        "dynamic_or_nonlocal"
    } else if !value.contains('{') && !value.contains('}') {
        let path_only = value.split(['?', '#']).next().unwrap_or(value);
        if path_only.chars().any(char::is_whitespace) {
            "dynamic_or_nonlocal"
        } else {
            "local_unverified"
        }
    } else if namespace == "htmx" && is_valid_parameterized_url(value) {
        "local_unverified"
    } else {
        "dynamic_or_nonlocal"
    }
}

fn is_valid_parameterized_url(value: &str) -> bool {
    let path_only = value.split(['?', '#']).next().unwrap_or(value);
    let trimmed = path_only.trim_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    let mut has_literal_segment = false;
    for segment in trimmed.split('/') {
        if segment.is_empty() {
            continue;
        }
        if segment.starts_with("{{") && segment.ends_with("}}") {
            let inner = &segment[2..segment.len() - 2];
            let inner_trimmed = inner.trim();
            if inner_trimmed.is_empty() {
                return false;
            }
            if !inner_trimmed.split('.').all(|part| {
                let part = part.trim();
                !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            }) {
                return false;
            }
        } else if segment
            .chars()
            .any(|c| c.is_whitespace() || "{}<>$:\"'\\".contains(c))
        {
            return false;
        } else {
            has_literal_segment = true;
        }
    }
    has_literal_segment
}
