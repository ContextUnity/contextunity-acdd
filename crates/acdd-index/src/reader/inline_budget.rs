//! Inline byte budgeting for read responses.

use super::env::LineTooLong;
use acdd_core::{config::Adapter, response::Detail};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) const MAX_SLICE_BYTES: usize = 48 * 1024;
pub(super) const READ_DEFAULT_MAX_INLINE_BYTES: usize = 20_480;
pub(super) const READ_INLINE_FRAMING_RESERVE: usize = 512;
pub(super) const MCP_JSONRPC_TEXT_ENVELOPE_BYTES: usize = 104;

pub(super) fn json_escaped_len(s: &str) -> usize {
    s.bytes()
        .map(|b| match b {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0c => 2,
            0x00..=0x1f => 6,
            _ => 1,
        })
        .sum()
}

pub(super) fn inline_budget_cap(adapter: &Adapter, detail: Detail) -> usize {
    let limit = if detail == Detail::Full {
        MAX_SLICE_BYTES
    } else {
        READ_DEFAULT_MAX_INLINE_BYTES
    };
    adapter.response.max_output_bytes.min(limit)
}

pub(super) fn build_batch_response(
    paths: &[String],
    results: &[Value],
    markdown_sections: &[String],
    truncated: bool,
    next_path_index: Option<usize>,
    inline_cap: usize,
) -> Value {
    let mut response = json!({
        "mode": "batch",
        "total_paths": paths.len(),
        "batch": results,
        "content": markdown_sections.join("\n\n---\n\n"),
    });
    if truncated {
        response["truncated"] = json!(true);
    }
    let next_idx = next_path_index.filter(|&i| i < paths.len());
    if let Some(idx) = next_idx {
        response["next_path_index"] = json!(idx);
        response["remaining_count"] = json!(paths.len() - idx);
    }
    for (key, val) in [
        ("remaining_paths", next_idx.map(|idx| json!(&paths[idx..]))),
        ("paths", Some(json!(paths))),
    ] {
        if let Some(v) = val {
            let md_list_overhead = v.as_array().map_or(0, |items| items.len() * 16);
            response[key] = v;
            let len = serialized_pretty_json_len(&response);
            if !(len.saturating_add(md_list_overhead) <= inline_cap
                && (len <= inline_cap / 4 || !results.is_empty()))
            {
                response.as_object_mut().and_then(|o| o.remove(key));
            }
        }
    }
    response["_sections"] = json!(markdown_sections);
    response
}

pub(super) fn serialized_pretty_json_len(value: &Value) -> usize {
    let pretty = match value.as_object() {
        Some(object) => serde_json::to_string_pretty(
            &object
                .iter()
                .filter(|(key, _)| !matches!(key.as_str(), "_sections" | "_file_digest"))
                .collect::<BTreeMap<_, _>>(),
        ),
        None => serde_json::to_string_pretty(value),
    };
    pretty
        .and_then(|pretty| {
            serde_json::to_string(&pretty).map(|wire| wire.len() + MCP_JSONRPC_TEXT_ENVELOPE_BYTES)
        })
        .unwrap_or(usize::MAX)
}

pub(super) fn trim_lines_to_inline_cap(
    value: &mut Value,
    start_line: usize,
    cap: usize,
) -> Result<()> {
    let Some(mut content) = value
        .get("content")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return Ok(());
    };
    while serialized_pretty_json_len(value) > cap {
        let kept = content
            .trim_end_matches(['\n', '\r'])
            .rfind('\n')
            .map(|pos| {
                content.truncate(pos + 1);
                content.lines().count()
            })
            .unwrap_or(0);
        if kept == 0 {
            return Err(LineTooLong(format!(
                "line {start_line} exceeds inline serialized byte limit ({cap} bytes)"
            ))
            .into());
        }
        value["content"] = json!(content);
        value["truncated"] = json!(true);
        value["next_start_line"] = json!(start_line + kept);
    }
    Ok(())
}
