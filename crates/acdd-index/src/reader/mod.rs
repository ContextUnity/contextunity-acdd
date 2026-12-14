//! Layered reader shared by the CLI and MCP transports.

mod search;
mod shields;

pub use search::strip_root_path;
use search::{
    check_scope_sensitive, is_directory_or_glob_search, scan_matching_lines,
    search_directory_or_glob, split_linked_workspace, validated_search_bounds,
};

use crate::db::facade::read_facade::{batch_enclosing_ranges_for_read, doc_hint_for_path_or_id};
use crate::db::CodeMapReader;
use acdd_core::response::{Detail, QueryOptions, SourceOptions};
use acdd_core::{
    config::{resolve_file_path, Adapter},
    contracts::model::{ReadBounds, ReadMode, ReadResult},
    subsystems::{disabled_read_mode_error, filter_subsystem_tools},
};
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read},
    path::Path,
};

/// Typed signal for a single line exceeding the inline read cap (`LINE_TOO_LONG` on the wire).
#[derive(Debug)]
struct LineTooLong(String);

impl LineTooLong {
    fn error(detail: String) -> anyhow::Error {
        Self(detail).into()
    }
}

impl std::fmt::Display for LineTooLong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "LINE_TOO_LONG: {}; use detail=\"full\" (48 KiB) or mode=\"search\" with a pattern",
            self.0
        )
    }
}

impl std::error::Error for LineTooLong {}

/// Input shared by both reader transports.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct ReadRequest {
    /// Workspace-relative file, including configured linked-workspace paths.
    pub path: Option<String>,
    /// Optional batch file paths when reading multiple files.
    #[serde(default)]
    pub paths: Option<Vec<String>>,
    /// Indexed symbol selector. When supplied, auto mode selects snippet.
    pub selector: Option<String>,
    /// auto, lines, raw, search, delta, snippet, or outline.
    #[serde(default)]
    #[schemars(with = "String")]
    pub mode: ReadMode,
    /// One-based first line.
    pub start_line: Option<usize>,
    /// Maximum lines, default 100 for text modes.
    pub line_count: Option<usize>,
    /// Search pattern, interpreted literally unless regex is true.
    pub pattern: Option<String>,
    /// Interpret the search pattern as a regular expression.
    #[serde(default)]
    pub regex: bool,
    /// Search context lines on each side, default 0.
    pub context: Option<usize>,
    /// Git revision for delta; defaults to the active task baseline or HEAD.
    pub baseline: Option<String>,
    /// Include Hints footer with follow-up MCP suggestions (default false).
    #[serde(default)]
    pub include_hints: bool,
}

impl ReadRequest {
    /// Check subsystem admission before either transport opens the code index.
    pub fn requires_index(&self, adapter: &Adapter) -> Result<bool> {
        let mode = self.resolved_mode();
        let is_md_path = acdd_core::is_doc_path;
        let mut target_paths = Vec::new();
        if let Some(p) = self.path.as_deref() {
            target_paths.push(p);
        }
        if let Some(paths) = &self.paths {
            for p in paths {
                target_paths.push(p.as_str());
            }
        }
        if target_paths.is_empty() {
            if let Some(error) = disabled_read_mode_error(mode, false, &adapter.modules) {
                bail!("{error}");
            }
        } else {
            for p in &target_paths {
                let markdown = is_md_path(p);
                if let Some(error) = disabled_read_mode_error(mode, markdown, &adapter.modules) {
                    bail!("{error}");
                }
            }
        }
        Ok(matches!(mode, ReadMode::Snippet | ReadMode::Outline))
    }
    /// Resolve automatic mode without requiring an index.
    pub fn resolved_mode(&self) -> ReadMode {
        match self.mode {
            ReadMode::Auto if self.selector.is_some() => ReadMode::Snippet,
            ReadMode::Auto if self.pattern.is_some() => ReadMode::Search,
            ReadMode::Auto => ReadMode::Lines,
            mode => mode,
        }
    }
}

pub(super) fn admitted_file(
    root: &Path,
    adapter: &Adapter,
    path: &str,
) -> Result<std::path::PathBuf> {
    let stripped = strip_root_path(path, root);
    let path = stripped.as_deref().unwrap_or(path);
    // Every spelling under an admitted owner (`rel`, `[name]/rel`, absolute) is checked against the
    // owner's policy identities before any filesystem access, then again after confinement.
    let (base, rel, prefix) = split_linked_workspace(root, adapter, path)?;
    if !Path::new(rel.as_ref()).is_absolute() {
        let base_ci = acdd_core::fs::is_case_insensitive_volume(base);
        check_scope_sensitive(adapter, &rel, prefix.as_deref(), base_ci)?;
    }
    let file = resolve_file_path(root, adapter, path)?;
    let file_str = file.to_string_lossy();
    let file_ci = acdd_core::fs::is_case_insensitive_volume(&file);
    let owners = std::iter::once((root, None)).chain(
        adapter
            .linked_workspaces
            .iter()
            .map(|l| (&*l.path, Some(format!("[{}]/", l.name)))),
    );
    let mut owned = false;
    for (base, prefix) in owners {
        if let Some(relative) = strip_root_path(&file_str, base).or_else(|| {
            file.strip_prefix(base)
                .ok()
                .map(|rel| rel.to_string_lossy().into_owned())
        }) {
            if !relative.is_empty() {
                let base_ci = acdd_core::fs::is_case_insensitive_volume(base) || file_ci;
                check_scope_sensitive(adapter, &relative, prefix.as_deref(), base_ci)?;
            }
            owned = true;
        }
    }
    ensure!(owned, "path must resolve under an admitted workspace root");
    ensure!(
        file.exists(),
        "FILE_NOT_FOUND: file '{path}' does not exist"
    );
    ensure!(file.is_file(), "reader path must name a regular file");
    let mut prefix = [0; 8192];
    let count = File::open(&file)?.read(&mut prefix)?;
    ensure!(
        !prefix[..count].contains(&0),
        "BINARY_FILE: NUL byte in first 8 KiB"
    );
    Ok(file)
}

/// Active `in_progress` node context resolved read-only from `state.sqlite` for `acdd_read`.
pub struct ActiveNodeContext {
    /// Active run identifier.
    pub run_id: acdd_core::contracts::ids::RunId,
    /// Active node cursor (`<gate>` or `<task_ref>.<gate>`).
    pub node_cursor: String,
    /// Whether the active node is a root gate (unscoped root gates default to `**`).
    pub is_root_gate: bool,
    /// Whether the active node uses in-place isolation (`claim_tree` precedes `baseline_commit`).
    pub is_in_place: bool,
    /// Baseline commit OID, if present on the active node.
    pub baseline_commit: Option<String>,
    /// Claim tree OID, if present on the active node.
    pub claim_tree: Option<String>,
    /// Effective admitted write scope for the node's container.
    pub admitted_scope: Vec<String>,
    /// Declarative protected path globs from the resolved gate profile.
    pub protected_paths: Vec<String>,
    /// Canonical workspace path policy incorporating engine-managed specs and DB paths.
    pub path_policy: acdd_core::path_policy::WorkspacePathPolicy,
    /// Whether the active gate configures a registered command.
    pub has_command: bool,
}

const MAX_SLICE_BYTES: usize = 48 * 1024;
const READ_DEFAULT_MAX_INLINE_BYTES: usize = 9_000;
const READ_INLINE_FRAMING_RESERVE: usize = 512;
const MCP_JSONRPC_TEXT_ENVELOPE_BYTES: usize = 104;

fn json_escaped_len(s: &str) -> usize {
    s.bytes()
        .map(|b| match b {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0c => 2,
            0x00..=0x1f => 6,
            _ => 1,
        })
        .sum()
}

fn inline_budget_cap(adapter: &Adapter, detail: Detail) -> usize {
    let limit = if detail == Detail::Full {
        MAX_SLICE_BYTES
    } else {
        READ_DEFAULT_MAX_INLINE_BYTES
    };
    adapter.response.max_output_bytes.min(limit)
}

fn build_batch_response(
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
            response[key] = v;
            let len = serialized_pretty_json_len(&response);
            if !(len <= inline_cap && (len <= inline_cap / 4 || !results.is_empty())) {
                response.as_object_mut().and_then(|o| o.remove(key));
            }
        }
    }
    response["_sections"] = json!(markdown_sections);
    response
}

fn serialized_pretty_json_len(value: &Value) -> usize {
    shields::serialized_pretty_json_len(value, MCP_JSONRPC_TEXT_ENVELOPE_BYTES)
}

fn trim_lines_to_inline_cap(value: &mut Value, start_line: usize, cap: usize) -> Result<()> {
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
            return Err(LineTooLong::error(format!(
                "line {start_line} exceeds inline serialized byte limit ({cap} bytes)"
            )));
        }
        value["content"] = json!(content);
        value["truncated"] = json!(true);
        value["next_start_line"] = json!(start_line + kept);
    }
    Ok(())
}

/// Read a file or symbol using already admitted graph state and optional pre-resolved active-node scope context.
#[allow(clippy::too_many_arguments)]
pub fn acdd_read_tool(
    root: &Path,
    adapter: &Adapter,
    request: &ReadRequest,
    page: &QueryOptions,
    source: &SourceOptions,
    conn: Option<&CodeMapReader>,
    node_ctx: Option<&ActiveNodeContext>,
) -> Result<Value> {
    let mut val = acdd_read_tool_with_digest(root, adapter, request, page, source, conn, node_ctx)?;
    if let Some(obj) = val.as_object_mut() {
        obj.remove("_file_digest");
        obj.remove("_sections");
    }
    if let Some(items) = val.get_mut("batch").and_then(Value::as_array_mut) {
        for item in items {
            if let Some(obj) = item.as_object_mut() {
                obj.remove("_file_digest");
            }
        }
    }
    Ok(val)
}

#[allow(clippy::too_many_arguments)]
pub fn acdd_read_tool_with_digest(
    root: &Path,
    adapter: &Adapter,
    request: &ReadRequest,
    page: &QueryOptions,
    source: &SourceOptions,
    conn: Option<&CodeMapReader>,
    node_ctx: Option<&ActiveNodeContext>,
) -> Result<Value> {
    if request.resolved_mode() == ReadMode::Lines {
        line_coordinates(request.start_line.unwrap_or(1), request.line_count)?;
    }
    let normalized_req = with_stripped_root_path(request, root);
    let request = normalized_req.as_ref().unwrap_or(request);
    let gov_paths: Vec<String> = if let Some(paths) = &request.paths {
        paths
            .iter()
            .map(|p| strip_root_path(p, root).unwrap_or_else(|| p.clone()))
            .collect()
    } else if let Some(p) = &request.path {
        vec![p.clone()]
    } else {
        Vec::new()
    };
    let protected = node_ctx
        .map(|c| c.protected_paths.as_slice())
        .unwrap_or(&[]);
    let mode = request.resolved_mode();
    let targets =
        shields::resolve_preload_targets(root, adapter, conn, request, page, source, gov_paths)?;
    let (cm, dh) = (
        adapter.modules.is_enabled("codemap"),
        request.include_hints && adapter.modules.is_enabled("docs"),
    );
    let preloaded = (cm || dh)
        .then(|| {
            conn.map(|c| {
                shields::PreloadedReadData::load(
                    c,
                    &targets.gov_paths,
                    &targets.snippet_ids,
                    protected,
                    mode,
                    cm,
                    dh,
                )
            })
        })
        .flatten();
    if let Some(paths) = &request.paths {
        if !paths.is_empty() {
            let normalized_paths: Vec<String> = paths
                .iter()
                .map(|p| strip_root_path(p, root).unwrap_or_else(|| p.clone()))
                .collect();
            let paths = &normalized_paths;
            let cap = inline_budget_cap(adapter, page.detail);
            let make_resp = |res: &[Value], secs: &[String], trunc: bool, next_i: Option<usize>| {
                build_batch_response(paths, res, secs, trunc, next_i, cap)
            };
            let mut results = Vec::new();
            let mut markdown_sections = Vec::new();
            let mut batch_truncated = false;
            for (idx, p) in paths.iter().enumerate() {
                let probe = make_resp(&results, &markdown_sections, true, Some(idx));
                let item_budget = cap.saturating_sub(serialized_pretty_json_len(&probe));
                if item_budget < 160 {
                    batch_truncated = true;
                    break;
                }

                let single_req = ReadRequest {
                    path: Some(p.clone()),
                    paths: None,
                    ..request.clone()
                };
                let read_entry = |budget: usize| -> Result<Option<(String, Value)>> {
                    match acdd_read_single(
                        root,
                        adapter,
                        &single_req,
                        page,
                        source,
                        conn,
                        node_ctx,
                        preloaded.as_ref(),
                        Some(&targets),
                        budget,
                    ) {
                        Ok(mut val) => {
                            let content = rendered_content(&val).unwrap_or("").to_owned();
                            val.as_object_mut().and_then(|obj| obj.remove("content"));
                            Ok(Some((format!("### {p}\n\n{content}"), val)))
                        }
                        Err(e) if e.is::<LineTooLong>() => {
                            if idx == 0 {
                                Err(e)
                            } else {
                                Ok(None)
                            }
                        }
                        Err(e) => Ok(Some((
                            format!("### {p}\n\n*Error reading file: {e}*"),
                            json!({ "path": p, "error": e.to_string() }),
                        ))),
                    }
                };
                let Some((mut section, mut entry)) = read_entry(item_budget)? else {
                    batch_truncated = true;
                    break;
                };
                let mut measure = |sec: &str, ent: &Value| {
                    results.push(ent.clone());
                    markdown_sections.push(sec.to_owned());
                    let trunc = ent["truncated"] == true || idx + 1 < paths.len();
                    let next_i = (idx + 1 < paths.len()).then_some(idx + 1);
                    let len = serialized_pretty_json_len(&make_resp(
                        &results,
                        &markdown_sections,
                        trunc,
                        next_i,
                    ));
                    results.pop();
                    markdown_sections.pop();
                    len
                };
                let mut len = measure(&section, &entry);
                if len > cap {
                    if let Some(excess) = item_budget.checked_sub(len - cap + 64) {
                        if let Some((sec2, ent2)) = read_entry(excess)? {
                            let len2 = measure(&sec2, &ent2);
                            if len2 <= cap {
                                (section, entry, len) = (sec2, ent2, len2);
                            }
                        }
                    }
                }
                if len > cap {
                    ensure!(
                        idx > 0,
                        "BATCH_ITEM_EXCEEDS_BUDGET: batch read for '{p}' exceeds inline byte limit ({cap} bytes); use detail=\"full\" or read '{p}' alone and continue with next_start_line"
                    );
                    batch_truncated = true;
                    break;
                }
                let item_truncated = entry["truncated"] == true;
                markdown_sections.push(section);
                results.push(entry);
                if item_truncated {
                    batch_truncated = true;
                    break;
                }
            }
            let next_path_index =
                (batch_truncated && results.len() < paths.len()).then_some(results.len());
            let response = make_resp(
                &results,
                &markdown_sections,
                batch_truncated,
                next_path_index,
            );
            ensure!(
                serialized_pretty_json_len(&response) <= cap,
                "BATCH_EXCEEDS_BUDGET: batch response exceeds inline byte limit ({cap} bytes); pass fewer paths, use detail=\"full\", or continue from next_path_index"
            );
            return Ok(response);
        }
    }
    acdd_read_single(
        root,
        adapter,
        request,
        page,
        source,
        conn,
        node_ctx,
        preloaded.as_ref(),
        Some(&targets),
        inline_budget_cap(adapter, page.detail),
    )
}

fn line_coordinates(start: usize, count: Option<usize>) -> Result<(i64, Option<i64>)> {
    let first = i64::try_from(start)
        .context("invalid line bounds: start_line exceeds SQLite coordinates")?;
    let last = count
        .map(|count| {
            count
                .checked_sub(1)
                .and_then(|offset| start.checked_add(offset))
                .and_then(|end| i64::try_from(end).ok())
                .context("invalid line bounds: range exceeds SQLite coordinates")
        })
        .transpose()?;
    Ok((first, last))
}

fn with_stripped_root_path(request: &ReadRequest, root: &Path) -> Option<ReadRequest> {
    let stripped = request
        .path
        .as_deref()
        .and_then(|p| strip_root_path(p, root))?;
    let mut normalized = request.clone();
    normalized.path = Some(stripped);
    Some(normalized)
}

fn rendered_content(value: &Value) -> Option<&str> {
    value["source"].as_str().or(value["content"].as_str())
}

fn find_enclosing_symbol(
    conn: &CodeMapReader,
    path: &str,
    start_line: i64,
    end_line: Option<i64>,
) -> Result<Option<(String, String)>> {
    if start_line <= 0 {
        return Ok(None);
    }
    let start = start_line as u64;
    let end = end_line.unwrap_or(start_line).max(start_line) as u64;
    Ok(
        batch_enclosing_ranges_for_read(conn, path, &[(start, end)])?
            .remove(&(start, end))
            .map(|sym| (sym.kind, sym.selector)),
    )
}

fn read_snippet_value(
    root: &Path,
    adapter: &Adapter,
    request: &ReadRequest,
    page: &QueryOptions,
    source: &SourceOptions,
    conn: Option<&CodeMapReader>,
    targets: Option<&shields::PreloadedTargets>,
) -> Result<Value> {
    let conn = conn.context("snippet requires the code index")?;
    if let Some(snippets) = targets.map(|t| &t.snippets) {
        let entry = request
            .path
            .as_deref()
            .and_then(|p| snippets.get(p))
            .or_else(|| snippets.get(""));
        if let Some(res) = entry {
            return res.clone().map_err(anyhow::Error::msg);
        }
    }
    let selector = request
        .selector
        .as_deref()
        .or(request.path.as_deref())
        .context("snippet requires selector")?;
    let path_filter = request
        .path
        .as_deref()
        .filter(|_| request.selector.is_some());
    shields::resolve_snippet_entry(root, adapter, conn, selector, path_filter, page, source)
}

fn read_outline_content(
    adapter: &Adapter,
    file: &Path,
    path: &str,
    markdown: bool,
) -> Result<(String, bool, String)> {
    let parent = file.parent().context("outline file needs a parent")?;
    let name = file.file_name().context("outline file needs a file name")?;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    let handle = acdd_core::fs::open_confined(parent, Path::new(name), &mut opts)?;
    let metadata = handle.metadata()?;
    ensure!(metadata.is_file(), "reader path must name a regular file");
    ensure!(
        metadata.len() <= adapter.limits.max_file_bytes,
        "outline file exceeds max_file_bytes"
    );
    let mut bytes = Vec::with_capacity((metadata.len() as usize).min(64 * 1024));
    handle
        .take(adapter.limits.max_file_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= adapter.limits.max_file_bytes,
        "outline file exceeds max_file_bytes"
    );
    let digest = acdd_core::format::sha256_hex(&bytes);
    let text = String::from_utf8(bytes).context("outline file is not valid UTF-8")?;
    if markdown {
        return Ok((
            crate::docs::render_outline(path, &text, &adapter.spec_paths())?,
            false,
            digest,
        ));
    }
    let profile =
        crate::languages::for_path(file).context("no compiled language profile for outline")?;
    let facts = crate::ast::extract(path, profile.id(), &text)?;
    let content = facts
        .nodes
        .iter()
        .filter(|n| n.kind != crate::models::tags::NodeKind::Module)
        .map(|n| {
            format!(
                "{}:{} {} {}",
                n.line,
                n.end_line,
                n.kind,
                n.detail_str(crate::models::NodeDetailKey::SIGNATURE)
                    .unwrap_or(&n.qualname)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok((content, false, digest))
}

#[allow(clippy::too_many_arguments)]
fn read_non_snippet_value(
    root: &Path,
    adapter: &Adapter,
    request: &ReadRequest,
    mode: ReadMode,
    markdown: bool,
    conn: Option<&CodeMapReader>,
    preloaded: Option<&shields::PreloadedReadData>,
    targets: Option<&shields::PreloadedTargets>,
    node_ctx: Option<&ActiveNodeContext>,
    inline_budget: usize,
) -> Result<(Value, bool)> {
    let path = request
        .path
        .as_deref()
        .or((mode == ReadMode::Search).then_some("."))
        .context("reader mode requires path")?;
    let bounds = ReadBounds {
        start_line: request.start_line,
        line_count: request.line_count,
    };
    let max_slice_bytes = inline_budget
        .saturating_sub(READ_INLINE_FRAMING_RESERVE)
        .max(inline_budget / 2);
    let (content, truncated, next_start_line, single_file, file_digest) = if mode
        == ReadMode::Search
        && is_directory_or_glob_search(root, adapter, path)?
    {
        let preloaded_files = targets.and_then(|t| t.search_files.get(path).map(Vec::as_slice));
        let (hits, truncated) = search_directory_or_glob(
            root,
            adapter,
            path,
            &bounds,
            request.pattern.as_deref(),
            request.regex,
            request.context,
            preloaded_files,
        )?;
        let content = shields::render_search_hits(&hits, path, conn, preloaded);
        (content, truncated, None, false, None)
    } else {
        let file = admitted_file(root, adapter, path)?;
        let (content, truncated, next_start_line, digest) = match mode {
            ReadMode::Delta => (
                compute_file_delta(root, &file, request.baseline.as_deref(), node_ctx)?,
                false,
                None,
                None,
            ),
            ReadMode::Outline => {
                let (content, truncated, d) = read_outline_content(adapter, &file, path, markdown)?;
                (content, truncated, None, Some(d))
            }
            ReadMode::Search => {
                let (start, count, context, matcher) = validated_search_bounds(
                    &bounds,
                    request.pattern.as_deref(),
                    request.regex,
                    request.context,
                )?;
                let (mut hits, mut approx_bytes, mut kept) = (Vec::new(), 0usize, 0);
                let mut reader = BufReader::new(shields::HashingReader::new(File::open(&file)?));
                let truncated = scan_matching_lines(
                    &mut reader,
                    start,
                    count,
                    context,
                    max_slice_bytes,
                    None,
                    &matcher,
                    &mut hits,
                    &mut approx_bytes,
                    &mut kept,
                )?;
                let d = Some(reader.into_inner().finish_hex()?);
                let content = shields::render_search_hits(&hits, path, conn, preloaded);
                (content, truncated, None, d)
            }
            _ => {
                let mut reader = BufReader::new(shields::HashingReader::new(File::open(&file)?));
                let (c, t, n) =
                    extract_file_slice(&mut reader, mode, &bounds, request, max_slice_bytes)?;
                let d = Some(reader.into_inner().finish_hex()?);
                (c, t, n, d)
            }
        };
        (content, truncated, next_start_line, true, digest)
    };
    let mut val = serde_json::to_value(ReadResult {
        path: path.into(),
        mode,
        content,
        truncated,
    })?;
    if let Some(d) = file_digest {
        val["_file_digest"] = json!(d);
    }
    if let Some(next_line) = next_start_line {
        val["next_start_line"] = json!(next_line);
    }
    if mode == ReadMode::Delta {
        if let Some(ctx) = node_ctx {
            if let Some(ref baseline) = ctx.baseline_commit {
                val["baseline_commit"] = json!(baseline);
            }
            if let Some(ref claim_tree) = ctx.claim_tree {
                val["claim_tree"] = json!(claim_tree);
            }
        }
    }
    Ok((val, !single_file))
}

#[allow(clippy::too_many_arguments)]
fn acdd_read_single(
    root: &Path,
    adapter: &Adapter,
    request: &ReadRequest,
    page: &QueryOptions,
    source: &SourceOptions,
    conn: Option<&CodeMapReader>,
    node_ctx: Option<&ActiveNodeContext>,
    preloaded: Option<&shields::PreloadedReadData>,
    targets: Option<&shields::PreloadedTargets>,
    inline_budget: usize,
) -> Result<Value> {
    let normalized_req = with_stripped_root_path(request, root);
    let request = normalized_req.as_ref().unwrap_or(request);
    let mode = request.resolved_mode();
    let markdown = request
        .path
        .as_deref()
        .is_some_and(|p| p.ends_with(".md") || p.ends_with(".markdown"));
    request.requires_index(adapter)?;
    let (val, returned) = if mode == ReadMode::Snippet {
        let mut v = read_snippet_value(root, adapter, request, page, source, conn, targets)?;
        if let Some(src) = v.get("source").and_then(Value::as_str) {
            v["_file_digest"] = json!(acdd_core::format::sha256_hex(src.as_bytes()));
        }
        (v, false)
    } else {
        read_non_snippet_value(
            root,
            adapter,
            request,
            mode,
            markdown,
            conn,
            preloaded,
            targets,
            node_ctx,
            inline_budget,
        )?
    };
    if returned {
        return Ok(val);
    }
    let mut value = val;
    let path = value["node"]["path"]
        .as_str()
        .or(request.path.as_deref())
        .unwrap_or("")
        .to_owned();
    let preloaded_gov = preloaded.and_then(|p| p.gov.as_ref());
    if adapter.modules.is_enabled("codemap") {
        if let Some(conn) = conn {
            let pulse = shields::graph_signals(conn, &path, value.get("node"), adapter, preloaded)?;
            if pulse.as_object().is_some_and(|map| !map.is_empty()) {
                value["graph_pulse"] = pulse;
            }
            if mode == ReadMode::Outline {
                if let Some(gov) = preloaded_gov {
                    if let Some(summary) = gov.cached_summary(&path) {
                        value["governance"] = serde_json::to_value(summary)?;
                    }
                }
            }
        }
    }
    if let Some(ctx) = node_ctx {
        let root_unscoped = [String::from("**")];
        let scope = if ctx.admitted_scope.is_empty() && ctx.is_root_gate {
            &root_unscoped[..]
        } else {
            &ctx.admitted_scope[..]
        };
        let allowed = ctx
            .path_policy
            .is_agent_writable(&path, scope, &ctx.protected_paths);
        value["in_write_scope"] = json!(if allowed { "ALLOWED" } else { "OUT_OF_SCOPE" });
    }
    let footer_hint = if mode == ReadMode::Lines {
        if let (Some(conn), Some(start_line)) = (conn, request.start_line) {
            let (start, end_line) = line_coordinates(start_line, request.line_count)?;
            let sym = if let Some(pre) = preloaded {
                pre.enclosing_for_lines(
                    &path,
                    start as u64,
                    end_line.unwrap_or(start).max(start) as u64,
                )
            } else {
                find_enclosing_symbol(conn, &path, start, end_line)?
            };
            sym.map(|(kind, name)| {
                let kind_label = match kind.as_str() {
                    "function" | "method" => "fn",
                    "struct" => "struct",
                    "class" => "class",
                    "trait" => "trait",
                    "enum" => "enum",
                    "interface" => "interface",
                    other => other,
                };
                format!(
                    "Enclosing: `{kind_label} {name}` — acdd_read(path=\"{path}\", selector=\"{name}\")"
                )
            })
        } else {
            None
        }
    } else {
        None
    };
    if mode == ReadMode::Delta {
        let ctx_revs = node_ctx.map(|c| {
            (
                c.is_in_place,
                c.claim_tree.as_deref(),
                c.baseline_commit.as_deref(),
            )
        });
        let revision = shields::resolve_delta_revision(request.baseline.as_deref(), ctx_revs);
        shields::attach_delta_edit_pulse(root, adapter, conn, &path, &revision, &mut value);
    }
    if let Some(shield) =
        shields::build_pre_edit_shield(mode, &path, &value, preloaded_gov, footer_hint.as_deref())
    {
        value["pre_edit_shield"] = json!(shield);
    }
    if let Some(ref footer) = footer_hint {
        value["footer"] = json!(footer);
    }
    if request.include_hints {
        let mut hints = render_read_hints(
            root,
            conn,
            adapter,
            &path,
            &value,
            node_ctx,
            preloaded,
            value["in_write_scope"] == "OUT_OF_SCOPE",
        )?;
        if let Some(ref footer) = footer_hint {
            if hints.is_empty() {
                hints = footer.clone();
            } else {
                hints = format!("{footer}\n{hints}");
            }
        }
        if !hints.is_empty() {
            value["Hints"] = json!(hints);
        }
    }
    if matches!(mode, ReadMode::Lines | ReadMode::Raw) {
        trim_lines_to_inline_cap(&mut value, request.start_line.unwrap_or(1), inline_budget)?;
    }
    Ok(value)
}

/// Read bounded text windows or matching lines without loading the complete file.
fn extract_file_slice(
    mut reader: impl BufRead,
    mode: ReadMode,
    bounds: &ReadBounds,
    _request: &ReadRequest,
    max_slice_bytes: usize,
) -> Result<(String, bool, Option<usize>)> {
    let start = bounds.start_line.unwrap_or(1);
    let count = bounds.line_count.unwrap_or(100);
    ensure!(
        start > 0 && count > 0 && count <= 10000,
        "line bounds require start_line >= 1 and line_count 1..=10000"
    );
    let mut output = String::new();
    let mut kept = 0;
    let mut truncated = false;
    let mut next_start_line = None;
    let mut line = String::new();
    let mut number = 0;
    let mut escaped_bytes = 0usize;
    let mut raw_bytes = 0usize;
    loop {
        line.clear();
        // Bound even a single physical line before allocating it in memory.
        let bytes = reader.by_ref().take(1024 * 1024 + 1).read_line(&mut line)?;
        if bytes == 0 {
            break;
        }
        ensure!(bytes <= 1024 * 1024, "line exceeds reader byte limit");
        number += 1;
        if number < start {
            continue;
        }
        let prefix_len = if mode == ReadMode::Raw {
            0
        } else {
            number.ilog10() as usize + 3
        };
        let line_raw = prefix_len + line.len();
        let line_escaped = prefix_len + json_escaped_len(&line);
        if kept >= count
            || escaped_bytes + line_escaped > max_slice_bytes
            || raw_bytes + line_raw > max_slice_bytes
        {
            if kept == 0
                && (escaped_bytes + line_escaped > max_slice_bytes
                    || raw_bytes + line_raw > max_slice_bytes)
            {
                return Err(LineTooLong::error(format!(
                    "line {number} exceeds inline byte limit ({} > {max_slice_bytes})",
                    line_escaped.max(line_raw)
                )));
            }
            truncated = true;
            next_start_line = Some(number);
            break;
        }
        if mode == ReadMode::Raw {
            output.push_str(&line);
        } else {
            output.push_str(&format!("{number}: {line}"));
        }
        escaped_bytes += line_escaped;
        raw_bytes += line_raw;
        kept += 1;
    }
    Ok((output, truncated, next_start_line))
}

/// Compute a path-confined unified diff against HEAD or the active node baseline/claim_tree.
fn compute_file_delta(
    _root: &Path,
    file: &Path,
    baseline: Option<&str>,
    node_ctx: Option<&ActiveNodeContext>,
) -> Result<String> {
    // Resolve Git from the admitted physical file, including linked repositories.
    let git_directory = file.parent().context("delta file has no parent")?;
    let path = file
        .file_name()
        .and_then(|name| name.to_str())
        .context("delta filename is not UTF-8")?;
    let ctx_revs = node_ctx.map(|c| {
        (
            c.is_in_place,
            c.claim_tree.as_deref(),
            c.baseline_commit.as_deref(),
        )
    });
    let revision = shields::resolve_delta_revision(baseline, ctx_revs);
    let diff = acdd_core::git::diff_worktree_file_against_rev(git_directory, &revision, path, 3)?;
    ensure!(
        diff.len() <= 5 * 1024 * 1024,
        "delta exceeds reader byte limit"
    );
    Ok(diff)
}

/// Produce at most three lines of copy-ready calls, only for confirmed signals.
#[allow(clippy::too_many_arguments)]
fn render_read_hints(
    root: &Path,
    conn: Option<&CodeMapReader>,
    adapter: &Adapter,
    path: &str,
    value: &Value,
    node_ctx: Option<&ActiveNodeContext>,
    preloaded: Option<&shields::PreloadedReadData>,
    out_of_scope: bool,
) -> Result<String> {
    let mut calls: Vec<(&str, String)> = Vec::new();
    if let Some(conn) = conn {
        if adapter.modules.is_enabled("codemap") {
            let selector = value["node"]["id"].as_str().unwrap_or(path);
            let signals = &value["graph_pulse"];
            if signals["edges"].as_u64().unwrap_or(0) > 0 {
                calls.push((
                    "code_map_explain",
                    format!("code_map_explain(selector: {})", json!(selector)),
                ));
                calls.push((
                    "code_map_impact",
                    format!("code_map_impact(selector: {})", json!(selector)),
                ));
            }
            if signals["covering_tests"].as_u64().unwrap_or(0) > 0 {
                calls.push((
                    "code_map_query",
                    format!(
                        "code_map_query(operation: \"tests\", selector: {})",
                        json!(selector)
                    ),
                ));
            }
            if value["node"]["id"].is_string()
                && signals["implementations"].as_u64().unwrap_or(0) > 0
            {
                calls.push((
                    "code_map_query",
                    format!(
                        "code_map_query(operation: \"implementations\", selector: {})",
                        json!(selector)
                    ),
                ));
            }
        }
        if adapter.modules.is_enabled("docs") {
            let id = value["node"]["id"].as_str().unwrap_or("");
            let section: Option<(String, String)> = if let Some(pre) = preloaded {
                if !id.is_empty() {
                    pre.id_doc_hints.get(id).cloned().flatten()
                } else {
                    pre.doc_hints.get(path).cloned().flatten()
                }
            } else {
                doc_hint_for_path_or_id(conn, path, id)?
            };
            if let Some((doc_path, section)) = section {
                calls.push((
                    "get_doc",
                    format!(
                        "get_doc(path: {}, section: {})",
                        json!(doc_path),
                        json!(section)
                    ),
                ));
                calls.push((
                    "acdd_search",
                    format!(
                        "acdd_search(query: {}, path: {}, scope: \"docs\")",
                        json!(section),
                        json!(doc_path)
                    ),
                ));
            }
        }
    }
    if let Some(ctx) = node_ctx {
        if out_of_scope {
            calls.push((
                "acdd_state",
                format!(
                    "acdd_state(action: \"extend_scope\", run: {}, node: {}, paths: [{}])",
                    json!(ctx.run_id.as_str()),
                    json!(ctx.node_cursor),
                    json!(path)
                ),
            ));
        }
        if ctx.has_command {
            calls.push((
                "acdd_verify",
                format!(
                    "acdd_verify(run: {}, node: {})",
                    json!(ctx.run_id.as_str()),
                    json!(ctx.node_cursor)
                ),
            ));
        }
        calls.push((
            "acdd_blackboard",
            format!(
                "acdd_blackboard(action: \"read\", run: {}, node: {})",
                json!(ctx.run_id.as_str()),
                json!(ctx.node_cursor)
            ),
        ));
    }
    let mut groups = [Vec::new(), Vec::new(), Vec::new()];
    for (tool, call) in calls
        .into_iter()
        .filter(|(tool, _)| !filter_subsystem_tools([*tool], &adapter.modules).is_empty())
    {
        let group = if tool.starts_with("code_map_") {
            0
        } else if matches!(tool, "get_doc" | "acdd_search") {
            1
        } else {
            2
        };
        let call = format!(
            "{}, worktree: {})",
            call.trim_end_matches(')'),
            json!(root.to_string_lossy())
        );
        groups[group].push(call);
    }
    Ok(groups
        .into_iter()
        .filter(|group| !group.is_empty())
        .map(|group| group.join("; "))
        .collect::<Vec<_>>()
        .join("\n"))
}

#[cfg(test)]
mod tests {
    use crate::db::source::check_sensitive_path_with_case as sensitive_with_case;
    use acdd_core::config::Adapter;

    #[test]
    fn long_line_overrun_is_a_typed_signal_not_message_text() {
        let mut value = serde_json::json!({"content": "x".repeat(4096)});
        let err = super::trim_lines_to_inline_cap(&mut value, 7, 64).unwrap_err();
        assert!(err.is::<super::LineTooLong>(), "{err}");
        assert!(!anyhow::anyhow!("LINE_TOO_LONG: reworded").is::<super::LineTooLong>());
    }

    #[test]
    fn sensitive_policy_honors_case_insensitive_volume_flag() {
        let adapter = Adapter {
            sensitive: vec![".env*".into(), "secrets/**".into()],
            ..Default::default()
        };

        assert!(sensitive_with_case(&adapter, ".env.local", false).is_err());
        assert!(sensitive_with_case(&adapter, ".ENV.local", false).is_ok());
        assert!(sensitive_with_case(&adapter, ".ENV.local", true).is_err());
        assert!(sensitive_with_case(&adapter, "SECRETS/token.txt", true).is_err());
        assert!(sensitive_with_case(&adapter, "src/lib.rs", true).is_ok());
    }
}
