//! Callable metadata: documented parameter types, local object resolution, and signatures.

use super::dom::configured_callbacks::collect_configured_callback_parameters;
use super::dom::receivers::{array_callback_element, dom_event_callback_parameter};
use super::projections::{
    configured_projection_object, factory_ownership, object_marker, projected_members_object,
    projected_object, same_object_prepared, same_object_receiver,
};
use super::prototypes::{
    has_static_child, lexical_prototype_owner, lexical_this_method, method_owner,
    prototype_assignment,
};
use super::value_flow;
use super::value_flow::namespaces::is_value_namespace;
use crate::ast::syntax::{text, Syntax};
use crate::languages::context::FileContext;
use crate::languages::manifests;
use crate::languages::types::SymbolMetadata;
use std::collections::BTreeMap;

fn extract_parameter_type(parameter: Syntax<'_>, source: &str) -> Option<String> {
    let type_node = parameter.child_by_field_name("type")?;
    let mut cursor = type_node.walk();
    let inner = (type_node.kind() == "union_type")
        .then_some(type_node)
        .or_else(|| {
            type_node
                .named_children(&mut cursor)
                .find(|c| c.kind() == "union_type")
        })
        .and_then(|union_node| {
            value_flow::type_annotations::single_non_null_union_member(union_node, source)
        })
        .unwrap_or(type_node);
    Some(
        text(inner, source)
            .trim()
            .trim_start_matches(':')
            .trim()
            .to_owned(),
    )
}

fn collect_declared_parameters(
    node: Syntax<'_>,
    source: &str,
    documented: &BTreeMap<String, String>,
    param_types: &mut BTreeMap<String, String>,
    params: &mut Vec<String>,
) {
    if let Some(parameters) = node.child_by_field_name("parameters") {
        let mut cursor = parameters.walk();
        for parameter in parameters.named_children(&mut cursor) {
            let name = identifier_name(parameter, source);
            params.extend(slot(parameter, name.as_ref(), source));
            let ty = extract_parameter_type(parameter, source)
                .or_else(|| name.as_ref().and_then(|name| documented.get(name).cloned()));
            if let (Some(name), Some(ty)) = (name, ty) {
                if !name.is_empty() && !ty.is_empty() {
                    param_types.insert(name, ty);
                }
            }
        }
    }
    if let Some(bare) = node.child_by_field_name("parameter") {
        params.push(text(bare, source).trim().to_owned());
    }
}

fn first_callback_identifier<'tree>(node: Syntax<'tree>) -> Option<Syntax<'tree>> {
    let param = node
        .child_by_field_name("parameter")
        .or_else(|| node.child_by_field_name("parameters")?.named_child(0))?;
    if param.kind() == "identifier" {
        Some(param)
    } else {
        param
            .child_by_field_name("name")
            .or_else(|| param.child_by_field_name("pattern"))
            .filter(|n| n.kind() == "identifier")
    }
}

fn collect_callback_param_types(
    javascript: bool,
    node: Syntax<'_>,
    source: &str,
    file: &FileContext,
    param_types: &mut BTreeMap<String, String>,
) {
    if !matches!(node.kind(), "arrow_function" | "function_expression") {
        return;
    }
    if !javascript {
        if let (Some(parameter), Some(element)) = (
            first_callback_identifier(node),
            array_callback_element(node, source, file),
        ) {
            param_types.insert(text(parameter, source).to_owned(), element.to_owned());
        }
    }
    if let Some(event) = dom_event_callback_parameter(node, source, file) {
        param_types
            .entry(event.to_owned())
            .or_insert_with(|| "Event".to_owned());
        return;
    }
    for rule in &file.rules.syntax_rules {
        let manifests::syntax::SyntaxOperation::ReceiverType { receiver } = &rule.operation else {
            continue;
        };
        collect_configured_callback_parameters(node, source, receiver, param_types);
    }
}

fn extract_param_types_with_documented(
    javascript: bool,
    node: Syntax<'_>,
    source: &str,
    file: &FileContext,
    documented: &BTreeMap<String, String>,
) -> (BTreeMap<String, String>, Vec<String>) {
    let (mut param_types, mut params) = (BTreeMap::new(), Vec::new());
    collect_declared_parameters(node, source, documented, &mut param_types, &mut params);
    collect_callback_param_types(javascript, node, source, file, &mut param_types);
    (param_types, params)
}

fn resolve_local_object<'a>(
    javascript: bool,
    node: Syntax<'a>,
    source: &str,
    file: &FileContext,
) -> Option<Syntax<'a>> {
    if !javascript && matches!(node.kind(), "pair" | "method_definition") {
        node.parent()
            .and_then(|object| projected_object(object, source, &file.rules))
    } else if javascript
        || node.parent().is_some_and(|object| {
            projected_members_object(
                object,
                source,
                &file.rules.syntax_rules,
                file.rules.has_factory_members,
            ) || configured_projection_object(
                object,
                source,
                &file.rules.syntax_rules,
                file.rules.has_object_call_definitions,
            )
        })
    {
        if node.kind() == "pair" {
            node.parent().and_then(|object| {
                same_object_prepared(
                    object,
                    source,
                    &file.rules.syntax_rules,
                    file.rules.has_factory_members,
                    file.rules.has_object_call_definitions,
                )
            })
        } else {
            same_object_receiver(node, source, &file.rules)
        }
    } else {
        None
    }
}

fn resolve_receiver_and_static(
    node: Syntax<'_>,
    source: &str,
    is_method_node: bool,
    prototype_method: Option<(&str, &str)>,
    lexical_this: Option<(Syntax<'_>, Syntax<'_>)>,
    lexical_prototype: Option<&str>,
    file: &FileContext,
) -> (Option<String>, Option<bool>, Option<bool>) {
    if is_method_node {
        let receiver_type = method_owner(node)
            .and_then(|o| o.child_by_field_name("name"))
            .map(|n| text(n, source).trim().to_owned());
        // A value namespace is called through its own binding, like a static member.
        let is_static = node
            .parent()
            .is_some_and(|object| is_value_namespace(object, source, Some(file)))
            || has_static_child(node)
            || (0..node.child_count()).any(|i| {
                node.child(i)
                    .is_some_and(|c| text(c, source).trim() == "static")
            });
        return (receiver_type, Some(true), Some(is_static));
    }
    if let Some((owner, _)) = prototype_method {
        return (Some(owner.to_owned()), Some(true), Some(false));
    }
    if let Some((method, class)) = lexical_this {
        let receiver_type = class
            .child_by_field_name("name")
            .map(|name| text(name, source).trim().to_owned());
        return (receiver_type, None, Some(has_static_child(method)));
    }
    if let Some(owner) = lexical_prototype {
        return (Some(owner.to_owned()), None, Some(false));
    }
    if node.kind() == "enum_assignment"
        || (node.kind() == "property_identifier"
            && node
                .parent()
                .is_some_and(|parent| parent.kind() == "enum_body"))
    {
        return (None, None, Some(true));
    }
    if node.kind() == "field_definition" {
        return (None, None, Some(has_static_child(node)));
    }
    (None, None, None)
}

fn resolve_member_visibility(
    javascript: bool,
    node: Syntax<'_>,
    source: &str,
    is_method_node: bool,
) -> (Option<bool>, Option<String>) {
    if javascript || (!is_method_node && node.kind() != "field_definition") {
        return (None, None);
    }
    let mut cursor = node.walk();
    let modifier = node.named_children(&mut cursor).find_map(|child| {
        (child.kind() == "accessibility_modifier")
            .then(|| text(child, source).trim())
            .filter(|m| matches!(*m, "private" | "protected"))
            .map(str::to_owned)
    });
    let is_hash_private = node
        .child_by_field_name("name")
        .or_else(|| node.child_by_field_name("property"))
        .is_some_and(|name| text(name, source).trim_start().starts_with('#'));
    let restricted = modifier.or_else(|| is_hash_private.then(|| "private".to_owned()));
    (Some(restricted.is_none()), restricted)
}

fn is_default_exported(
    node: &mut Syntax<'_>,
    source: &str,
    name: &str,
    file: &FileContext,
) -> bool {
    while let Some(parent) = node.parent() {
        if parent.kind() == "export_statement"
            && text(parent, source)
                .trim_start()
                .starts_with("export default")
        {
            return true;
        }
        if matches!(parent.kind(), "program" | "module") {
            return file
                .state
                .typescript()
                .is_some_and(|state| state.default_exports.contains(name));
        }
        if !matches!(
            parent.kind(),
            "variable_declarator"
                | "lexical_declaration"
                | "variable_declaration"
                | "export_statement"
        ) {
            break;
        }
        *node = parent;
    }
    false
}

fn interface_has_unmodeled_signatures(node: Syntax<'_>) -> bool {
    let Some(body) = node.child_by_field_name("body") else {
        return false;
    };
    let mut c = body.walk();
    let found = body.named_children(&mut c).any(|child| {
        matches!(
            child.kind(),
            "call_signature" | "construct_signature" | "index_signature"
        )
    });
    found
}

pub(super) fn metadata_with_documented(
    javascript: bool,
    mut node: Syntax<'_>,
    source: &str,
    name: &str,
    file: &FileContext,
    documented: BTreeMap<String, String>,
) -> SymbolMetadata {
    let (param_types, params) =
        extract_param_types_with_documented(javascript, node, source, file, &documented);
    let syntax = super::grammar::compiled_for_language(javascript, &node.language());
    let decorators = syntax
        .map(|syntax| {
            crate::ast::declarations::decorators(node, syntax)
                .into_iter()
                .map(|decorator| text(decorator, source).trim().to_owned())
                .collect()
        })
        .unwrap_or_default();
    let param_bindings = crate::ast::bindings::callable_param_bindings(node, source, syntax);
    let is_async = text(node, source).trim_start().starts_with("async ");
    // The declared annotation, kept whole (`Promise<Widget>`) where the flow return of an async or
    // Promise-returning callable is `Unknown`.
    let return_node = node.child_by_field_name("return_type");
    let return_annotation = return_node
        .and_then(|ty| ty.named_child(0))
        .map(|ty| text(ty, source).to_owned());
    let return_type = return_node.map(|ty| value_flow::type_annotations::named_type(ty, source));
    let is_method_node = matches!(node.kind(), "method_definition" | "method_signature");
    let local_object = resolve_local_object(javascript, node, source, file);
    let lexical_this = (node.kind() == "arrow_function")
        .then(|| lexical_this_method(node))
        .flatten();
    let prototype_method = javascript
        .then(|| prototype_assignment(node, source))
        .flatten();
    let lexical_prototype = (javascript && node.kind() == "arrow_function")
        .then(|| lexical_prototype_owner(node, source))
        .flatten();
    let (receiver_type, is_method, is_static) = resolve_receiver_and_static(
        node,
        source,
        is_method_node,
        prototype_method,
        lexical_this,
        lexical_prototype,
        file,
    );
    let is_ts_without_body = matches!(
        node.kind(),
        "function_declaration" | "method_definition" | "method_signature"
    ) && node.child_by_field_name("body").is_none();
    let is_overload = is_ts_without_body;
    let is_stub = is_ts_without_body;
    let is_optional = !javascript
        && matches!(node.kind(), "method_signature" | "property_signature")
        && crate::ast::mutation::has_optional_marker(node, "?");
    let has_unmodeled_signatures = !javascript
        && node.kind() == "interface_declaration"
        && interface_has_unmodeled_signatures(node);
    let (member_is_public, restricted_visibility) =
        resolve_member_visibility(javascript, node, source, is_method_node);
    let default_export = is_default_exported(&mut node, source, name, file);
    SymbolMetadata {
        return_type,
        return_annotation,
        params,
        param_bindings,
        param_types,
        default_export,
        decorators,
        is_async,
        receiver_name: if local_object.is_some()
            || lexical_this.is_some()
            || lexical_prototype.is_some()
            || (is_method == Some(true) && node.kind() != "arrow_function")
        {
            Some("this".into())
        } else {
            None
        },
        receiver: local_object
            .map(|object| object_marker(object, source, &file.rules.syntax_rules)),
        object_ownership: local_object
            .and_then(|object| factory_ownership(object, source, &file.rules.syntax_rules)),
        receiver_type,
        is_method,
        is_static,
        is_overload,
        is_stub,
        is_optional,
        has_unmodeled_signatures,
        is_public: member_is_public,
        restricted_visibility,
        ..Default::default()
    }
}

/// Plain identifier name of a formal parameter (also reads typed/defaulted wrappers).
fn identifier_name(parameter: Syntax<'_>, source: &str) -> Option<String> {
    let mut cursor = parameter.walk();
    parameter
        .child_by_field_name("pattern")
        .or_else(|| parameter.child_by_field_name("name"))
        .or_else(|| (parameter.kind() == "identifier").then_some(parameter))
        .or_else(|| {
            parameter
                .named_children(&mut cursor)
                .find(|c| c.kind() == "identifier")
        })
        .filter(|node| node.kind() == "identifier")
        .map(|node| text(node, source).trim().to_owned())
}

/// One positional slot per formal parameter: the identifier, or the whole destructuring
/// pattern (a bare `{a, b}` / `[a, b]` is a single slot). The `this` pseudo-parameter is skipped.
fn slot(parameter: Syntax<'_>, name: Option<&String>, source: &str) -> Option<String> {
    let own = matches!(parameter.kind(), "object_pattern" | "array_pattern").then_some(parameter);
    let pattern = own.or_else(|| {
        ["pattern", "left"]
            .iter()
            .find_map(|field| parameter.child_by_field_name(field))
    });
    let pattern = pattern.map(|p| text(p, source).trim_start_matches("...").trim().to_owned());
    // The parameter's own pattern names the slot; the fallback identifier only stands in when it has none.
    pattern
        .or_else(|| name.cloned())
        .filter(|slot| slot != "this")
}

fn relate_class_heritage(
    ctx: &crate::languages::types::SyntaxContext<'_, '_>,
    heritage: Syntax<'_>,
    facts: &mut crate::models::Facts,
) {
    let (source, id, line) = (ctx.source, ctx.owner, ctx.line());
    let mut h = heritage.walk();
    let clauses: Vec<_> = heritage.named_children(&mut h).collect();
    let has_clauses = clauses
        .iter()
        .any(|c| c.kind() == "extends_clause" || c.kind() == "implements_clause");
    for clause in clauses {
        let kind = match clause.kind() {
            "extends_clause" => "inherits",
            "implements_clause" => "implements",
            _ if !has_clauses => {
                crate::ast::relations::reference(
                    facts,
                    id,
                    crate::ast::relations::type_name(
                        clause,
                        source,
                        super::grammar::TS_SPEC.type_wrappers,
                    ),
                    "inherits",
                    line,
                );
                continue;
            }
            _ => continue,
        };
        let mut t = clause.walk();
        for target in clause
            .named_children(&mut t)
            .filter(|n| n.kind() != "type_arguments")
        {
            crate::ast::relations::reference(
                facts,
                id,
                crate::ast::relations::type_name(
                    target,
                    source,
                    super::grammar::TS_SPEC.type_wrappers,
                ),
                kind,
                line,
            );
        }
    }
}

pub(super) fn relate_type_heritage(
    ctx: &crate::languages::types::SyntaxContext<'_, '_>,
    facts: &mut crate::models::Facts,
) {
    let mut c = ctx.node.walk();
    for child in ctx.node.named_children(&mut c) {
        match child.kind() {
            "class_heritage" => relate_class_heritage(ctx, child, facts),
            "extends_type_clause" => {
                let mut t = child.walk();
                for target in child.named_children(&mut t) {
                    let name = crate::ast::relations::type_name(
                        target,
                        ctx.source,
                        super::grammar::TS_SPEC.type_wrappers,
                    );
                    crate::ast::relations::reference(
                        facts,
                        ctx.owner,
                        name,
                        "inherits",
                        ctx.line(),
                    );
                }
            }
            _ => {}
        }
    }
}

pub(super) fn relate_signature_types(
    ctx: &crate::languages::types::SyntaxContext<'_, '_>,
    facts: &mut crate::models::Facts,
    syntax: &crate::languages::types::CompiledSyntaxGrammar,
    reserved_words: &[&str],
) {
    let mut record_type = |ty| {
        crate::ast::relations::type_references_with_value_queries(
            facts,
            ctx.owner,
            ty,
            ctx.source,
            (ctx.line(), ctx.offset),
            syntax,
            reserved_words,
        );
    };
    match ctx.kind() {
        "function_declaration"
        | "function_signature"
        | "method_definition"
        | "method_signature"
        | "arrow_function"
        | "function" => {
            if let Some(params) = ctx.node.child_by_field_name("parameters") {
                let mut c = params.walk();
                for param in params.named_children(&mut c) {
                    if let Some(ty) = param.child_by_field_name("type") {
                        record_type(ty);
                    }
                }
            }
            if let Some(ret) = ctx.node.child_by_field_name("return_type") {
                record_type(ret);
            }
        }
        "property_signature" | "field_definition" => {
            if let Some(ty) = ctx.node.child_by_field_name("type") {
                record_type(ty);
            }
        }
        "type_alias_declaration" => {
            if let Some(val) = ctx.node.child_by_field_name("value") {
                record_type(val);
            }
        }
        _ => {}
    }
}
