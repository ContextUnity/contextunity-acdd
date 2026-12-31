use super::expression_registry::ExpressionRegistry;
use super::render_context::RenderContextRegistry;
use super::templates::Match;
use crate::languages;
use crate::models::{compact_graph::CompactGraph as Graph, Facts, Node};
use crate::semantic::typed_facts::FlowState;
use crate::semantic::types::model::ValueFlowFacts;
use crate::semantic::types::primitives::SourcePosition;
use acdd_core::contracts::facts::UnresolvedReason;
use hashbrown::HashMap;

fn is_html_file(facts: &Facts) -> bool {
    facts.nodes.iter().any(|node| {
        node.kind == crate::models::tags::NodeKind::Module
            && node.language == crate::models::tags::LanguageId::Html
    })
}

fn is_request_with_rules(
    node: &Node,
    flow: &ValueFlowFacts,
    syntax_rules: &[languages::manifests::syntax::SyntaxRule],
) -> bool {
    node.language == crate::models::tags::LanguageId::Html
        && node.kind == crate::models::tags::NodeKind::HtmlRequest
        && !flow.fact_limit_exceeded
        && flow.rule_origins().any(|origin| {
            syntax_rules.iter().any(|rule| {
            rule.pack == origin.pack
                && rule.id.as_str() == origin.rule
                && matches!(
                    &rule.operation,
                    languages::manifests::syntax::SyntaxOperation::HtmlRequestAttributes {
                        request_node, ..
                    } if node.detail_str(crate::models::details::NodeDetailKey::REQUEST_NODE_ROLE)
                        == Some(request_node.as_str())
                )
        })
        })
}

pub(crate) fn is_request(
    node: &Node,
    flow: &ValueFlowFacts,
    path: &str,
    dependencies: &languages::dependency_registry::DependencyRegistry,
) -> bool {
    node.language == crate::models::tags::LanguageId::Html
        && !flow.fact_limit_exceeded
        && is_request_with_rules(
            node,
            flow,
            &dependencies.language_context_for_path(path).syntax_rules,
        )
}

pub(in crate::linker) fn emit_render_targets(
    path: &str,
    render_contexts: &RenderContextRegistry<'_>,
    graph: &mut Graph,
) {
    for (provider, target) in render_contexts.targets(path) {
        graph.push_edge(
            path,
            provider.source.id.clone(),
            target.id.clone(),
            crate::models::tags::EdgeKind::Renders,
            provider.context.position.line,
            format!(
                "render target: {} from {}",
                target.path, provider.source.path
            ),
        );
    }
}

fn is_html_route_param(segment: &str) -> bool {
    (segment.starts_with('<') && segment.ends_with('>'))
        || segment.starts_with(':')
        || (segment.starts_with('{') && segment.ends_with('}'))
}

fn has_client_route_mismatch(client_url: &str, route_node: &Node) -> bool {
    let client_path = client_url
        .split(['?', '#'])
        .next()
        .unwrap_or(client_url)
        .trim_matches('/');
    let route_path = route_node
        .detail_entry(crate::models::details::NodeDetailKey::ROUTE_PATH)
        .as_str()
        .unwrap_or("")
        .trim_start_matches('^')
        .trim_end_matches('$')
        .trim_matches('/');
    let mut client_iter = client_path.split('/').filter(|s| !s.is_empty());
    let mut route_iter = route_path.split('/').filter(|s| !s.is_empty());
    loop {
        match (client_iter.next(), route_iter.next()) {
            (Some(cs), Some(rs)) => {
                if !is_html_route_param(rs) && !cs.eq_ignore_ascii_case(rs) {
                    return true;
                }
            }
            (None, None) => return false,
            _ => return true,
        }
    }
}

fn match_request_route<'a>(
    routes: &crate::linker::framework::routes::RouteIndex<'a>,
    method: &str,
    url: &str,
) -> Result<Option<&'a Node>, ()> {
    let candidates = routes.matching_routes_in_context(method, url, None, "");
    let mut valid = candidates
        .into_iter()
        .filter(|route| !has_client_route_mismatch(url, route));
    let first = valid.next();
    if valid.next().is_some() {
        Err(())
    } else {
        Ok(first)
    }
}

pub(in crate::linker) fn emit_request_routes(
    path: &str,
    facts: &Facts,
    flows: Option<&HashMap<crate::models::interner::SymbolId, &FlowState>>,
    interner: &crate::models::interner::LinkerInterner<'_>,
    routes: &crate::linker::framework::routes::RouteIndex<'_>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
    graph: &mut Graph,
) {
    if !is_html_file(facts) {
        return;
    }
    let context = dependencies.language_context_for_path(path);
    for node in facts.nodes.iter().filter(|node| {
        let Some(FlowState::Valid { facts, .. }) = interner
            .lookup_symbol(&node.id)
            .and_then(|id| flows.and_then(|flows| flows.get(&id).copied()))
        else {
            return false;
        };
        is_request_with_rules(node, facts, &context.syntax_rules)
    }) {
        let (method, url) = node.name.split_once(' ').unwrap_or(("GET", &node.name));
        let status = node
            .detail_entry(crate::models::details::NodeDetailKey::URL_STATUS)
            .as_str()
            .unwrap_or("");
        let at = SourcePosition {
            line: node.line,
            column: node.column(),
        };
        // A URL interpolated at render time names no static route.
        let interpolated = url.contains("{{") || url.contains("{%");
        match status {
            "remote" => graph.push_coverage_reason(
                path,
                at,
                node.name.clone(),
                "external",
                UnresolvedReason::RemoteEndpoint,
                url.to_owned(),
            ),
            "current_page" => graph.push_coverage(
                path,
                at,
                node.name.clone(),
                "resolved",
                "current page form/action",
            ),
            "local_unverified" => {
                let matched = match_request_route(routes, method, url);
                if interpolated && matches!(matched, Ok(None)) {
                    graph.push_coverage_reason(
                        path,
                        at,
                        node.name.clone(),
                        "unresolved",
                        UnresolvedReason::DynamicCallee,
                        url,
                    );
                    continue;
                }
                crate::linker::facts::semantic::emit_route_match(
                    graph,
                    crate::linker::facts::semantic::RouteSite {
                        path,
                        src: &node.id,
                        at,
                        expression: &node.name,
                    },
                    crate::linker::facts::semantic::ENDPOINT_ROUTE_PRIMITIVE,
                    matched,
                    None,
                    &node.name,
                );
            }
            _ => graph.push_coverage_reason(
                path,
                at,
                node.name.clone(),
                "unresolved",
                if interpolated {
                    UnresolvedReason::DynamicCallee
                } else {
                    UnresolvedReason::AnalysisGap
                },
                url,
            ),
        }
    }
}

pub(in crate::linker) fn emit_template_references(
    path: &str,
    facts: &Facts,
    expressions: &ExpressionRegistry<'_>,
    render_contexts: &RenderContextRegistry<'_>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
    graph: &mut Graph,
) {
    if !is_html_file(facts) {
        return;
    }
    let context = dependencies.language_context_for_path(path);
    let providers: Vec<_> = render_contexts.providers(path).collect();
    for reference in facts.references.iter().filter(|reference| {
        reference.kind == "references"
            && (reference.expression.starts_with("template.variable.")
                || reference.expression.starts_with("template.macro."))
    }) {
        match expressions.resolve_with_context(path, reference, &context) {
            Match::Unique { module, symbol, .. } => {
                graph.push_edge(
                    path,
                    reference.source.clone(),
                    symbol.id.clone(),
                    crate::models::tags::EdgeKind::References,
                    reference.line,
                    format!("template binding from {} via {}", symbol.path, module.path),
                );
                graph.reference_coverage(
                    path,
                    reference,
                    "resolved",
                    format!("template binding: {}", symbol.path).into(),
                );
            }
            Match::Ambiguous => graph.reference_coverage(
                path,
                reference,
                "ambiguous",
                "multiple template bindings".into(),
            ),
            Match::Missing => {
                let key = reference.expression.strip_prefix("template.variable.");
                let has_matching = key.is_some_and(|key| {
                    providers
                        .iter()
                        .any(|provider| provider.context.keys.iter().any(|item| item == key))
                });
                let (status, reason, evidence): (_, _, std::borrow::Cow<'static, str>) =
                    match (providers.as_slice(), has_matching) {
                        ([provider], true) => {
                            graph.push_edge(
                                path,
                                reference.source.clone(),
                                provider.source.id.clone(),
                                crate::models::tags::EdgeKind::ContextProvider,
                                reference.line,
                                format!("render context: {}", provider.source.path),
                            );
                            (
                                "resolved",
                                UnresolvedReason::Unclassified,
                                format!("render context: {}", provider.source.path).into(),
                            )
                        }
                        ([_, _, ..], true) => (
                            "ambiguous",
                            UnresolvedReason::Unclassified,
                            "multiple render context providers".into(),
                        ),
                        _ => (
                            "unresolved",
                            UnresolvedReason::NoLexicalCandidate,
                            key.unwrap_or_default().to_owned().into(),
                        ),
                    };
                graph.reference_coverage_reason(path, reference, status, reason, evidence);
            }
        }
    }
}
