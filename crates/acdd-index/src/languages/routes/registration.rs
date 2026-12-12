use super::bindings::{
    callee, callee_matches, literal, positional_argument, positional_arguments, prefixed_path,
    RouteContext,
};
use crate::ast::relations;
use crate::ast::syntax::text;
use crate::languages::context::{LanguageContext, RuleIRHandle};
use crate::languages::manifests;
use crate::languages::manifests::framework::RoutePrefixRule;
use crate::languages::types::SyntaxContext;
use crate::models::{Edge, Facts, Node, Reference};
use serde_json::json;
use std::collections::HashMap;
use tree_sitter::Node as Syntax;

fn in_routes_collection(node: Syntax<'_>, source: &str, collection: &str) -> bool {
    let Some(array) = node.parent().filter(|parent| parent.kind() == "array") else {
        return false;
    };
    let Some(container) = array.parent() else {
        return false;
    };
    let name = match container.kind() {
        "variable_declarator" => container.child_by_field_name("name"),
        "pair" => container.child_by_field_name("key"),
        _ => None,
    };
    name.is_some_and(|name| text(name, source).trim_matches(['\'', '"']) == collection)
}

fn rule_methods(
    call: Syntax<'_>,
    source: &str,
    keyword: Option<&str>,
    method: &str,
) -> Vec<String> {
    if let Some(keyword_name) = keyword {
        if let Some(arguments) = call.child_by_field_name("arguments") {
            let mut cursor = arguments.walk();
            for keyword in arguments.named_children(&mut cursor) {
                if keyword.kind() == "keyword_argument"
                    && keyword
                        .child_by_field_name("name")
                        .is_some_and(|name| text(name, source) == keyword_name)
                {
                    if let Some(values) = keyword.child_by_field_name("value") {
                        let mut cursor = values.walk();
                        return values
                            .named_children(&mut cursor)
                            .filter_map(|value| literal(value, source))
                            .map(str::to_ascii_uppercase)
                            .collect();
                    }
                }
            }
        }
    }
    vec![method.to_owned()]
}

fn route_receiver_matches(
    node: Syntax<'_>,
    source: &str,
    actual_callee: &str,
    configured_receivers: &[String],
    route_context: &RouteContext,
    prefixes: &[RoutePrefixRule],
) -> bool {
    if configured_receivers.is_empty() {
        return true;
    }
    let Some((receiver, _)) = actual_callee.rsplit_once('.') else {
        return false;
    };
    configured_receivers.iter().any(|name| {
        receiver == name || receiver.rsplit('.').next().is_some_and(|last| last == name)
    }) || route_context.is_router_receiver(node, source, actual_callee, prefixes)
}

fn route_path_is_allowed(path: &str, allow_relative_path: bool) -> bool {
    allow_relative_path || path.starts_with(['/', '^'])
}

struct Route<'a> {
    origins: Vec<crate::semantic::ExtractionRuleOrigin>,
    syntax: Syntax<'a>,
    path: &'a str,
    method: String,
    handler: Option<&'a str>,
    direct: bool,
    route_name: Option<String>,
    include_module: Option<String>,
    include_namespace: Option<String>,
}

fn route_origins(
    origin: Option<crate::semantic::ExtractionRuleOrigin>,
    guard: Option<&str>,
) -> Vec<crate::semantic::ExtractionRuleOrigin> {
    let mut origins: Vec<_> = origin.into_iter().collect();
    if let Some((pack, rule)) =
        guard.and_then(|key| serde_json::from_str::<(String, String)>(key).ok())
    {
        origins.push(crate::semantic::ExtractionRuleOrigin { pack, rule });
    }
    origins
}

fn add(route: Route<'_>, owner: &str, facts: &mut Facts, offset: usize) {
    let Some(parent) = facts.nodes.iter().find(|n| n.id == owner).cloned() else {
        return;
    };
    let line = route.syntax.start_position().row + offset + 1;
    let name = format!("{} {}", route.method, route.path);
    let id = format!(
        "route:{}:{line}:{}:{}",
        parent.path,
        route.syntax.start_position().column,
        route.method
    );
    if let Some(existing) = facts.nodes.iter_mut().find(|n| n.id == id) {
        if let (Some(handler), Some(handlers)) = (
            route.handler,
            existing
                .detail_entry_mut(crate::models::details::NodeDetailKey::HANDLERS)
                .as_array_mut(),
        ) {
            handlers.push(json!(handler));
        }
    } else {
        facts.pending_flow_nodes.push(facts.nodes.len());
        facts.nodes.push(Node {
    native_semantic: None,
        id: id.clone(),
        kind: crate::models::tags::NodeKind::Route,
        name: name.clone(),
        qualname: format!("{}.{name}", parent.qualname),
        path: parent.path.clone(),
        line,
        end_line: route.syntax.end_position().row + offset + 1,
        is_test: parent.is_test,
        language: parent.language,
        generated: false,
        details: json!({"method":route.method,"route_path":route.path,"handler":route.handler,"handlers":route.handler.into_iter().collect::<Vec<_>>(),"route_name":route.route_name,"include_module":route.include_module,"include_namespace":route.include_namespace,"value_flow":crate::semantic::ValueFlowFacts { framework: Some(Box::new(crate::semantic::FrameworkScopeFacts { facts: route.origins.into_iter().map(crate::semantic::FrameworkFact::RuleOrigin).collect(), ..Default::default() })), ..Default::default() }}),
    });
        facts.edges.push(Edge {
            src: format!("module:{}", parent.path),
            dst: id.clone(),
            kind: "contains".into(),
            path: parent.path.clone(),
            line,
            evidence: "route registration".into(),
            confidence: "exact".into(),
        });
    }
    if let Some(handler) = route.handler {
        if route.direct {
            facts.edges.push(Edge {
                src: id,
                dst: handler.into(),
                kind: "handles".into(),
                path: parent.path,
                line,
                evidence: "handler syntax identity".into(),
                confidence: "exact".into(),
            });
        } else {
            relations::reference(facts, &id, handler, "handles", line);
        }
    }
}

#[cfg(feature = "lang-python")]
pub(crate) fn declaration_candidate(ctx: &SyntaxContext<'_, '_>, rule_ir: &RuleIRHandle) -> bool {
    relations::decorators(ctx.node)
        .into_iter()
        .any(|decorator| {
            let Some(call) = decorator
                .named_child(0)
                .filter(|call| matches!(call.kind(), "call" | "call_expression"))
            else {
                return false;
            };
            let Some(actual) = callee(call, ctx.source) else {
                return false;
            };
            rule_ir
                .route_decorators_for_kind(call.kind_id())
                .iter()
                .any(|rule| {
                    callee_matches(actual, &rule.callee)
                        && positional_argument(call, ctx.source, rule.path_argument)
                            .and_then(|argument| literal(argument, ctx.source))
                            .is_some_and(|path| {
                                route_path_is_allowed(path, rule.allow_relative_path)
                            })
                })
        })
}

pub(crate) fn declaration_with_context(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    rule_ir: &RuleIRHandle,
    route_context: &RouteContext,
) {
    let (node, source, owner, offset) = (ctx.node, ctx.source, ctx.owner, ctx.offset);
    for decorator in relations::decorators(node) {
        let Some(call) = decorator
            .named_child(0)
            .filter(|n| matches!(n.kind(), "call" | "call_expression"))
        else {
            continue;
        };
        let rules = rule_ir.route_decorators_for_kind(call.kind_id());
        if rules.is_empty() {
            continue;
        }
        let Some(actual_callee) = callee(call, source) else {
            continue;
        };
        for rule in rules
            .iter()
            .filter(|rule| callee_matches(actual_callee, &rule.callee))
        {
            let Ok(prefix) = route_context.prefix_for(node, source, actual_callee, &rule.prefixes)
            else {
                continue;
            };
            if !route_receiver_matches(
                node,
                source,
                actual_callee,
                &rule.receiver_names,
                route_context,
                &rule.prefixes,
            ) {
                continue;
            }
            let Some(path) = positional_argument(call, source, rule.path_argument)
                .and_then(|argument| literal(argument, source))
            else {
                continue;
            };
            if !route_path_is_allowed(path, rule.allow_relative_path) {
                continue;
            }
            let path = prefixed_path(prefix.as_deref(), path);
            for method in rule_methods(call, source, rule.methods_keyword.as_deref(), &rule.method)
            {
                add(
                    Route {
                        syntax: decorator,
                        origins: route_origins(rule.origin.clone(), None),
                        path: &path,
                        method,
                        handler: Some(owner),
                        direct: true,
                        route_name: None,
                        include_module: None,
                        include_namespace: None,
                    },
                    owner,
                    facts,
                    offset,
                );
            }
        }
    }
}

pub(crate) fn registration_with_context(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    symbols: &HashMap<usize, String>,
    rule_ir: &RuleIRHandle,
    route_context: &RouteContext,
) {
    registration_with_context_filtered(ctx, facts, symbols, rule_ir, route_context, |_, _| true);
}

pub(crate) fn registration_with_context_filtered(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    symbols: &HashMap<usize, String>,
    rule_ir: &RuleIRHandle,
    route_context: &RouteContext,
    admit: impl Fn(&manifests::RouteCallRule, &Facts) -> bool,
) {
    let (node, source, owner, offset) = (ctx.node, ctx.source, ctx.owner, ctx.offset);
    if matches!(ctx.kind(), "call" | "call_expression") {
        let rules = rule_ir.route_calls_for_kind(ctx.node.kind_id());
        if rules.is_empty() {
            return;
        }
        let Some(actual_callee) = callee(node, source) else {
            return;
        };
        let mut matching = rules
            .iter()
            .filter(|rule| callee_matches(actual_callee, &rule.callee))
            .peekable();
        if matching.peek().is_none() || ctx.parent().is_some_and(|p| p.kind() == "decorator") {
            return;
        }
        for rule in matching {
            let Some(path) = positional_argument(node, source, rule.path_argument)
                .and_then(|argument| literal(argument, source))
            else {
                continue;
            };
            if !route_path_is_allowed(path, rule.allow_relative_path) || !admit(rule, facts) {
                continue;
            }
            let Ok(prefix) = route_context.prefix_for(node, source, actual_callee, &rule.prefixes)
            else {
                continue;
            };
            if !route_receiver_matches(
                node,
                source,
                actual_callee,
                &rule.receiver_names,
                route_context,
                &rule.prefixes,
            ) {
                continue;
            }
            let path = prefixed_path(prefix.as_deref(), path);
            let methods = rule_methods(node, source, rule.methods_keyword.as_deref(), &rule.method);
            let handlers = rule
                .handler_argument
                .map(|first| {
                    positional_arguments(node)
                        .into_iter()
                        .skip(first)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if rule.handler_argument.is_some() && handlers.is_empty() {
                continue;
            }
            let route_name = node
                .child_by_field_name("arguments")
                .and_then(|arguments| {
                    let mut cursor = arguments.walk();
                    let argument = arguments.named_children(&mut cursor).find(|argument| {
                        argument.kind() == "keyword_argument"
                            && argument.child_by_field_name("name").is_some_and(|name| {
                                Some(text(name, source)) == rule.name_keyword.as_deref()
                            })
                    });
                    argument
                })
                .and_then(|argument| argument.child_by_field_name("value"))
                .and_then(|value| literal(value, source))
                .map(str::to_owned);
            if handlers.is_empty() {
                for method in methods {
                    add(
                        Route {
                            syntax: node,
                            origins: route_origins(
                                rule.origin.clone(),
                                rule.registration_guard.as_deref(),
                            ),
                            path: &path,
                            method,
                            handler: None,
                            direct: false,
                            route_name: route_name.clone(),
                            include_module: None,
                            include_namespace: None,
                        },
                        owner,
                        facts,
                        offset,
                    );
                }
            } else {
                for method in methods {
                    for handler in &handlers {
                        let handler = unwrapped(*handler);
                        if literal_handler(handler) {
                            continue;
                        }
                        let direct = symbols.get(&handler.id());
                        let (include_module, include_namespace) =
                            include_target(handler, source, rule.include.as_ref());
                        add(
                            Route {
                                syntax: node,
                                origins: route_origins(
                                    rule.origin.clone(),
                                    rule.registration_guard.as_deref(),
                                ),
                                path: &path,
                                method: method.clone(),
                                handler: Some(
                                    direct
                                        .map(String::as_str)
                                        .unwrap_or_else(|| text(handler, source)),
                                ),
                                direct: direct.is_some(),
                                route_name: route_name.clone(),
                                include_module,
                                include_namespace,
                            },
                            owner,
                            facts,
                            offset,
                        );
                    }
                }
            }
        }
    }
}

pub(crate) fn object_registration(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    symbols: &HashMap<usize, String>,
    rules: &LanguageContext,
    language: &str,
) {
    let (node, source, owner, offset) = (ctx.node, ctx.source, ctx.owner, ctx.offset);
    for rule in &rules.syntax_rules {
        if rule.language != language {
            continue;
        }
        let manifests::syntax::SyntaxOperation::RouteObject {
            collection,
            path_key,
            handler_key,
            method,
        } = &rule.operation
        else {
            continue;
        };
        if node.kind() == "object" && in_routes_collection(node, source, collection) {
            let mut path = None;
            let mut handler = None;
            let mut c = node.walk();
            for pair in node.named_children(&mut c).filter(|n| n.kind() == "pair") {
                let (Some(key), Some(value)) = (
                    pair.child_by_field_name("key"),
                    pair.child_by_field_name("value"),
                ) else {
                    continue;
                };
                let key = text(key, source).trim_matches(['\'', '"']);
                if key == path_key {
                    path = literal(value, source);
                }
                if key == handler_key {
                    handler = Some(unwrapped(value));
                }
            }
            if let (Some(path), Some(handler)) = (path, handler) {
                if literal_handler(handler) {
                    return;
                }
                add(
                    Route {
                        syntax: node,
                        origins: vec![crate::semantic::ExtractionRuleOrigin {
                            pack: rule.pack.clone(),
                            rule: rule.id.clone(),
                        }],
                        path,
                        method: method.clone(),
                        handler: Some(
                            symbols
                                .get(&handler.id())
                                .map(String::as_str)
                                .unwrap_or_else(|| text(handler, source)),
                        ),
                        direct: symbols.contains_key(&handler.id()),
                        route_name: None,
                        include_module: None,
                        include_namespace: None,
                    },
                    owner,
                    facts,
                    offset,
                );
            }
        }
    }
}

fn include_target(
    node: Syntax<'_>,
    source: &str,
    rule: Option<&manifests::framework::RouteIncludeRule>,
) -> (Option<String>, Option<String>) {
    let Some(rule) = rule else {
        return (None, None);
    };
    if !matches!(node.kind(), "call" | "call_expression")
        || callee(node, source).is_none_or(|callee| {
            !callee_matches(callee, &rule.callee) && callee != rule.callee.trim_start_matches('.')
        })
    {
        return (None, None);
    }
    let module =
        positional_argument(node, source, rule.argument).and_then(|value| literal(value, source));
    let namespace = node
        .child_by_field_name("arguments")
        .and_then(|arguments| {
            let mut cursor = arguments.walk();
            let argument = arguments.named_children(&mut cursor).find(|argument| {
                argument.kind() == "keyword_argument"
                    && argument
                        .child_by_field_name("name")
                        .is_some_and(|name| text(name, source) == rule.namespace_keyword)
            });
            argument
        })
        .and_then(|argument| argument.child_by_field_name("value"))
        .and_then(|value| literal(value, source));
    (module.map(str::to_owned), namespace.map(str::to_owned))
}

pub(crate) fn dependency_injection(
    ctx: &SyntaxContext<'_, '_>,
    rule_ir: &RuleIRHandle,
    facts: &mut Facts,
) {
    if !matches!(ctx.node.kind(), "call" | "call_expression") {
        return;
    }
    let di_rules = rule_ir.di_calls_for_kind(ctx.node.kind_id());
    if di_rules.is_empty() {
        return;
    }
    let Some(actual_callee) = callee(ctx.node, ctx.source) else {
        return;
    };
    for rule in di_rules
        .iter()
        .filter(|rule| callee_matches(actual_callee, &rule.callee))
    {
        let Some(argument) = positional_argument(ctx.node, ctx.source, rule.argument) else {
            continue;
        };
        let expression = text(argument, ctx.source).trim();
        if expression.is_empty() {
            continue;
        }
        facts.references.push(Reference {
            source: ctx.owner.to_owned(),
            dynamic: false,
            expression: expression.to_owned(),
            kind: "injects".to_owned(),
            line: ctx.line(),
            column: argument.start_position().column,
            alias: None,
            module: None,
            receiver_hint: rule
                .origin
                .clone()
                .map(|origin| crate::models::ReceiverHint::ConfiguredReference { origin }),
        });
    }
}

fn literal_handler(node: Syntax<'_>) -> bool {
    matches!(
        node.kind(),
        "string"
            | "string_literal"
            | "concatenated_string"
            | "template_string"
            | "integer"
            | "float"
            | "number"
            | "true"
            | "false"
            | "none"
            | "null"
            | "array"
            | "list"
            | "tuple"
            | "set"
            | "dictionary"
            | "object"
    ) || (matches!(node.kind(), "unary_operator" | "unary_expression")
        && node
            .named_child(0)
            .is_some_and(|child| literal_handler(unwrapped(child))))
}

fn unwrapped(mut node: Syntax<'_>) -> Syntax<'_> {
    while matches!(
        node.kind(),
        "parenthesized_expression" | "as_expression" | "type_assertion" | "non_null_expression"
    ) {
        let mut cursor = node.walk();
        let inner = if node.kind() == "type_assertion" {
            node.child_by_field_name("expression").or_else(|| {
                node.named_children(&mut cursor)
                    .find(|child| child.kind() != "type_arguments")
            })
        } else {
            node.child_by_field_name("expression")
                .or_else(|| node.named_child(0))
        };
        let Some(inner) = inner else {
            break;
        };
        node = inner;
    }
    node
}
