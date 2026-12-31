use super::bindings::{callee, route_literal};
use crate::ast::syntax::text;
use crate::languages::context::LanguageContext;
use crate::languages::manifests;
use crate::languages::types::SyntaxContext;
use crate::models::{Facts, Reference};
use tree_sitter::Node as Syntax;

pub(crate) fn client_call(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    rules: &LanguageContext,
    language: &str,
) {
    use manifests::syntax::SyntaxOperation;
    let (node, source) = (ctx.node, ctx.source);
    if !matches!(node.kind(), "call" | "call_expression") {
        return;
    }
    let Some(actual) = callee(node, source) else {
        return;
    };
    for rule in &rules.syntax_rules {
        if rule.language != language {
            continue;
        }
        let SyntaxOperation::HttpClientCall {
            callee,
            receivers,
            methods,
            default_method,
            url_key,
            method_key,
            relative_prefixes,
            ..
        } = &rule.operation
        else {
            continue;
        };
        let direct = !callee.is_empty() && actual == callee;
        let default = if direct {
            default_method.as_str()
        } else {
            let Some((receiver, member)) = actual.rsplit_once('.') else {
                continue;
            };
            let name = receiver.rsplit('.').next().unwrap_or(receiver).trim();
            if !receivers.iter().any(|allowed| allowed == name) {
                continue;
            }
            let Some(method) = methods.get(member.trim()) else {
                continue;
            };
            method.as_str()
        };
        let Some(args) = node.child_by_field_name("arguments") else {
            continue;
        };
        let Some(first) = args.named_child(0) else {
            continue;
        };
        let url = route_literal(first, source)
            .or_else(|| object_route_literal(first, source, url_key, false));
        let Some(url) = url.filter(|url| {
            relative_prefixes
                .iter()
                .any(|prefix| url.starts_with(prefix))
        }) else {
            continue;
        };
        let method = if direct {
            args.named_child(1)
                .and_then(|options| object_route_literal(options, source, method_key, true))
                .map(str::to_ascii_uppercase)
                .filter(|value| methods.values().any(|allowed| allowed == value))
                .unwrap_or_else(|| default.to_owned())
        } else {
            default.to_owned()
        };
        let reference = Reference {
            source: ctx.owner.into(),
            expression: format!("{method} {url}"),
            kind: "calls_endpoint".into(),
            line: ctx.line(),
            column: node.start_position().column,
            alias: None,
            module: None,
            dynamic: false,
            receiver_hint: Some(crate::models::ReceiverHint::ConfiguredReference {
                origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin {
                    pack: rule.pack.clone(),
                    rule: rule.id.to_string(),
                },
            }),
            in_loop: false,
        };
        if !facts.references.iter().any(|existing| {
            existing.source == reference.source
                && existing.line == reference.line
                && existing.column == reference.column
                && existing.kind == reference.kind
                && existing.expression == reference.expression
        }) {
            facts.push_reference(reference);
        }
    }
}

fn object_route_literal<'a>(
    node: Syntax<'_>,
    source: &'a str,
    key: &str,
    ignore_case: bool,
) -> Option<&'a str> {
    if node.kind() != "object" {
        return None;
    }
    for pair in node
        .named_children(&mut node.walk())
        .filter(|node| node.kind() == "pair")
    {
        let name = text(pair.child_by_field_name("key")?, source).trim_matches(['\'', '"']);
        if name == key || (ignore_case && name.eq_ignore_ascii_case(key)) {
            return route_literal(pair.child_by_field_name("value")?, source);
        }
    }
    None
}
