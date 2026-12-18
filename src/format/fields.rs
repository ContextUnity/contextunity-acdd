//! Typed accessors over JSON response values.

use super::text::escape_text;
use serde_json::Value;

pub(super) fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => escape_text(text),
        other => other.to_string(),
    }
}

pub(super) fn text_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub(super) fn u64_field(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_u64)
}

pub(super) fn line_number(value: &Value) -> Option<i64> {
    value
        .get("line")
        .and_then(Value::as_i64)
        .or_else(|| u64_field(value, "line").and_then(|l| i64::try_from(l).ok()))
}

pub(super) fn page_items(value: &Value) -> Option<&[Value]> {
    value.as_array().map(Vec::as_slice).or_else(|| {
        value
            .get("items")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
    })
}

pub(super) fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(ToOwned::to_owned)
        .collect()
}
