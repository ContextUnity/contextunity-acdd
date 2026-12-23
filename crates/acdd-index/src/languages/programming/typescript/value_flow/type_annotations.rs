use crate::ast::syntax::{field, text, Syntax};
use crate::semantic::types::primitives::{TypeExpr, TypeMarker};
use std::collections::{BTreeMap, HashSet};

pub(in super::super) fn single_non_null_union_member<'t>(
    union_node: Syntax<'t>,
    source: &str,
) -> Option<Syntax<'t>> {
    let mut cursor = union_node.walk();
    let non_null: Vec<_> = union_node
        .named_children(&mut cursor)
        .filter(|child| {
            let txt = text(*child, source).trim();
            !matches!(txt, "null" | "undefined" | "void")
                && !matches!(child.kind(), "null_type" | "undefined_type" | "void_type")
        })
        .collect();
    (non_null.len() == 1).then(|| non_null[0])
}

pub(crate) fn named_type(node: Syntax<'_>, source: &str) -> TypeExpr {
    type_expr(node, source, 0)
}

fn type_expr(node: Syntax<'_>, source: &str, depth: usize) -> TypeExpr {
    if depth >= crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH {
        return TypeExpr::Unknown;
    }
    if node.kind() == "type_predicate_annotation" {
        return guard_type(node, source, depth);
    }
    if node.kind() == "type_annotation" {
        let mut cursor = node.walk();
        return node
            .named_children(&mut cursor)
            .next()
            .map_or(TypeExpr::Unknown, |child| {
                type_expr(child, source, depth + 1)
            });
    }
    if node.kind() == "generic_type" {
        let (Some(base), Some(arguments)) = (
            node.child_by_field_name("name"),
            node.child_by_field_name("type_arguments"),
        ) else {
            return TypeExpr::Unknown;
        };
        let TypeExpr::Named { name: base } = type_expr(base, source, depth + 1) else {
            return TypeExpr::Unknown;
        };
        let mut cursor = arguments.walk();
        let mut args = Vec::new();
        for argument in arguments.named_children(&mut cursor) {
            if args.len() >= 16 {
                return TypeExpr::Unknown;
            }
            args.push(type_expr(argument, source, depth + 1));
        }
        return if args.is_empty() {
            TypeExpr::Unknown
        } else {
            TypeExpr::Applied { base, args }
        };
    }
    if node.kind() == "array_type" {
        let mut cursor = node.walk();
        return node
            .named_children(&mut cursor)
            .next()
            .map_or(TypeExpr::Unknown, |element| TypeExpr::Applied {
                base: "Array".into(),
                args: vec![type_expr(element, source, depth + 1)],
            });
    }
    if node.kind() == "union_type" {
        return single_non_null_union_member(node, source).map_or(TypeExpr::Unknown, |inner| {
            type_expr(inner, source, depth + 1)
        });
    }
    let value = text(node, source).trim().trim_start_matches(':').trim();
    if is_identifier_path(value) {
        TypeExpr::Named {
            name: value.to_owned(),
        }
    } else {
        TypeExpr::Unknown
    }
}

/// `x is T` guards only its first parameter, the argument a narrowing call passes.
fn guard_type(annotation: Syntax<'_>, source: &str, depth: usize) -> TypeExpr {
    let guarded = annotation.named_child(0).and_then(|predicate| {
        let first = annotation
            .parent()?
            .child_by_field_name("parameters")?
            .named_child(0)?
            .child_by_field_name("pattern")?;
        let name = predicate.child_by_field_name("name")?;
        (text(name, source) == text(first, source))
            .then(|| predicate.child_by_field_name("type"))?
    });
    guarded.map_or(TypeExpr::Unknown, |guarded| {
        TypeExpr::mark(TypeMarker::Narrows, type_expr(guarded, source, depth + 1))
    })
}

/// The declared type parameter a synchronous function returns.
fn returned_type_variable<'a>(root: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    let mut cursor = root.walk();
    if root.kind() == "generator_function_declaration"
        || root
            .children(&mut cursor)
            .any(|child| child.kind() == "async")
    {
        return None;
    }
    let name = text(
        root.child_by_field_name("return_type")?.named_child(0)?,
        source,
    );
    let parameters = root.child_by_field_name("type_parameters")?;
    let mut cursor = parameters.walk();
    let declared = parameters
        .named_children(&mut cursor)
        .filter_map(|parameter| parameter.child_by_field_name("name"))
        .any(|parameter| text(parameter, source) == name);
    declared.then_some(name)
}

/// `x: T` receives a value of `variable`; `cls: new () => T` receives its class.
fn declared_variable_parameter(
    parameter: Syntax<'_>,
    source: &str,
    variable: &str,
) -> Option<TypeExpr> {
    let annotated = parameter.child_by_field_name("type")?.named_child(0)?;
    let single = parameter
        .child_by_field_name("pattern")
        .is_some_and(|pattern| pattern.kind() == "identifier");
    let constructed = (annotated.kind() == "constructor_type")
        .then(|| field(annotated, source, "type"))
        .flatten();
    TypeExpr::mark_parameter(variable, text(annotated, source), constructed, single)
}

fn is_identifier(value: &str) -> bool {
    value
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

fn is_identifier_path(value: &str) -> bool {
    value
        .split('.')
        .all(|part| !part.is_empty() && is_identifier(part))
}

fn parse_jsdoc_braced_type(rest: &str) -> Option<(Option<&str>, TypeExpr, &str)> {
    let (ty, tail) = rest.trim_start().strip_prefix('{')?.split_once('}')?;
    let ty = ty.trim();
    let valid = is_identifier_path(ty).then_some(ty);
    let expr = valid.map_or(TypeExpr::Unknown, |name| TypeExpr::Named {
        name: name.to_owned(),
    });
    Some((valid, expr, tail))
}

fn leading_jsdoc_comment<'a>(node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    let mut anchor = node;
    while let Some(parent) = anchor.parent().filter(|parent| {
        matches!(
            parent.kind(),
            "export_statement"
                | "variable_declarator"
                | "lexical_declaration"
                | "variable_declaration"
        )
    }) {
        anchor = parent;
    }
    let comment = anchor
        .prev_named_sibling()
        .filter(|comment| comment.kind() == "comment")?;
    let comment = text(comment, source);
    (comment.starts_with("/**") && comment.len() <= 8192).then_some(comment)
}

pub(in super::super) fn jsdoc(
    node: Syntax<'_>,
    source: &str,
) -> (BTreeMap<String, String>, Option<TypeExpr>, Option<TypeExpr>) {
    let Some(comment) = leading_jsdoc_comment(node, source) else {
        return (BTreeMap::new(), None, None);
    };
    let mut parameters = BTreeMap::new();
    let mut duplicates = HashSet::new();
    let (mut returned, mut declared) = (None, None);
    let (mut returns, mut types) = (0, 0);
    let mut invalid_parameters = false;
    for line in comment.lines() {
        let line = line
            .trim()
            .trim_start_matches("/**")
            .trim_start_matches('*')
            .trim();
        if let Some(rest) = line.strip_prefix("@param ") {
            let typed = parse_jsdoc_braced_type(rest).and_then(|(ty, _, tail)| ty.zip(Some(tail)));
            let Some((ty, tail)) = typed else {
                invalid_parameters = true;
                continue;
            };
            let Some(name) = tail
                .split_whitespace()
                .next()
                .filter(|name| is_identifier(name))
            else {
                continue;
            };
            if parameters.insert(name.to_owned(), ty.to_owned()).is_some() {
                duplicates.insert(name.to_owned());
            }
        } else if let Some(rest) = line
            .strip_prefix("@returns ")
            .or_else(|| line.strip_prefix("@return "))
        {
            returns += 1;
            if let Some((_, expr, _)) = parse_jsdoc_braced_type(rest) {
                returned = Some(expr);
            }
        } else if let Some(rest) = line.strip_prefix("@type ") {
            types += 1;
            if let Some((_, expr, _)) = parse_jsdoc_braced_type(rest) {
                declared = Some(expr);
            }
        }
    }
    // Repeated `@returns` / `@type` tags make the annotation ambiguous.
    if returns > 1 {
        returned = Some(TypeExpr::Unknown);
    }
    if types > 1 {
        declared = Some(TypeExpr::Unknown);
    }
    for duplicate in duplicates {
        parameters.remove(&duplicate);
    }
    if invalid_parameters {
        parameters.clear();
    }
    (parameters, returned, declared)
}

pub(super) fn extract_ts_callable_signature(
    root: Syntax<'_>,
    source: &str,
    return_type: Option<TypeExpr>,
) -> Option<crate::semantic::types::model::CallableSignature> {
    if !matches!(
        root.kind(),
        "function_declaration"
            | "function_expression"
            | "arrow_function"
            | "method_definition"
            | "method_signature"
            | "generator_function_declaration"
    ) {
        return None;
    }
    let has_receiver = matches!(root.kind(), "method_definition" | "method_signature");
    let mut params = Vec::new();
    let mut has_callback_param = false;
    let mut variable = returned_type_variable(root, source);
    if let Some(parameters) = root.child_by_field_name("parameters") {
        let mut cursor = parameters.walk();
        for parameter in parameters.named_children(&mut cursor) {
            if params.len() >= 128 {
                break;
            }
            // `this: T` types the receiver and takes no argument position.
            if parameter
                .child_by_field_name("pattern")
                .is_some_and(|pattern| pattern.kind() == "this")
            {
                variable = variable.filter(|variable| {
                    declared_variable_parameter(parameter, source, variable).is_none()
                });
                continue;
            }
            let name = parameter
                .child_by_field_name("pattern")
                .or_else(|| parameter.child_by_field_name("name"))
                .or_else(|| (parameter.kind() == "identifier").then_some(parameter))
                .filter(|node| node.kind() == "identifier")
                .map(|node| text(node, source).trim().to_owned());
            let mut callback_params = Vec::new();
            let param_ty = parameter
                .child_by_field_name("type")
                .map(|annotation| {
                    callback_params = extract_ts_function_type_params(annotation, source);
                    if !callback_params.is_empty() {
                        has_callback_param = true;
                    }
                    named_type(annotation, source)
                })
                .unwrap_or(TypeExpr::Unknown);
            params.push(crate::semantic::types::model::CallableParameter {
                name,
                type_expr: variable
                    .and_then(|variable| declared_variable_parameter(parameter, source, variable))
                    .unwrap_or(param_ty),
                callback_params,
            });
        }
    }
    if !has_callback_param && variable.is_none() {
        return None;
    }
    let sig = crate::semantic::types::model::CallableSignature {
        has_receiver,
        params,
        return_type: variable
            .map(|variable| TypeExpr::mark_name(TypeMarker::Variable, variable))
            .or(return_type),
    };
    sig.valid().then_some(sig)
}

fn extract_ts_function_type_params(annotation: Syntax<'_>, source: &str) -> Vec<TypeExpr> {
    let mut target = annotation;
    if target.kind() == "type_annotation" {
        let mut cursor = target.walk();
        let Some(inner) = target.named_children(&mut cursor).next() else {
            return Vec::new();
        };
        target = inner;
    }
    if target.kind() != "function_type" {
        return Vec::new();
    }
    let Some(parameters) = target.child_by_field_name("parameters") else {
        return Vec::new();
    };
    let mut cursor = parameters.walk();
    let mut out = Vec::new();
    for parameter in parameters.named_children(&mut cursor) {
        if out.len() >= 32 {
            break;
        }
        let ty = parameter
            .child_by_field_name("type")
            .map_or(TypeExpr::Unknown, |node| named_type(node, source));
        out.push(ty);
    }
    out
}
