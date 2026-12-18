//! Call-expression evaluation: payload constructors, generic deserializers, and receiver-method
//! projections (`map`/`and_then` adapters, string fallbacks, receiver-member projections).

use super::super::paths::callee_name;
use super::super::types::type_expr;
use super::closures::{closure_projection_args, closure_projection_expr};
use crate::ast::syntax::text;
use crate::semantic::types::model::RustProjection;
use crate::semantic::types::{
    model::{CallSiteEvidence, ValueExpr},
    primitives::{SourcePosition, TypeExpr},
};
use tree_sitter::Node;

fn has_string_literal_first_arg(node: Node<'_>, expected_argc: usize) -> bool {
    node.child_by_field_name("arguments")
        .filter(|args| args.named_child_count() == expected_argc)
        .and_then(|args| args.named_child(0))
        .is_some_and(|arg| matches!(arg.kind(), "string_literal" | "raw_string_literal"))
}

fn single_arg_node(call: Node<'_>) -> Option<Node<'_>> {
    call.child_by_field_name("arguments")
        .filter(|args| args.named_child_count() == 1)
        .and_then(|args| args.named_child(0))
}

fn is_identity_some_closure(arg: Node<'_>, source: &str) -> bool {
    (|| -> Option<bool> {
        let params = arg.child_by_field_name("parameters")?;
        let parameter = params
            .named_child(0)
            .filter(|_| params.named_child_count() == 1)?;
        if parameter.kind() != "identifier" {
            return None;
        }
        let body = arg.child_by_field_name("body")?;
        let function = body.child_by_field_name("function")?;
        let args = body.child_by_field_name("arguments")?;
        let value = args
            .named_child(0)
            .filter(|_| args.named_child_count() == 1)?;
        Some(
            body.kind() == "call_expression"
                && text(function, source) == "Some"
                && value.kind() == "identifier"
                && text(value, source) == text(parameter, source),
        )
    })()
    .unwrap_or(false)
}

fn is_filter_map_ok_arg(node: Node<'_>, source: &str) -> bool {
    single_arg_node(node).is_some_and(|arg| {
        if arg.kind() != "closure_expression" {
            return matches!(
                text(arg, source).trim(),
                "Result::ok" | "std::result::Result::ok" | "core::result::Result::ok"
            );
        }
        (|| -> Option<()> {
            let params = arg.child_by_field_name("parameters")?;
            let parameter = params
                .named_child(0)
                .filter(|_| params.named_child_count() == 1)?;
            let body = arg.child_by_field_name("body")?;
            let function = body.child_by_field_name("function")?;
            let args = body.child_by_field_name("arguments")?;
            let receiver = function.child_by_field_name("value")?;
            let field = function.child_by_field_name("field")?;
            (parameter.kind() == "identifier"
                && receiver.kind() == "identifier"
                && text(parameter, source) == text(receiver, source)
                && text(field, source) == "ok"
                && args.named_child_count() == 0)
                .then_some(())
        })()
        .is_some()
    })
}

/// Receiver methods whose result keeps the receiver's value shape; the Rust profile's projection facts.
const PROJECTION_MEMBERS: &[&str] = &[
    "unwrap",
    "expect",
    "ok",
    "err",
    "as_ref",
    "as_mut",
    "as_deref",
    "as_deref_mut",
    "cloned",
    "copied",
    "clone",
    "iter",
    "iter_mut",
    "into_iter",
    "par_iter",
    "par_iter_mut",
    "into_par_iter",
    "next",
    "map",
    "map_or",
    "map_or_else",
    "map_err",
    "filter_map",
    "flat_map",
    "flatten",
    "inspect",
    "inspect_err",
    "fuse",
    "as_slice",
    "query_row",
    "enumerate",
    "filter",
    "filter_entry",
    "take",
    "skip",
    "step_by",
    "zip",
    "chain",
    "rev",
    "peekable",
    "collect",
    "trim",
    "trim_start",
    "trim_end",
    "trim_matches",
    "trim_start_matches",
    "trim_end_matches",
    "strip_prefix",
    "strip_suffix",
    "replace",
    "replacen",
    "to_lowercase",
    "to_uppercase",
    "repeat",
    "rsplit",
    "rsplitn",
    "splitn",
    "split_whitespace",
    "split_once",
    "rsplit_once",
    "find",
    "rfind",
    "args",
    "to_owned",
    "to_string",
    "into_owned",
    "into_bytes",
    "into_inner",
    "file_type",
    "elapsed",
    "prefix",
    "suffix",
    "tempdir",
    "tempdir_in",
    "tempfile",
    "tempfile_in",
    "head",
    "peel_to_commit",
    "peel_to_tree",
    "tree",
    "index",
    "path",
    "depth",
    "timestamp",
    "into",
    "as_bytes",
    "lines",
    "split",
    "split_inclusive",
    "split_terminator",
    "rsplit_terminator",
    "split_first",
    "split_last",
    "chars",
    "char_indices",
    "bytes",
    "join",
    "to_str",
    "to_string_lossy",
    "to_path_buf",
    "as_path",
    "as_os_str",
    "with_extension",
    "with_file_name",
    "components",
    "ancestors",
    "canonicalize",
    "file_name",
    "extension",
    "current_dir",
    "output",
    "status",
    "get",
    "get_mut",
    "get_ref",
    "get_or_insert",
    "get_or_insert_with",
    "get_or_init",
    "first",
    "first_mut",
    "last",
    "last_mut",
    "pop",
    "pop_front",
    "pop_back",
    "front",
    "back",
    "remove",
    "swap_remove",
    "shift_remove",
    "insert",
    "get_key_value",
    "entry",
    "keys",
    "values",
    "values_mut",
    "into_keys",
    "into_values",
    "or_insert",
    "or_insert_with",
    "or_insert_with_key",
    "or_default",
    "lock",
    "try_lock",
    "read",
    "try_read",
    "write",
    "try_write",
    "borrow",
    "try_borrow",
    "borrow_mut",
    "try_borrow_mut",
    "get_or_try_init",
    "as_str",
    "as_table",
    "as_integer",
    "as_float",
    "as_array",
    "as_array_mut",
    "as_object",
    "as_object_mut",
    "as_u64",
    "as_i64",
    "as_bool",
    "arg",
    "and_then",
    "or",
    "or_else",
    "and",
    "transpose",
    "ok_or",
    "ok_or_else",
    "unwrap_or",
    "unwrap_or_else",
    "unwrap_or_default",
    "prepare",
    "prepare_cached",
    "transaction",
    "unchecked_transaction",
    "transaction_with_behavior",
    "query",
    "parse",
    "parse_with",
    "child",
    "named_child",
    "child_by_field_name",
    "parent",
    "next_sibling",
    "prev_sibling",
    "next_named_sibling",
    "prev_named_sibling",
    "children",
    "named_children",
    "context",
    "with_context",
    "rposition",
    "then",
    "then_some",
    "then_with",
    "partition",
    "try_fold",
    "try_for_each",
    "find_map",
    "file_stem",
    "metadata",
    "symlink_metadata",
    "open",
    "create",
    "append",
    "truncate",
    "create_new",
    "mode",
    "custom_flags",
    "cmp",
    "partial_cmp",
    "checked_add",
    "checked_sub",
    "checked_mul",
    "checked_div",
    "checked_rem",
    "saturating_add",
    "saturating_sub",
    "as_file",
    "permissions",
    "is_ok_and",
    "is_err_and",
    "is_some",
    "is_none",
    "is_ok",
    "is_err",
    "is_empty",
    "is_some_and",
    "is_none_or",
    "next_if",
    "next_if_eq",
];

fn map_function_projection(function: &str) -> Option<RustProjection> {
    Some(match function {
        "str::trim" | "str::trim_start" | "str::trim_end" | "String::as_str" => {
            RustProjection::MapTrim
        }
        "str::to_owned"
        | "str::to_string"
        | "ToOwned::to_owned"
        | "ToString::to_string"
        | "Into::into"
        | "String::from" => RustProjection::MapString,
        "Value::as_str" | "serde_json::Value::as_str" | "toml::Value::as_str" => {
            RustProjection::MapAsStr
        }
        "Value::as_u64" | "serde_json::Value::as_u64" => RustProjection::MapU64,
        "toml::Value::as_integer" | "Value::as_i64" | "serde_json::Value::as_i64" => {
            RustProjection::MapI64
        }
        "toml::Value::as_bool" | "Value::as_bool" | "serde_json::Value::as_bool" => {
            RustProjection::MapBool
        }
        "Path::to_str"
        | "std::path::Path::to_str"
        | "OsStr::to_str"
        | "std::ffi::OsStr::to_str" => RustProjection::MapPathStr,
        "Path::to_path_buf" | "std::path::Path::to_path_buf" => RustProjection::MapPathBuf,
        "Clone::clone" => RustProjection::MapCloned,
        "Value::as_array"
        | "Value::as_array_mut"
        | "serde_json::Value::as_array"
        | "serde_json::Value::as_array_mut" => RustProjection::MapArray,
        "Value::as_object"
        | "Value::as_object_mut"
        | "serde_json::Value::as_object"
        | "serde_json::Value::as_object_mut" => RustProjection::MapObject,
        "toml::Value::as_table" => RustProjection::MapTomlTable,
        _ => return None,
    })
}

fn call_field_expression_expr(
    node: Node<'_>,
    function: Node<'_>,
    source: &str,
    kid: &dyn Fn(Node<'_>) -> ValueExpr,
) -> Option<ValueExpr> {
    let receiver = function.child_by_field_name("value")?;
    let member = text(function.child_by_field_name("field")?, source);
    let arg = single_arg_node(node);
    let projection = match member {
        "and_then"
            if arg.is_some_and(|arg| {
                arg.kind() == "closure_expression" && is_identity_some_closure(arg, source)
            }) =>
        {
            Some(RustProjection::IdentitySome)
        }
        "filter_map" if is_filter_map_ok_arg(node, source) => Some(RustProjection::FilterMapOk),
        "unwrap_or" if has_string_literal_first_arg(node, 1) => Some(RustProjection::UnwrapOrStr),
        "map_or" if has_string_literal_first_arg(node, 2) => Some(RustProjection::MapOrStr),
        "map" | "and_then" => arg.and_then(|arg| map_function_projection(text(arg, source).trim())),
        "get" if arg.is_some_and(|arg| arg.kind() == "range_expression") => {
            Some(RustProjection::GetRange)
        }
        _ => None,
    };
    if let Some(operation) = projection {
        let inner = kid(receiver);
        return Some(if matches!(inner, ValueExpr::Unknown) {
            ValueExpr::Unknown
        } else {
            ValueExpr::RustProject {
                value: Box::new(inner),
                operation,
            }
        });
    }
    if let Some(projected) = closure_projection_expr(node, member, receiver, source, kid) {
        return Some(projected);
    }
    if !PROJECTION_MEMBERS.contains(&member) {
        return None;
    }
    let inner = kid(receiver);
    Some(if matches!(inner, ValueExpr::Unknown) {
        ValueExpr::Unknown
    } else {
        ValueExpr::Project {
            value: Box::new(inner),
            member: member.to_owned(),
        }
    })
}

fn extract_generic_call_args<'a>(
    function: Node<'a>,
    source: &str,
) -> Option<(Node<'a>, Option<TypeExpr>)> {
    if function.kind() != "generic_function" {
        return Some((function, None));
    }
    let generic_result = function
        .child_by_field_name("type_arguments")
        .filter(|arguments| (1..=4).contains(&arguments.named_child_count()))
        .map(|arguments| {
            let mut cursor = arguments.walk();
            TypeExpr::RustCallArguments {
                args: arguments
                    .named_children(&mut cursor)
                    .map(|argument| type_expr(argument, source))
                    .collect(),
            }
        });
    Some((function.child_by_field_name("function")?, generic_result))
}

fn option_or_result_constructor_expr(
    node: Node<'_>,
    callee: &str,
    kid: &dyn Fn(Node<'_>) -> ValueExpr,
) -> Option<ValueExpr> {
    let operation = match callee {
        "Some" | "std::option::Option::Some" | "core::option::Option::Some" => RustProjection::Some,
        "Ok" | "std::result::Result::Ok" | "core::result::Result::Ok" => RustProjection::Ok,
        _ => return None,
    };
    let inner = kid(single_arg_node(node)?);
    (!matches!(inner, ValueExpr::Unknown)).then(|| ValueExpr::RustProject {
        value: Box::new(inner),
        operation,
    })
}

fn is_deserializer_callee(callee: &str) -> bool {
    callee.ends_with("from_str")
        || callee.ends_with("from_slice")
        || callee.ends_with("from_reader")
        || callee.ends_with("from_value")
        || callee.contains("yaml")
        || callee.contains("json")
        || callee.contains("serde")
}

fn fallback_field_call_expr(
    node: Node<'_>,
    function: Node<'_>,
    source: &str,
    kid: &dyn Fn(Node<'_>) -> ValueExpr,
) -> ValueExpr {
    let (Some(receiver), Some(member)) = (
        function.child_by_field_name("value"),
        function.child_by_field_name("field"),
    ) else {
        return ValueExpr::Unknown;
    };
    let inner = kid(receiver);
    if matches!(inner, ValueExpr::Unknown) {
        return ValueExpr::Unknown;
    }
    let pos = node.start_position();
    ValueExpr::Call {
        callee: text(member, source).to_owned(),
        site: Some(CallSiteEvidence {
            position: SourcePosition {
                line: pos.row + 1,
                column: pos.column,
            },
            receiver: Some(Box::new(inner)),
            arguments: Vec::new(),
        }),
    }
}

pub(super) fn call_expression_expr(
    node: Node<'_>,
    source: &str,
    kid: &dyn Fn(Node<'_>) -> ValueExpr,
) -> ValueExpr {
    let Some(raw_function) = node.child_by_field_name("function") else {
        return ValueExpr::Unknown;
    };
    let Some((function, generic_result)) = extract_generic_call_args(raw_function, source) else {
        return ValueExpr::Unknown;
    };
    if function.kind() == "field_expression" {
        if let Some(expr) = call_field_expression_expr(node, function, source, kid) {
            return expr;
        }
    }
    if let Some(callee) = callee_name(function, source) {
        if let Some(expr) = option_or_result_constructor_expr(node, callee.as_ref(), kid) {
            return expr;
        }
        let call = ValueExpr::Call {
            callee: callee.to_string(),
            site: None,
        };
        return match generic_result {
            Some(type_expr) if is_deserializer_callee(callee.as_ref()) => ValueExpr::RustProject {
                value: Box::new(ValueExpr::BranchJoin {
                    alternatives: vec![call, ValueExpr::Annotated { type_expr }],
                }),
                operation: RustProjection::GenericCall,
            },
            _ => call,
        };
    }
    if function.kind() == "field_expression" {
        return fallback_field_call_expr(node, function, source, kid);
    }
    ValueExpr::Unknown
}

/// The receiver, payload and closure-body children a call's handler combines.
pub(super) fn call_children<'t>(
    node: Node<'t>,
    source: &str,
    depth: usize,
) -> Vec<(Node<'t>, usize)> {
    let mut function = match node.child_by_field_name("function") {
        Some(f) if f.kind() == "generic_function" => f.child_by_field_name("function"),
        other => other,
    };
    let mut out = Vec::new();
    if let Some(function) = function.take() {
        if let (Some(receiver), Some(member)) = (
            function
                .child_by_field_name("value")
                .filter(|_| function.kind() == "field_expression"),
            function.child_by_field_name("field"),
        ) {
            out.push((receiver, depth + 1));
            if let Some((default, closure)) = closure_projection_args(node, text(member, source)) {
                let body = (closure.kind() == "closure_expression")
                    .then(|| closure.child_by_field_name("body"))
                    .flatten();
                out.extend(body.into_iter().chain(default).map(|n| (n, depth + 2)));
            }
        }
        let wraps_payload = callee_name(function, source).is_some_and(|callee| {
            matches!(
                callee.as_ref(),
                "Some"
                    | "std::option::Option::Some"
                    | "core::option::Option::Some"
                    | "Ok"
                    | "std::result::Result::Ok"
                    | "core::result::Result::Ok"
            )
        });
        if wraps_payload {
            out.extend(single_arg_node(node).map(|arg| (arg, depth + 1)));
        }
    }
    out
}
