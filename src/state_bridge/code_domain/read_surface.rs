//! Shared CLI + MCP read-surface fallback (confined pure-FS reads) and structured ambiguity errors.

use acdd_core::contracts::model::ReadMode;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::path_policy::normalize_rel_path;
use acdd_core::ports::code_client::SelectorFailureView;
use acdd_core::response::{ResponsePolicy, MAX_OUTPUT_BYTES};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

/// Maximum raw content bytes emitted by pure-FS fallback before bounding against `ResponsePolicy`.
const PURE_FS_MAX_CONTENT_BYTES: usize = 48 * 1024;
/// Envelope headroom reserved for JSON keys, escaping, and Markdown framing in `present_value_bounded`.
const PURE_FS_ENVELOPE_RESERVE_BYTES: usize = 1024;
/// Maximum candidates serialized inside an `AMBIGUOUS_SELECTOR` error payload.
const MAX_AMBIGUOUS_CANDIDATES: usize = 20;

/// Resolves `ReadMode::Auto` identically across CLI and MCP without requiring `acdd-code`.
pub(crate) fn resolve_read_mode(
    mode: ReadMode,
    selector: Option<&str>,
    pattern: Option<&str>,
    baseline: Option<&str>,
) -> ReadMode {
    match mode {
        ReadMode::Auto if selector.is_some() => ReadMode::Snippet,
        ReadMode::Auto if pattern.is_some() => ReadMode::Search,
        ReadMode::Auto if baseline.is_some() => ReadMode::Delta,
        ReadMode::Auto => ReadMode::Lines,
        other => other,
    }
}

/// Inputs for the canonical providerless pure-FS read fallback shared by CLI and MCP.
pub(crate) struct PureFsReadRequest<'a> {
    pub path: Option<&'a str>,
    pub has_batch_paths: bool,
    pub selector: Option<&'a str>,
    pub mode: ReadMode,
    pub start_line: Option<usize>,
    pub line_count: Option<usize>,
    pub pattern: Option<&'a str>,
    pub regex: bool,
    pub context: Option<usize>,
    pub baseline: Option<&'a str>,
}

impl PureFsReadRequest<'_> {
    fn eligible_mode(&self) -> Option<(ReadMode, &str)> {
        if self.selector.is_some() || self.has_batch_paths {
            return None;
        }
        let path = self.path.map(str::trim).filter(|p| !p.is_empty())?;
        let resolved = resolve_read_mode(self.mode, self.selector, self.pattern, self.baseline);
        matches!(resolved, ReadMode::Lines | ReadMode::Raw | ReadMode::Search)
            .then_some((resolved, path))
    }

    /// Executes a bounded, root-confined pure-FS read when eligible (`Some(result)`), or returns
    /// `None` so callers propagate `SIBLING_BINARY_MISSING` for index-requiring modes/selectors.
    pub(crate) fn try_execute(
        &self,
        root: &Path,
        policy: &ResponsePolicy,
    ) -> Option<anyhow::Result<Value>> {
        let (mode, rel_path) = self.eligible_mode()?;
        Some(execute_pure_fs(root, policy, mode, rel_path, self))
    }
}

fn pure_fs_budgets(policy: &ResponsePolicy) -> (usize, usize) {
    let response_budget = policy
        .max_output_bytes
        .clamp(1024, MAX_OUTPUT_BYTES)
        .saturating_sub(512);
    let content_budget = response_budget
        .saturating_sub(PURE_FS_ENVELOPE_RESERVE_BYTES)
        .clamp(256, PURE_FS_MAX_CONTENT_BYTES);
    (response_budget, content_budget)
}

fn json_char_len(c: char) -> usize {
    match c {
        '"' | '\\' | '\x08' | '\x0c' | '\n' | '\r' | '\t' => 2,
        c if (c as u32) < 0x20 => 6,
        c => c.len_utf8(),
    }
}

fn json_escaped_len(text: &str) -> usize {
    text.chars().map(json_char_len).sum()
}

fn clip_json_utf8_prefix(text: &str, max_json_bytes: usize) -> &str {
    let mut used = 0usize;
    let mut end = 0usize;
    for (idx, ch) in text.char_indices() {
        let len = json_char_len(ch);
        if used.saturating_add(len) > max_json_bytes {
            break;
        }
        used += len;
        end = idx + ch.len_utf8();
    }
    &text[..end]
}

/// Appends `formatted` into `out` within `max_json_bytes` of JSON-serialized length.
/// Returns `true` if appended in full, or `false` when truncation stopped output
/// (clipping the first line if `out` was empty).
fn push_bounded_line(
    out: &mut String,
    out_json_len: &mut usize,
    formatted: &str,
    max_json_bytes: usize,
) -> bool {
    let sep_len = if out.is_empty() { 0 } else { 2 };
    let line_json_len = json_escaped_len(formatted);
    if out_json_len
        .saturating_add(sep_len)
        .saturating_add(line_json_len)
        > max_json_bytes
    {
        if out.is_empty() {
            let clipped = clip_json_utf8_prefix(formatted, max_json_bytes);
            out.push_str(clipped);
            *out_json_len = json_escaped_len(clipped);
        }
        return false;
    }
    if !out.is_empty() {
        out.push('\n');
        *out_json_len += 2;
    }
    out.push_str(formatted);
    *out_json_len += line_json_len;
    true
}

fn pure_fs_read_raw(path: &Path, max_json_bytes: usize) -> anyhow::Result<(String, bool)> {
    let file = File::open(path)?;
    let read_limit = u64::try_from(max_json_bytes.saturating_add(4)).unwrap_or(u64::MAX);
    let mut buf = Vec::with_capacity(max_json_bytes.min(64 * 1024));
    file.take(read_limit).read_to_end(&mut buf)?;
    let has_more = buf.len() > max_json_bytes;
    if has_more {
        buf.truncate(max_json_bytes);
    }
    let text = match String::from_utf8(buf) {
        Ok(s) => s,
        Err(err) => {
            let valid = err.utf8_error().valid_up_to();
            let bytes = err.into_bytes();
            if has_more && bytes.len().saturating_sub(valid) < 4 {
                String::from_utf8(bytes[..valid].to_vec())?
            } else {
                return Err(AcddError::new(
                    ErrorCode::StorageError,
                    format!("file '{}' is not valid UTF-8", path.display()),
                )
                .into());
            }
        }
    };
    let clipped = clip_json_utf8_prefix(&text, max_json_bytes);
    let truncated = has_more || clipped.len() < text.len();
    Ok((clipped.to_owned(), truncated))
}

fn pure_fs_read_lines(
    path: &Path,
    start_line: Option<usize>,
    line_count: Option<usize>,
    max_bytes: usize,
) -> anyhow::Result<(String, bool, Option<usize>)> {
    let start = start_line.unwrap_or(1).max(1);
    let reader = BufReader::new(File::open(path)?);
    let mut out = String::new();
    let mut out_json_len = 0usize;
    let mut line_no = 0usize;
    let mut emitted = 0usize;
    let mut truncated = false;
    let mut next_start = None;
    for raw_line in reader.lines() {
        let line = raw_line?;
        line_no += 1;
        if line_no < start {
            continue;
        }
        if line_count.is_some_and(|limit| emitted >= limit) {
            truncated = true;
            next_start = Some(line_no);
            break;
        }
        let formatted = format!("{line_no}: {line}");
        let was_empty = out.is_empty();
        if !push_bounded_line(&mut out, &mut out_json_len, &formatted, max_bytes) {
            next_start = Some(if was_empty { line_no + 1 } else { line_no });
            truncated = true;
            break;
        }
        emitted += 1;
    }
    Ok((out, truncated, next_start))
}

fn pure_fs_read_search(
    path: &Path,
    pattern: &str,
    use_regex: bool,
    context: usize,
    max_bytes: usize,
) -> anyhow::Result<(String, bool)> {
    if pattern.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "search mode requires a non-empty pattern",
        )
        .into());
    }
    let re = use_regex.then(|| regex::Regex::new(pattern)).transpose()?;
    let reader = BufReader::new(File::open(path)?);
    let lines: Vec<String> = reader.lines().collect::<std::io::Result<_>>()?;
    let mut matched_indices = BTreeSet::new();
    for (idx, line) in lines.iter().enumerate() {
        let hit = match &re {
            Some(compiled) => compiled.is_match(line),
            None => line.contains(pattern),
        };
        if hit {
            let lo = idx.saturating_sub(context);
            let hi = idx
                .saturating_add(context)
                .min(lines.len().saturating_sub(1));
            matched_indices.extend(lo..=hi);
        }
    }
    let mut out = String::new();
    let mut out_json_len = 0usize;
    let mut truncated = false;
    for idx in matched_indices {
        let formatted = format!("{}: {}", idx + 1, lines[idx]);
        if !push_bounded_line(&mut out, &mut out_json_len, &formatted, max_bytes) {
            truncated = true;
            break;
        }
    }
    Ok((out, truncated))
}

fn execute_pure_fs(
    root: &Path,
    policy: &ResponsePolicy,
    mode: ReadMode,
    rel_path: &str,
    req: &PureFsReadRequest<'_>,
) -> anyhow::Result<Value> {
    let normalized = normalize_rel_path(rel_path).ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid relative path '{rel_path}'"),
        )
    })?;
    let abs = checked_child(root, Path::new(&normalized))?;
    if !abs.is_file() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("path '{normalized}' is not a regular file"),
        )
        .into());
    }
    let (response_budget, max_content_budget) = pure_fs_budgets(policy);
    let mut probe = json!({
        "path": normalized,
        "mode": mode,
        "content": "",
        "truncated": false,
        "fallback": "pure_fs",
    });
    if matches!(mode, ReadMode::Lines) {
        probe["next_start_line"] = json!(usize::MAX);
    }
    let envelope_len =
        serde_json::to_string(&probe).map_or(PURE_FS_ENVELOPE_RESERVE_BYTES, |s| s.len());
    let content_budget = response_budget
        .saturating_sub(envelope_len)
        .min(max_content_budget);
    let (content, truncated, next_start_line) = match mode {
        ReadMode::Raw => {
            let (text, trunc) = pure_fs_read_raw(&abs, content_budget)?;
            (text, trunc, None)
        }
        ReadMode::Lines => {
            pure_fs_read_lines(&abs, req.start_line, req.line_count, content_budget)?
        }
        ReadMode::Search => {
            let (text, trunc) = pure_fs_read_search(
                &abs,
                req.pattern.unwrap_or(""),
                req.regex,
                req.context.unwrap_or(0),
                content_budget,
            )?;
            (text, trunc, None)
        }
        _ => {
            return Err(AcddError::new(
                ErrorCode::SiblingBinaryMissing,
                format!("pure-FS fallback does not support read mode '{mode:?}'"),
            )
            .into());
        }
    };
    let mut payload = json!({
        "path": normalized,
        "mode": mode,
        "content": content,
        "truncated": truncated,
        "fallback": "pure_fs",
    });
    if let Some(next) = next_start_line {
        payload["next_start_line"] = json!(next);
    }
    Ok(payload)
}

/// Converts a structured [`SelectorFailureView`] from `acdd-code` into a typed host error,
/// preserving `ErrorCode::AmbiguousSelector` for ambiguous symbols and paths across CLI and MCP.
pub(crate) fn selector_failure_err(err: SelectorFailureView) -> anyhow::Error {
    if matches!(
        err,
        SelectorFailureView::Ambiguous { .. } | SelectorFailureView::AmbiguousPaths { .. }
    ) {
        match serde_json::to_string(&err) {
            Ok(serialized) => {
                return AcddError::new(ErrorCode::AmbiguousSelector, serialized).into();
            }
            Err(ser_err) => return ser_err.into(),
        }
    }
    anyhow::anyhow!("{err}")
}

fn format_selector_view_envelope(
    view: &SelectorFailureView,
    hint: Option<&str>,
) -> (Value, String) {
    let human = view.to_string();
    let mut envelope = match view {
        SelectorFailureView::Ambiguous {
            selector,
            candidates,
        } => {
            let shown: Vec<_> = candidates.iter().take(MAX_AMBIGUOUS_CANDIDATES).collect();
            json!({
                "code": ErrorCode::AmbiguousSelector.as_str(),
                "outcome": "ambiguous",
                "selector": selector,
                "total": candidates.len(),
                "candidates": shown,
                "message": format!("ambiguous selector {selector}"),
            })
        }
        SelectorFailureView::AmbiguousPaths {
            selector,
            candidates,
        } => {
            let shown: Vec<_> = candidates.iter().take(MAX_AMBIGUOUS_CANDIDATES).collect();
            json!({
                "code": ErrorCode::AmbiguousSelector.as_str(),
                "outcome": "ambiguous",
                "selector": selector,
                "total": candidates.len(),
                "candidates": shown,
                "message": format!("ambiguous selector {selector}"),
            })
        }
        _ => json!({
            "code": ErrorCode::AmbiguousSelector.as_str(),
            "outcome": "ambiguous",
            "message": human,
        }),
    };
    if let Some(hint) = hint {
        envelope["hint"] = json!(hint);
    }
    (envelope, human)
}

fn format_raw_candidates_envelope(message: &str, hint: Option<&str>) -> Option<(Value, String)> {
    let Ok(Value::Object(mut obj)) = serde_json::from_str::<Value>(message) else {
        return None;
    };
    if !obj.contains_key("candidates") {
        return None;
    }
    obj.entry("code".to_owned())
        .or_insert_with(|| json!(ErrorCode::AmbiguousSelector.as_str()));
    obj.entry("outcome".to_owned())
        .or_insert_with(|| json!("ambiguous"));
    if let Some(len) = obj
        .get("candidates")
        .and_then(Value::as_array)
        .map(Vec::len)
    {
        obj.entry("total".to_owned()).or_insert_with(|| json!(len));
    }
    let selector = obj
        .get("selector")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let human = obj
        .get("message")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| match &selector {
            Some(sel) => format!("ambiguous selector {sel}"),
            None => "ambiguous selector".to_owned(),
        });
    obj.entry("message".to_owned())
        .or_insert_with(|| json!(human));
    if let Some(hint) = hint {
        obj.entry("hint".to_owned()).or_insert_with(|| json!(hint));
    }
    Some((Value::Object(obj), human))
}

/// Formats an `ErrorCode::AmbiguousSelector` error into its canonical bounded JSON envelope and
/// human-readable summary shared by CLI and MCP error renderers.
pub(crate) fn format_ambiguous_selector_payload(err: &AcddError) -> (Value, String) {
    if let Ok(view) = serde_json::from_str::<SelectorFailureView>(&err.message) {
        return format_selector_view_envelope(&view, err.hint.as_deref());
    }
    if let Some(pair) = format_raw_candidates_envelope(&err.message, err.hint.as_deref()) {
        return pair;
    }
    let bounded_msg: String = err.message.chars().take(512).collect();
    let mut envelope = json!({
        "code": ErrorCode::AmbiguousSelector.as_str(),
        "outcome": "ambiguous",
        "message": bounded_msg,
    });
    if let Some(hint) = &err.hint {
        envelope["hint"] = json!(hint);
    }
    (envelope, bounded_msg)
}
