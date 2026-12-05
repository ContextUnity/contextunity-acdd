//! Layered reader shared by the CLI and MCP transports.

use acdd_core::response::{Detail, QueryOptions, SourceOptions};
use acdd_core::{
    config::{resolve_file_path, Adapter},
    model::{ReadBounds, ReadMode, ReadResult},
    subsystems::{disabled_read_mode_error, filter_subsystem_tools},
};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    fs::File,
    io::{BufRead, BufReader, Read},
    path::Path,
};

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

/// Strips workspace root prefix from absolute paths, resolving to workspace-relative path.
pub fn strip_root_path(path: &str, root: &Path) -> Option<String> {
    let p = Path::new(path);
    if !p.is_absolute()
        || p.components()
            .any(|part| part == std::path::Component::ParentDir)
    {
        return None;
    }
    if p.ancestors().any(|component| {
        !acdd_core::fs::is_system_root_symlink(component)
            && std::fs::symlink_metadata(component)
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
    }) {
        return None;
    }
    if let Ok(rel) = p.strip_prefix(root) {
        return Some(rel.to_string_lossy().into_owned());
    }
    if let (Some(can_p), Ok(can_root)) = (
        acdd_core::fs::canonicalize_with_missing_tail(p),
        root.canonicalize(),
    ) {
        if let Ok(rel) = can_p.strip_prefix(&can_root) {
            return Some(rel.to_string_lossy().into_owned());
        }
    }
    let root_str = root.to_string_lossy();
    let root_trimmed = root_str.trim_end_matches('/');
    if let Some(rest) = path.strip_prefix(root_trimmed) {
        if rest.is_empty() {
            return Some(String::new());
        }
        if rest.starts_with([std::path::MAIN_SEPARATOR, '/']) {
            return Some(rest[1..].to_owned());
        }
    }
    None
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

use acdd_index::db::source::check_sensitive_path_with_case as sensitive_with_case;
use acdd_index::scanner::{workspace_files, PathPatterns, WalkOptions};

fn admitted_file(root: &Path, adapter: &Adapter, path: &str) -> Result<std::path::PathBuf> {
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
    pub run_id: acdd_core::ids::RunId,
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
    response
}

fn serialized_pretty_json_len(value: &Value) -> usize {
    serde_json::to_string_pretty(value)
        .and_then(|pretty| {
            serde_json::to_string(&pretty).map(|wire| wire.len() + MCP_JSONRPC_TEXT_ENVELOPE_BYTES)
        })
        .unwrap_or(usize::MAX)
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
            bail!(
                "LINE_TOO_LONG: line {start_line} exceeds inline serialized byte limit ({cap} bytes); use detail=\"full\" (48 KiB) or mode=\"search\" with a pattern"
            );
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
    conn: Option<&Connection>,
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
    let preloaded_gov = adapter
        .modules
        .is_enabled("codemap")
        .then(|| {
            conn.and_then(|c| {
                acdd_index::db::reader::preload_governance(
                    c,
                    &gov_paths,
                    protected,
                    request.resolved_mode() == ReadMode::Outline,
                )
                .ok()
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
                        preloaded_gov.as_ref(),
                        budget,
                    ) {
                        Ok(mut val) => {
                            let content = rendered_content(&val).unwrap_or("").to_owned();
                            val.as_object_mut().and_then(|obj| obj.remove("content"));
                            Ok(Some((format!("### {p}\n\n{content}"), val)))
                        }
                        Err(e) if e.to_string().contains("LINE_TOO_LONG") => {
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
        preloaded_gov.as_ref(),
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
    conn: &Connection,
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
        acdd_index::db::reader::batch_enclosing_ranges(conn, path, &[(start, end)])?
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
    conn: Option<&Connection>,
) -> Result<Value> {
    let conn = conn.context("snippet requires the code index")?;
    let selector = request
        .selector
        .as_deref()
        .or(request.path.as_deref())
        .context("snippet requires selector")?;
    // Resolve metadata first; enforce policy before the snippet owner reads source.
    let inspection = acdd_index::db::reader::inspect_paged_with_path(
        conn,
        selector,
        request
            .path
            .as_deref()
            .filter(|_| request.selector.is_some()),
        false,
        page,
    )?;
    let path = inspection["node"]["path"]
        .as_str()
        .context("selected symbol has no path")?;
    admitted_file(root, adapter, path)?;
    let mut value = acdd_index::db::symbols::snippet_paged_with_response_budget(
        conn,
        root,
        selector,
        request
            .path
            .as_deref()
            .filter(|_| request.selector.is_some()),
        source,
        page,
        adapter.response.max_output_bytes,
    )?;
    if let (Some(start), Some(end)) = (
        value["source_preview"]["start_line"].as_u64(),
        value["source_preview"]["end_line"].as_u64(),
    ) {
        value["header"] = json!(format!(
            "{} {} in {path}:{start}-{end}",
            value["node"]["kind"].as_str().unwrap_or("symbol"),
            value["node"]["qualname"]
                .as_str()
                .or(value["node"]["name"].as_str())
                .unwrap_or(selector)
        ));
    }
    Ok(value)
}

fn read_outline_content(
    adapter: &Adapter,
    file: &Path,
    path: &str,
    markdown: bool,
) -> Result<(String, bool)> {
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
    let text = String::from_utf8(bytes).context("outline file is not valid UTF-8")?;
    if markdown {
        return Ok((
            acdd_index::docs::render_outline(path, &text, &adapter.spec_paths())?,
            false,
        ));
    }
    let profile = acdd_index::languages::for_path(file)
        .context("no compiled language profile for outline")?;
    let facts = acdd_index::ast::extract(path, profile.id(), &text)?;
    let content = facts
        .nodes
        .iter()
        .filter(|n| n.kind != acdd_index::models::tags::NodeKind::Module)
        .map(|n| {
            format!(
                "{}:{} {} {}",
                n.line,
                n.end_line,
                n.kind,
                n.detail_str(acdd_index::models::NodeDetailKey::SIGNATURE)
                    .unwrap_or(&n.qualname)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok((content, false))
}

fn read_non_snippet_value(
    root: &Path,
    adapter: &Adapter,
    request: &ReadRequest,
    mode: ReadMode,
    markdown: bool,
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
    let (content, truncated, next_start_line, single_file) = if mode == ReadMode::Search
        && is_directory_or_glob_search(root, adapter, path)?
    {
        let (content, truncated) = search_directory_or_glob(root, adapter, path, &bounds, request)?;
        (content, truncated, None, false)
    } else {
        let file = admitted_file(root, adapter, path)?;
        let (content, truncated, next_start_line) = match mode {
            ReadMode::Delta => (
                compute_file_delta(root, &file, request.baseline.as_deref(), node_ctx)?,
                false,
                None,
            ),
            ReadMode::Outline => {
                let (content, truncated) = read_outline_content(adapter, &file, path, markdown)?;
                (content, truncated, None)
            }
            _ => extract_file_slice(&file, mode, &bounds, request, max_slice_bytes)?,
        };
        (content, truncated, next_start_line, true)
    };
    let mut val = serde_json::to_value(ReadResult {
        path: path.into(),
        mode,
        content,
        truncated,
    })?;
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
    conn: Option<&Connection>,
    node_ctx: Option<&ActiveNodeContext>,
    preloaded_gov: Option<&acdd_index::db::reader::PreloadedGovernance>,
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
    let mut value = if mode == ReadMode::Snippet {
        read_snippet_value(root, adapter, request, page, source, conn)?
    } else {
        let (val, returned) = read_non_snippet_value(
            root,
            adapter,
            request,
            mode,
            markdown,
            node_ctx,
            inline_budget,
        )?;
        if returned {
            return Ok(val);
        }
        val
    };
    let path = value["node"]["path"]
        .as_str()
        .or(request.path.as_deref())
        .unwrap_or("")
        .to_owned();
    if adapter.modules.is_enabled("codemap") {
        if let Some(conn) = conn {
            let pulse = graph_signals(conn, &path, value.get("node"), adapter, preloaded_gov)?;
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
            find_enclosing_symbol(conn, &path, start, end_line)?.map(|(kind, name)| {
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

struct SearchMatcher<'a> {
    pattern: &'a str,
    regex: Option<regex::Regex>,
}

impl<'a> SearchMatcher<'a> {
    fn new(request: &'a ReadRequest) -> Result<Self> {
        let pattern = request
            .pattern
            .as_deref()
            .context("search requires pattern")?;
        ensure!(!pattern.is_empty(), "search pattern must not be empty");
        let regex = request
            .regex
            .then(|| regex::Regex::new(pattern))
            .transpose()?;
        Ok(Self { pattern, regex })
    }

    fn is_match(&self, line: &str) -> bool {
        self.regex
            .as_ref()
            .map_or_else(|| line.contains(self.pattern), |r| r.is_match(line))
    }
}

fn split_linked_workspace<'a>(
    root: &'a Path,
    adapter: &'a Adapter,
    raw_path: &'a str,
) -> Result<(&'a Path, Cow<'a, str>, Option<String>)> {
    if raw_path.starts_with('[') {
        if let Some((prefix, rest)) = raw_path.split_once("]/") {
            let ws_name = prefix.trim_start_matches('[');
            if let Some(lw) = adapter.linked_workspaces.iter().find(|w| w.name == ws_name) {
                return Ok((
                    lw.path.as_path(),
                    Cow::Borrowed(rest.strip_prefix("./").unwrap_or(rest)),
                    Some(format!("[{ws_name}]/")),
                ));
            }
        }
    }
    // Absolute spellings inside a linked workspace map to that owning root and its `[name]/` prefix.
    for lw in &adapter.linked_workspaces {
        if let Some(rel) = strip_root_path(raw_path, &lw.path) {
            return Ok((&lw.path, Cow::Owned(rel), Some(format!("[{}]/", lw.name))));
        }
    }
    let rel = raw_path.strip_prefix("./").unwrap_or(raw_path);
    Ok((root, Cow::Borrowed(rel), None))
}

fn has_glob_meta(path: &str) -> bool {
    path.contains(['*', '?', '[', ']'])
}

fn is_directory_or_glob_search(root: &Path, adapter: &Adapter, path: &str) -> Result<bool> {
    let (_, rel_spec, linked) = split_linked_workspace(root, adapter, path)?;
    let rel_spec = rel_spec.as_ref();
    if linked.is_none() && path.starts_with('[') && path.contains("]/") {
        return Ok(false);
    }
    if rel_spec.is_empty() || rel_spec == "." || has_glob_meta(rel_spec) {
        return Ok(true);
    }
    Ok(resolve_file_path(root, adapter, path)
        .map(|resolved| resolved.is_dir())
        .unwrap_or(false))
}

fn is_binary_prefix(file: &Path) -> Result<bool> {
    let mut prefix = [0; 8192];
    let count = File::open(file)?.read(&mut prefix)?;
    Ok(prefix[..count].contains(&0))
}

fn normalize_rel_display(path: &Path) -> String {
    path.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Single reader owner of configured and built-in sensitive checks for an owner-relative `rel`:
/// the owner-relative identity plus, for linked owners, the `[name]/rel` display identity, both
/// under the owning base volume's case rule (direct file, directory, glob, and batch reads).
fn check_scope_sensitive(
    adapter: &Adapter,
    rel: &str,
    linked_prefix: Option<&str>,
    base_ci: bool,
) -> Result<()> {
    if let Some(prefix) = linked_prefix {
        sensitive_with_case(adapter, &format!("{prefix}{rel}"), base_ci)?;
    }
    sensitive_with_case(adapter, rel, base_ci)
}

/// Linked owner of a searched subtree other than the search base: canonical root, `[name]/`
/// prefix, and the owner's volume case rule.
type NestedOwner<'a> = (&'a Path, String, bool);

/// Checks a canonical searched `path` against every nested linked owner containing it, so walked
/// files keep the policy identity of the workspace that owns them (as direct reads do).
fn check_nested_owners(adapter: &Adapter, owners: &[NestedOwner<'_>], path: &Path) -> Result<()> {
    for (owner, prefix, owner_ci) in owners {
        if let Ok(rel) = path.strip_prefix(owner) {
            let rel = normalize_rel_display(rel);
            if !rel.is_empty() {
                check_scope_sensitive(adapter, &rel, Some(prefix), *owner_ci)?;
            }
        }
    }
    Ok(())
}

struct SearchScope<'a> {
    base_root: &'a Path,
    base_ci: bool,
    walk_dir: std::path::PathBuf,
    canonical_walk: std::path::PathBuf,
    nested_owners: Vec<NestedOwner<'a>>,
    glob_matcher: Option<PathPatterns>,
    linked_prefix: Option<String>,
}

fn resolve_search_scope<'a>(
    root: &'a Path,
    adapter: &'a Adapter,
    raw_path: &'a str,
) -> Result<Option<SearchScope<'a>>> {
    let (base_root, rel_spec, linked_prefix) = split_linked_workspace(root, adapter, raw_path)?;
    let rel_spec = rel_spec.as_ref();
    let base_ci = acdd_core::fs::is_case_insensitive_volume(base_root);
    ensure!(
        !rel_spec.starts_with('/')
            && !rel_spec.contains('\\')
            && !rel_spec.contains('\0')
            && !Path::new(rel_spec)
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir)),
        "path must be a relative plain path without parent traversal"
    );
    let is_glob = has_glob_meta(rel_spec);
    let (walk_dir, glob_matcher) = if is_glob {
        let mut prefix_parts = Vec::new();
        for segment in rel_spec.split('/').filter(|s| !s.is_empty() && *s != ".") {
            if has_glob_meta(segment) {
                break;
            }
            prefix_parts.push(segment);
        }
        let walk_dir = if prefix_parts.is_empty() {
            base_root.to_path_buf()
        } else {
            let prefix_rel = prefix_parts.join("/");
            check_scope_sensitive(adapter, &prefix_rel, linked_prefix.as_deref(), base_ci)?;
            let dir = acdd_core::fs::checked_child(base_root, Path::new(&prefix_rel))?;
            if !dir.is_dir() {
                return Ok(None);
            }
            dir
        };
        let matcher = acdd_core::path_policy::normalize_rel_path(rel_spec)
            .context("search glob pattern must name a workspace-relative path")
            .and_then(|pattern| PathPatterns::glob(&pattern))
            .with_context(|| format!("invalid search glob pattern '{raw_path}'"))?;
        (walk_dir, Some(matcher))
    } else {
        if rel_spec != "." && !rel_spec.is_empty() {
            check_scope_sensitive(adapter, rel_spec, linked_prefix.as_deref(), base_ci)?;
        }
        let walk_dir = if rel_spec.is_empty() || rel_spec == "." {
            base_root.to_path_buf()
        } else {
            acdd_core::fs::checked_child(base_root, Path::new(rel_spec))?
        };
        ensure!(
            walk_dir.exists(),
            "FILE_NOT_FOUND: file '{raw_path}' does not exist"
        );
        (walk_dir, None)
    };
    let canonical_base = base_root.canonicalize()?;
    let canonical_walk = walk_dir.canonicalize()?;
    let nested_owners: Vec<NestedOwner<'a>> = adapter
        .linked_workspaces
        .iter()
        .filter(|lw| {
            lw.path != canonical_base
                && (lw.path.starts_with(&canonical_walk) || canonical_walk.starts_with(&lw.path))
        })
        .map(|lw| {
            let owner_ci = acdd_core::fs::is_case_insensitive_volume(&lw.path);
            (lw.path.as_path(), format!("[{}]/", lw.name), owner_ci)
        })
        .collect();
    check_nested_owners(adapter, &nested_owners, &canonical_walk)?;
    Ok(Some(SearchScope {
        base_root,
        base_ci,
        walk_dir,
        canonical_walk,
        nested_owners,
        glob_matcher,
        linked_prefix,
    }))
}

fn search_directory_or_glob(
    root: &Path,
    adapter: &Adapter,
    raw_path: &str,
    bounds: &ReadBounds,
    request: &ReadRequest,
) -> Result<(String, bool)> {
    const MAX_SEARCH_BYTES: usize = 48 * 1024;
    let start = bounds.start_line.unwrap_or(1);
    let count = bounds.line_count.unwrap_or(100);
    ensure!(
        start > 0 && count > 0 && count <= 10000,
        "line bounds require start_line >= 1 and line_count 1..=10000"
    );
    let matcher = SearchMatcher::new(request)?;
    let context = request.context.unwrap_or(0).min(100);
    let targets_archive = raw_path.split('/').any(|segment| segment == "archive");
    let Some(scope) = resolve_search_scope(root, adapter, raw_path)? else {
        return Ok((String::new(), false));
    };

    let SearchScope {
        base_root,
        base_ci,
        walk_dir,
        canonical_walk,
        nested_owners,
        glob_matcher,
        linked_prefix,
    } = scope;

    let mut output = String::new();
    let mut kept = 0;
    let mut truncated = false;

    let options = WalkOptions {
        skip_hidden: true,
        ignore_requires_git: true,
        sort_by_name: true,
        ..WalkOptions::default()
    };
    let files = workspace_files(&walk_dir, options, move |name| {
        name != ".git" && name != ".acdd" && (targets_archive || name != "archive")
    });

    for file in files {
        let path = file.as_path();
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let Ok(rel) = path.strip_prefix(base_root) else {
            continue;
        };
        let rel_str = normalize_rel_display(rel);
        if !targets_archive && (rel_str.starts_with("archive/") || rel_str.contains("/archive/")) {
            continue;
        }
        if glob_matcher
            .as_ref()
            .is_some_and(|matcher| !matcher.matches(&rel_str))
        {
            continue;
        }
        if check_scope_sensitive(adapter, &rel_str, linked_prefix.as_deref(), base_ci).is_err() {
            continue;
        }
        let Ok(walk_rel) = path.strip_prefix(&walk_dir) else {
            continue;
        };
        if check_nested_owners(adapter, &nested_owners, &canonical_walk.join(walk_rel)).is_err() {
            continue;
        }
        let display_path = match &linked_prefix {
            Some(prefix) => format!("{prefix}{rel_str}"),
            None => rel_str.clone(),
        };
        if meta.len() > adapter.limits.max_file_bytes {
            continue;
        }
        if is_binary_prefix(path).unwrap_or(true) {
            continue;
        }

        let file_truncated = scan_matching_lines(
            path,
            start,
            count,
            context,
            MAX_SEARCH_BYTES,
            Some(&display_path),
            &matcher,
            &mut output,
            &mut kept,
        )?;
        if file_truncated {
            truncated = true;
            break;
        }
    }
    Ok((output, truncated))
}

fn push_formatted_match_line(
    output: &mut String,
    group_path: Option<&str>,
    wrote_header: &mut bool,
    number: usize,
    text: &str,
) {
    if let Some(p) = group_path {
        if !*wrote_header {
            if !output.is_empty() {
                output.push('\n');
            }
            output.push_str(&format!("## {p}\n"));
            *wrote_header = true;
        }
    }
    output.push_str(&format!("{number}: {text}"));
    if !output.ends_with('\n') {
        output.push('\n');
    }
}

fn flush_prior_context(
    prior: &std::collections::VecDeque<(usize, String)>,
    last: &mut usize,
    kept: &mut usize,
    (count, max_bytes): (usize, usize),
    group_path: Option<&str>,
    wrote_header: &mut bool,
    output: &mut String,
) {
    for (n, text) in prior {
        let header_cost = if !*wrote_header {
            group_path.map_or(0, |p| p.len() + 5)
        } else {
            0
        };
        if *n > *last && *kept < count && output.len() + header_cost + text.len() + 32 <= max_bytes
        {
            push_formatted_match_line(output, group_path, wrote_header, *n, text);
            *kept += 1;
            *last = *n;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_matching_lines(
    file: &Path,
    start: usize,
    count: usize,
    context: usize,
    max_bytes: usize,
    path_prefix: Option<&str>,
    matcher: &SearchMatcher<'_>,
    output: &mut String,
    kept: &mut usize,
) -> Result<bool> {
    let mut prior: std::collections::VecDeque<(usize, String)> = std::collections::VecDeque::new();
    let mut after = 0;
    let mut last = 0;
    let mut wrote_header = false;
    let mut reader = BufReader::new(File::open(file)?);
    let mut raw_line = Vec::new();
    let mut number = 0;
    let saved_len = output.len();
    let saved_kept = *kept;
    loop {
        raw_line.clear();
        let bytes = reader
            .by_ref()
            .take(1024 * 1024 + 1)
            .read_until(b'\n', &mut raw_line)?;
        if bytes == 0 {
            return Ok(false);
        }
        if bytes > 1024 * 1024 {
            if path_prefix.is_some() {
                output.truncate(saved_len);
                *kept = saved_kept;
                return Ok(false);
            }
            anyhow::bail!("line exceeds reader byte limit");
        }
        let line = match std::str::from_utf8(&raw_line) {
            Ok(s) => s.to_owned(),
            Err(err) => {
                if path_prefix.is_some() {
                    output.truncate(saved_len);
                    *kept = saved_kept;
                    return Ok(false);
                }
                return Err(err.into());
            }
        };
        number += 1;
        if number < start {
            continue;
        }
        let matched = matcher.is_match(&line);
        if matched {
            after = context + 1;
        }
        if after > 0 {
            if matched {
                flush_prior_context(
                    &prior,
                    &mut last,
                    kept,
                    (count, max_bytes),
                    path_prefix,
                    &mut wrote_header,
                    output,
                );
            }
            let header_cost = if !wrote_header {
                path_prefix.map_or(0, |p| p.len() + 5)
            } else {
                0
            };
            if *kept >= count || output.len() + header_cost + line.len() + 32 > max_bytes {
                return Ok(true);
            }
            push_formatted_match_line(output, path_prefix, &mut wrote_header, number, &line);
            *kept += 1;
            last = number;
        }
        after = after.saturating_sub(1);
        prior.push_back((number, line));
        while prior.len() > context {
            prior.pop_front();
        }
    }
}

/// Read bounded text windows or matching lines without loading the complete file.
fn extract_file_slice(
    file: &Path,
    mode: ReadMode,
    bounds: &ReadBounds,
    request: &ReadRequest,
    max_slice_bytes: usize,
) -> Result<(String, bool, Option<usize>)> {
    let start = bounds.start_line.unwrap_or(1);
    let count = bounds.line_count.unwrap_or(100);
    ensure!(
        start > 0 && count > 0 && count <= 10000,
        "line bounds require start_line >= 1 and line_count 1..=10000"
    );
    let matcher = (mode == ReadMode::Search)
        .then(|| SearchMatcher::new(request))
        .transpose()?;
    let context = request.context.unwrap_or(0).min(100);
    let mut output = String::new();
    let mut kept = 0;
    if let Some(ref matcher) = matcher {
        let truncated = scan_matching_lines(
            file,
            start,
            count,
            context,
            max_slice_bytes,
            None,
            matcher,
            &mut output,
            &mut kept,
        )?;
        return Ok((output, truncated, None));
    }
    let mut truncated = false;
    let mut next_start_line = None;
    let mut reader = BufReader::new(File::open(file)?);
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
                bail!(
                    "LINE_TOO_LONG: line {number} exceeds inline byte limit ({} > {max_slice_bytes}); use detail=\"full\" (48 KiB) or mode=\"search\" with a pattern",
                    line_escaped.max(line_raw)
                );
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
    let node_baseline = if baseline.is_none() {
        node_ctx.and_then(|ctx| {
            if ctx.is_in_place {
                ctx.claim_tree
                    .clone()
                    .or_else(|| ctx.baseline_commit.clone())
            } else {
                ctx.baseline_commit
                    .clone()
                    .or_else(|| ctx.claim_tree.clone())
            }
        })
    } else {
        None
    };
    let revision = baseline.or(node_baseline.as_deref()).unwrap_or("HEAD");
    let diff = acdd_core::git::diff_worktree_file_against_rev(git_directory, revision, path, 3)?;
    ensure!(
        diff.len() <= 5 * 1024 * 1024,
        "delta exceeds reader byte limit"
    );
    Ok(diff)
}

fn graph_signals(
    conn: &Connection,
    path: &str,
    node: Option<&Value>,
    adapter: &Adapter,
    preloaded_gov: Option<&acdd_index::db::reader::PreloadedGovernance>,
) -> Result<Value> {
    let id = node.and_then(|n| n["id"].as_str()).unwrap_or("");
    let (edges, callers, implementations, invariants): (u64,u64,u64,u64) = conn.query_row(
        "WITH selected(hash) AS (SELECT n.node_hash FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE (?1!='' AND n.id=?1) OR (?1='' AND p.path=?2)) SELECT count(*),count(DISTINCT CASE WHEN e.kind='calls' AND e.dst_hash IN (SELECT hash FROM selected) THEN e.src_hash END),coalesce(sum(e.kind IN ('implements','inherits') AND e.dst_hash IN (SELECT hash FROM selected)),0),coalesce(sum(e.kind='governs' AND e.dst_hash IN (SELECT hash FROM selected)),0) FROM edges e WHERE e.src_hash IN (SELECT hash FROM selected) OR e.dst_hash IN (SELECT hash FROM selected)",
        params![id,path], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    let page = QueryOptions::resolve(&adapter.response, Some(1), 0, None, None)?;
    let tests = acdd_index::db::symbols::tests_paged_with_path(
        conn,
        if id.is_empty() { path } else { id },
        None,
        "inbound",
        &page,
    )
    .ok()
    .filter(|v| v["discovery_method"] == "graph")
    .and_then(|v| v["nodes"]["total"].as_u64())
    .unwrap_or(0);
    let mut pulse = serde_json::Map::new();
    for (key, val) in [
        ("edges", edges),
        ("callers", callers),
        ("covering_tests", tests),
        ("implementations", implementations),
        ("invariants", invariants),
    ] {
        if val > 0 {
            pulse.insert(key.into(), json!(val));
        }
    }
    if let Some(gov) = preloaded_gov {
        let lang = node.and_then(|n| n["language"].as_str());
        let (zones, arch_rules) =
            gov.zones_and_rules_for_file(path, lang.filter(|l| !l.is_empty()));
        if !zones.is_empty() {
            pulse.insert("zones".into(), json!(zones));
        }
        if !arch_rules.is_empty() {
            pulse.insert("arch_rules".into(), json!(arch_rules));
        }
    }
    Ok(Value::Object(pulse))
}

/// Produce at most three lines of copy-ready calls, only for confirmed signals.
fn render_read_hints(
    root: &Path,
    conn: Option<&Connection>,
    adapter: &Adapter,
    path: &str,
    value: &Value,
    node_ctx: Option<&ActiveNodeContext>,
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
            let mut stmt = conn.prepare("SELECT DISTINCT d.path,d.section_title FROM doc_sections d LEFT JOIN nodes dn ON dn.id=d.doc_id LEFT JOIN edges e ON e.src_hash=dn.node_hash AND e.kind IN ('documents','governs') LEFT JOIN nodes target ON target.node_hash=e.dst_hash LEFT JOIN path_dictionary p ON p.path_id=target.path_id WHERE d.path=?1 OR (?2!='' AND target.id=?2) OR (?2='' AND p.path=?1) ORDER BY d.path,d.section_title LIMIT 1")?;
            let section: Option<(String, String)> = stmt
                .query_map(params![path, id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .next()
                .transpose()?;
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
                    "search_docs",
                    format!(
                        "search_docs(query: {}, path: {})",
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
        } else if matches!(tool, "get_doc" | "search_docs") {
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
    use acdd_core::config::Adapter;
    use acdd_index::db::source::check_sensitive_path_with_case as sensitive_with_case;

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
