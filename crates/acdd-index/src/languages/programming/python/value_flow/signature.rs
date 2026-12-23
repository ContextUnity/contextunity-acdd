//! Python callable signature extraction, implicit `*args`/`**kwargs` bindings, and `@classmethod` detection.

use super::annotations::{
    annotation, annotation_reference_positions, extract_python_callback_params,
};
use crate::ast::syntax::{field, text};
use crate::languages::support::value_flow_core::ValueFlowCollectorCore;
use crate::semantic::types::primitives::TypeMarker;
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
    field(parameter, source, "name").or_else(|| {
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

/// The type variable a synchronous function returns, proven by PEP 695 parameters or a
/// module-level `TypeVar` binding of the same name.
fn returned_type_variable<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    if text(node, source).starts_with("async ") {
        return None;
    }
    let name = text(node.child_by_field_name("return_type")?, source);
    let declared = node
        .child_by_field_name("type_parameters")
        .is_some_and(|parameters| {
            text(parameters, source)
                .trim_matches(['[', ']'])
                .split(',')
                .any(|parameter| parameter.trim() == name)
        });
    let mut module = node;
    while let Some(parent) = module.parent() {
        module = parent;
    }
    (declared
        || module.named_children(&mut module.walk()).any(|statement| {
            statement.named_child(0).is_some_and(|assignment| {
                field(assignment, source, "left") == Some(name)
                    && assignment
                        .child_by_field_name("right")
                        .and_then(|right| right.child_by_field_name("function"))
                        .is_some_and(|function| {
                            matches!(text(function, source), "TypeVar" | "typing.TypeVar")
                        })
            })
        }))
    .then_some(name)
}

/// `x: T` receives a value of `variable`; `cls: type[T]` receives its class.
fn annotated_variable_parameter(
    parameter: Node<'_>,
    source: &str,
    variable: &str,
) -> Option<TypeExpr> {
    let annotated = field(parameter, source, "type")?;
    let class = ["type[", "Type[", "typing.Type["]
        .iter()
        .find_map(|prefix| annotated.strip_prefix(prefix)?.strip_suffix(']'));
    let single = splat_parameter_constructor(parameter).is_none();
    TypeExpr::mark_parameter(variable, annotated, class, single)
}

pub(super) fn populate_callable_signature(
    node: Node<'_>,
    source: &str,
    receiver: Option<&str>,
    core: &mut ValueFlowCollectorCore,
) {
    // Outside a class a parameter named `cls` or `self` still takes an argument.
    let receiver = receiver.filter(|_| {
        std::iter::successors(node.parent(), |parent| parent.parent())
            .find(|parent| parent.kind() != "decorated_definition" && parent.kind() != "block")
            .is_some_and(|parent| parent.kind() == "class_definition")
    });
    let mut sig_params = Vec::new();
    let variable = returned_type_variable(node, source);
    if let Some(parameters) = node.child_by_field_name("parameters") {
        let mut cursor = parameters.walk();
        for (idx, parameter) in parameters.named_children(&mut cursor).enumerate() {
            if (idx == 0 && receiver.is_some())
                || matches!(
                    parameter.kind(),
                    "positional_separator" | "keyword_separator"
                )
            {
                continue;
            }
            let mut param = collect_callable_parameter(node, parameter, source, core);
            if let Some(marked) = variable
                .and_then(|variable| annotated_variable_parameter(parameter, source, variable))
            {
                param.type_expr = marked;
            }
            if sig_params.len() < 128 {
                sig_params.push(param);
            }
        }
    }
    if let Some(ret) = node.child_by_field_name("return_type") {
        annotation_reference_positions(ret, source, core.facts_mut());
    }
    if variable.is_none() && !sig_params.iter().any(|p| !p.callback_params.is_empty()) {
        return;
    }
    let sig = CallableSignature {
        has_receiver: receiver.is_some(),
        params: sig_params,
        return_type: variable
            .map(|variable| TypeExpr::mark_name(TypeMarker::Variable, variable))
            .or_else(|| {
                node.child_by_field_name("return_type")
                    .map(|ret| annotation(ret, source))
            }),
    };
    if sig.valid() {
        core.facts_mut().callable_signature = Some(sig);
    }
}
