use crate::ast::syntax::{text, Syntax};
use crate::semantic::TypeExpr;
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
    if !value.is_empty()
        && value.split('.').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        })
    {
        TypeExpr::Named {
            name: value.to_owned(),
        }
    } else {
        TypeExpr::Unknown
    }
}

pub(in super::super) fn jsdoc(
    node: Syntax<'_>,
    source: &str,
) -> (BTreeMap<String, String>, Option<TypeExpr>, Option<TypeExpr>) {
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
    let Some(comment) = anchor
        .prev_named_sibling()
        .filter(|comment| comment.kind() == "comment")
    else {
        return (BTreeMap::new(), None, None);
    };
    let comment = text(comment, source);
    if !comment.starts_with("/**") || comment.len() > 8192 {
        return (BTreeMap::new(), None, None);
    }
    let mut parameters = BTreeMap::new();
    let mut duplicates = HashSet::new();
    let mut returned = None;
    let mut declared = None;
    let mut returns = 0;
    let mut types = 0;
    let mut invalid_parameters = false;
    for line in comment.lines() {
        let line = line
            .trim()
            .trim_start_matches("/**")
            .trim_start_matches('*')
            .trim();
        let (tag, rest) = if let Some(rest) = line.strip_prefix("@param ") {
            ("param", rest)
        } else if let Some(rest) = line
            .strip_prefix("@returns ")
            .or_else(|| line.strip_prefix("@return "))
        {
            ("return", rest)
        } else if let Some(rest) = line.strip_prefix("@type ") {
            ("type", rest)
        } else {
            continue;
        };
        if tag == "return" {
            returns += 1;
            if returns > 1 {
                returned = Some(TypeExpr::Unknown);
            }
        }
        if tag == "type" {
            types += 1;
            if types > 1 {
                declared = Some(TypeExpr::Unknown);
            }
        }
        let Some(rest) = rest.trim_start().strip_prefix('{') else {
            if tag == "param" {
                invalid_parameters = true;
            }
            continue;
        };
        let Some((ty, tail)) = rest.split_once('}') else {
            if tag == "param" {
                invalid_parameters = true;
            }
            continue;
        };
        let ty = ty.trim();
        if ty.is_empty()
            || !ty.split('.').all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
            })
        {
            match tag {
                "return" => returned = Some(TypeExpr::Unknown),
                "type" => declared = Some(TypeExpr::Unknown),
                _ => invalid_parameters = true,
            }
            continue;
        }
        if tag == "param" {
            let Some(name) = tail.split_whitespace().next().filter(|name| {
                name.chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
            }) else {
                continue;
            };
            if parameters.insert(name.to_owned(), ty.to_owned()).is_some() {
                duplicates.insert(name.to_owned());
            }
        } else if tag == "return" {
            if returns != 1 {
                returned = Some(TypeExpr::Unknown);
            } else {
                returned = Some(TypeExpr::Named {
                    name: ty.to_owned(),
                });
            }
        } else if types != 1 {
            declared = Some(TypeExpr::Unknown);
        } else {
            declared = Some(TypeExpr::Named {
                name: ty.to_owned(),
            });
        }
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
) -> Option<crate::semantic::CallableSignature> {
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
    if let Some(parameters) = root.child_by_field_name("parameters") {
        let mut cursor = parameters.walk();
        for parameter in parameters.named_children(&mut cursor) {
            if params.len() >= 128 {
                break;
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
            params.push(crate::semantic::CallableParameter {
                name,
                type_expr: param_ty,
                callback_params,
            });
        }
    }
    if !has_callback_param {
        return None;
    }
    let sig = crate::semantic::CallableSignature {
        has_receiver,
        params,
        return_type,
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
