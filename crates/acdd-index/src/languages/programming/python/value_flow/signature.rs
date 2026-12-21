//! Python callable signature extraction, implicit `*args`/`**kwargs` bindings, and `@classmethod` detection.

use super::annotations::{
    annotation, annotation_reference_positions, extract_python_callback_params,
};
use crate::ast::syntax::text;
use crate::languages::support::value_flow_core::ValueFlowCollectorCore;
use crate::semantic::types::{
    model::{CallableParameter, CallableSignature, CollectionElementFact, ValueExpr},
    primitives::{SourcePosition, TypeExpr},
};
use tree_sitter::Node;

pub(super) fn parameter_name<'a>(parameter: Node<'_>, source: &'a str) -> Option<&'a str> {
    if parameter.kind() == "identifier" {
        return Some(text(parameter, source));
    }
    if matches!(
        parameter.kind(),
        "list_splat_pattern" | "dictionary_splat_pattern"
    ) {
        return parameter
            .named_child(0)
            .filter(|n| n.kind() == "identifier")
            .map(|n| text(n, source));
    }
    crate::ast::syntax::field(parameter, source, "name").or_else(|| {
        parameter.named_child(0).and_then(|n| match n.kind() {
            "identifier" => Some(text(n, source)),
            "list_splat_pattern" | "dictionary_splat_pattern" => n
                .named_child(0)
                .filter(|inner| inner.kind() == "identifier")
                .map(|inner| text(inner, source)),
            _ => None,
        })
    })
}

fn splat_parameter_constructor(parameter: Node<'_>) -> Option<&'static str> {
    let target = match parameter.kind() {
        "list_splat_pattern" => parameter,
        "dictionary_splat_pattern" => parameter,
        "typed_parameter" => parameter.named_child(0)?,
        _ => return None,
    };
    match target.kind() {
        "list_splat_pattern" => Some("tuple"),
        "dictionary_splat_pattern" => Some("dict"),
        _ => None,
    }
}

pub(super) fn is_classmethod_only_decorated(node: Node<'_>, source: &str) -> bool {
    let Some(parent) = node.parent().filter(|p| p.kind() == "decorated_definition") else {
        return false;
    };
    let in_class = parent.parent().is_some_and(|p| {
        p.kind() == "block" && p.parent().is_some_and(|g| g.kind() == "class_definition")
    });
    if !in_class {
        return false;
    }
    let mut cursor = parent.walk();
    let mut decorators = parent
        .named_children(&mut cursor)
        .filter(|child| child.kind() == "decorator");
    let Some(first) = decorators.next() else {
        return false;
    };
    if decorators.next().is_some() {
        return false;
    }
    let raw = text(first, source).trim();
    raw.strip_prefix('@').map(str::trim) == Some("classmethod")
}

pub(super) fn push_collection_element_if_list(
    core: &mut ValueFlowCollectorCore,
    name: &str,
    position: SourcePosition,
    parsed: &TypeExpr,
) {
    if let TypeExpr::Applied { base, args } = parsed {
        if matches!(base.as_str(), "list" | "List" | "Sequence" | "Iterable") && args.len() == 1 {
            core.facts_mut().push(CollectionElementFact {
                name: name.to_owned(),
                position,
                element_type: args[0].clone(),
            });
        }
    }
}

fn collect_callable_parameter(
    node: Node<'_>,
    parameter: Node<'_>,
    source: &str,
    core: &mut ValueFlowCollectorCore,
) -> CallableParameter {
    let param_name = parameter_name(parameter, source);
    let splat_ctor = splat_parameter_constructor(parameter);
    if let (Some(name), Some(ctor)) = (param_name, splat_ctor) {
        let pos = crate::languages::types::source_start(parameter);
        core.push_binding(
            name.to_owned(),
            pos,
            ValueExpr::Construct {
                callee: ctor.to_owned(),
            },
            false,
        );
    }
    let (type_expr, callback_params) =
        parameter
            .child_by_field_name("type")
            .map_or((TypeExpr::Unknown, Vec::new()), |ty| {
                annotation_reference_positions(ty, source, core.facts_mut());
                let parsed = annotation(ty, source);
                if splat_ctor.is_none() {
                    if let Some(name) = param_name {
                        push_collection_element_if_list(
                            core,
                            name,
                            crate::languages::types::source_start(node),
                            &parsed,
                        );
                    }
                }
                (parsed, extract_python_callback_params(ty, source))
            });
    CallableParameter {
        name: param_name.map(str::to_owned),
        type_expr,
        callback_params,
    }
}

pub(super) fn populate_callable_signature(
    node: Node<'_>,
    source: &str,
    receiver: Option<&str>,
    core: &mut ValueFlowCollectorCore,
) {
    let mut sig_params = Vec::new();
    if let Some(parameters) = node.child_by_field_name("parameters") {
        let mut cursor = parameters.walk();
        for (idx, parameter) in parameters.named_children(&mut cursor).enumerate() {
            if idx == 0 && receiver.is_some() {
                continue;
            }
            let param = collect_callable_parameter(node, parameter, source, core);
            if sig_params.len() < 128 {
                sig_params.push(param);
            }
        }
    }
    if let Some(ret) = node.child_by_field_name("return_type") {
        annotation_reference_positions(ret, source, core.facts_mut());
    }
    if !sig_params.iter().any(|p| !p.callback_params.is_empty()) {
        return;
    }
    let sig = CallableSignature {
        has_receiver: receiver.is_some(),
        params: sig_params,
        return_type: node
            .child_by_field_name("return_type")
            .map(|ret| annotation(ret, source)),
    };
    if sig.valid() {
        core.facts_mut().callable_signature = Some(sig);
    }
}
