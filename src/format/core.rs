//! Pure core Markdown/JSON formatting primitives and wire presentation enums.

use super::text::{escape_label, escape_text, indent, inline_code};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Selects the wire presentation without changing the semantic response value.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "OutputFormat")]
pub enum OutputFormat {
    /// Readable Markdown is the default for human-facing output.
    #[default]
    Markdown,
    /// Machine-readable JSON compatible with previous output.
    Json,
}

impl OutputFormat {
    /// Parses the exact protocol spellings accepted by CLI and MCP.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "markdown" => Ok(Self::Markdown),
            "json" => Ok(Self::Json),
            _ => Err(format!(
                "invalid format {value:?}; expected 'markdown' or 'json'"
            )),
        }
    }
}

/// Describes the semantic operation whose result is being presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    /// Indexed navigation, analysis, documentation, and source results.
    Navigation,
    /// Read-only SQL result values, which are opaque user data.
    Sql,
    /// Durable task lifecycle data and guidance.
    Task,
    /// Built-in guidance text.
    Guide,
    /// Other structured values with no compaction policy.
    General,
}

/// Shortens a verified display hash, preserving UTF-8 boundaries.
pub(crate) fn shorten_hash(hash: &str) -> &str {
    if hash.len() > 8 {
        hash.get(..8).unwrap_or(hash)
    } else {
        hash
    }
}

pub(crate) fn render_markdown(value: &Value, title: &str) -> String {
    let mut out = format!("# {}\n", escape_text(title));
    render_markdown_fields(&mut out, value, 0, &[]);
    out
}

pub(super) fn render_markdown_fields(
    out: &mut String,
    value: &Value,
    depth: usize,
    excluded: &[&str],
) {
    match value {
        Value::Object(obj) if !obj.is_empty() => {
            for (k, child) in ordered_fields(obj) {
                if !excluded.contains(&k) {
                    render_field(out, k, child, depth);
                }
            }
        }
        Value::Array(items) if !items.is_empty() => {
            for (i, item) in items.iter().enumerate() {
                render_field(out, &format!("[{i}]"), item, depth);
            }
        }
        other => {
            indent(out, depth);
            let s = scalar(other);
            out.push_str(&inline_code(&s));
            out.push('\n');
        }
    }
}

pub(super) fn render_field(out: &mut String, key: &str, value: &Value, depth: usize) {
    indent(out, depth);
    let label = escape_label(key);
    match value {
        Value::Object(o) if !o.is_empty() => {
            out.push_str(&format!("- **{label}**\n"));
            render_markdown_fields(out, value, depth + 1, &[]);
        }
        Value::Array(a) if !a.is_empty() => {
            out.push_str(&format!("- **{label}**\n"));
            render_markdown_fields(out, value, depth + 1, &[]);
        }
        _ => {
            let val = scalar(value);
            out.push_str(&format!("- **{label}**: {}\n", inline_code(&val)));
        }
    }
}

pub(super) fn ordered_fields(object: &Map<String, Value>) -> Vec<(&str, &Value)> {
    let mut fields: Vec<_> = object.iter().map(|(k, v)| (k.as_str(), v)).collect();
    fields.sort_unstable_by_key(|(left, _)| *left);
    fields
}

fn scalar(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned())
}

pub(super) fn is_freshness_envelope(object: &Map<String, Value>, allow_compacted: bool) -> bool {
    const ALLOWED: [&str; 7] = [
        "status",
        "output_root",
        "corpus_hash",
        "checked_at_unix_ms",
        "files_checked",
        "inventory_scan_ms",
        "refresh",
    ];
    let source_id = object.get("output_root").is_some_and(Value::is_string)
        && object.get("corpus_hash").is_some_and(Value::is_string);
    let compacted = allow_compacted
        && object.get("status").and_then(Value::as_str) == Some("matched")
        && object.get("refresh").and_then(Value::as_str) == Some("none")
        && object
            .get("files_checked")
            .and_then(Value::as_u64)
            .is_some();
    object.get("status").is_some_and(Value::is_string)
        && object.get("refresh").is_some_and(Value::is_string)
        && object.keys().all(|k| ALLOWED.contains(&k.as_str()))
        && (source_id || compacted)
}
