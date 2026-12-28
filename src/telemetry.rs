//! W3C Trace Context span correlation (`SpanGuard`), `traces.jsonl` persistence, and debug logging.

use acdd_core::fs::confined_dirs::ensure_confined_dir_all;
use acdd_core::fs::confined_io::open_confined;
use acdd_core::git::primary_worktree_root;
use acdd_core::platform::lock::acquire_exclusive;
use acdd_core::platform::telemetry::{
    now_utc_iso_ms, SpanId, TraceId, TraceParent, WorktreeSpanContext,
};
use acdd_state::git_ops::worktree::resolve_repo_layout;
use acdd_state::usecases::lifecycle::prune_old_run_trace_dirs_for_state_db;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

const MAX_SPAN_ERROR_BYTES: usize = 240;

fn compact_error_summary(raw: &str) -> String {
    let mut out = String::new();
    for word in raw.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        if out.len() > MAX_SPAN_ERROR_BYTES {
            break;
        }
    }
    if out.len() > MAX_SPAN_ERROR_BYTES {
        let cut = acdd_core::format::json::utf8_floor_boundary(
            &out,
            MAX_SPAN_ERROR_BYTES.saturating_sub(3),
        );
        out.truncate(cut);
        out.push_str("...");
    }
    out
}

/// Default maximum total size (in MiB) across retained `.acdd/run/*` trace directories.
const DEFAULT_MAX_RETAINED_TRACE_MIB: u64 = 128;
const DEBUG_LOG_PREFIX: &str = "command-log-debug--";
const DEBUG_LOG_SUFFIX: &str = ".jsonl";

/// W3C Trace Context span guard recording bounded span events into `<primary_worktree>/.acdd/run/<run_id>/traces.jsonl`.
pub struct SpanGuard {
    root: PathBuf,
    state_db: Option<PathBuf>,
    context: Option<WorktreeSpanContext>,
    trace_id: TraceId,
    span_id: SpanId,
    parent_span_id: Option<SpanId>,
    operation: String,
    retain_traces: usize,
    max_retained_trace_mib: u64,
    started_at: Instant,
    started_utc: String,
    status: String,
    attributes: Map<String, Value>,
    debug_log: Option<PendingDebugLog>,
    finished: bool,
}

impl SpanGuard {
    /// Start a new span guard from an optional [`WorktreeSpanContext`].
    pub fn from_worktree_context(
        root: &Path,
        ctx: Option<&WorktreeSpanContext>,
        operation: &str,
        retain_traces: usize,
    ) -> Self {
        let env_parent = acdd_core::config::AcddEnv::from_process()
            .traceparent
            .and_then(|raw| TraceParent::parse(raw.trim()).ok()); // allow-discard: ignore malformed TRACEPARENT env var
        let (trace_id, parent_span_id) = match (ctx, env_parent) {
            (Some(c), Some(tp)) if c.trace_id == tp.trace_id => (tp.trace_id, Some(tp.span_id)),
            (Some(c), _) => (c.trace_id, Some(c.span_id)),
            (None, Some(tp)) => (tp.trace_id, Some(tp.span_id)),
            (None, None) => (TraceId::new(), None),
        };
        let span_id = SpanId::new();
        Self {
            root: root.to_path_buf(),
            state_db: None,
            context: ctx.cloned(),
            trace_id,
            span_id,
            parent_span_id,
            operation: operation.to_owned(),
            retain_traces: retain_traces.max(1),
            max_retained_trace_mib: DEFAULT_MAX_RETAINED_TRACE_MIB,
            started_at: Instant::now(),
            started_utc: now_utc_iso_ms(),
            status: "ok".to_owned(),
            attributes: Map::new(),
            debug_log: None,
            finished: false,
        }
    }

    /// Override the `state.sqlite` path queried when enforcing active-run-safe trace retention.
    pub fn with_state_db(mut self, state_db: PathBuf) -> Self {
        self.state_db = Some(state_db);
        self
    }

    /// Set the span status label (`"ok"`, `"error"`, etc.).
    pub fn set_status(&mut self, status: &str) {
        self.status = status.to_owned();
    }

    /// Attach a structured attribute to this span.
    pub fn set_attribute(&mut self, key: &str, value: Value) {
        self.attributes.insert(key.to_owned(), value);
    }

    /// Record structured error metadata (`error_code` when known and a compact `error` summary).
    pub fn set_error(&mut self, error_code: Option<&str>, summary: &str) {
        self.set_status("error");
        if let Some(code) = error_code.map(str::trim).filter(|c| !c.is_empty()) {
            self.set_attribute("error_code", Value::String(code.to_owned()));
        }
        let compact = compact_error_summary(summary);
        if !compact.is_empty() {
            self.set_attribute("error", Value::String(compact));
        }
    }

    /// Attach a pending MCP debug log entry to be awaited at [`SpanGuard::finish_async`].
    pub fn set_debug_mcp(
        &mut self,
        root: &Path,
        tool: &str,
        parameters: &str,
        output: &serde_json::Value,
    ) {
        self.debug_log = prepare_mcp_debug_log(root, tool, parameters, output);
    }

    /// Finish and flush this span explicitly.
    pub fn finish(mut self) {
        self.flush();
    }

    /// Finish and await both trace and debug-log persistence without blocking a Tokio runtime thread.
    pub async fn finish_async(mut self) {
        let (span_payload, debug_payload) = self.take_flush_payloads();
        if span_payload.is_some() || debug_payload.is_some() {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "telemetry persistence is best-effort"
            )]
            let _ = tokio::task::spawn_blocking(move || {
                if let Some(payload) = span_payload {
                    flush_payload_sync(payload);
                }
                if let Some(debug) = debug_payload {
                    write_entry_sync(&debug.root, &debug.date, &debug.line);
                }
            })
            .await;
        }
    }

    fn take_flush_payloads(&mut self) -> (Option<SpanFlushPayload>, Option<PendingDebugLog>) {
        if self.finished {
            return (None, None);
        }
        self.finished = true;
        let span_payload = self.context.clone().map(|ctx| SpanFlushPayload {
            root: self.root.clone(),
            state_db: self.state_db.clone(),
            ctx,
            trace_id: self.trace_id,
            span_id: self.span_id,
            parent_span_id: self.parent_span_id,
            operation: self.operation.clone(),
            status: self.status.clone(),
            started_utc: self.started_utc.clone(),
            finished_utc: now_utc_iso_ms(),
            duration_ms: u64::try_from(self.started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
            attributes: self.attributes.clone(),
            retain_traces: self.retain_traces,
            max_retained_trace_mib: self.max_retained_trace_mib,
        });
        let debug_payload = self.debug_log.take();
        (span_payload, debug_payload)
    }

    fn flush(&mut self) {
        let (span_payload, debug_payload) = self.take_flush_payloads();
        if span_payload.is_none() && debug_payload.is_none() {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(move || {
                if let Some(payload) = span_payload {
                    flush_payload_sync(payload);
                }
                if let Some(debug) = debug_payload {
                    write_entry_sync(&debug.root, &debug.date, &debug.line);
                }
            });
        } else {
            if let Some(payload) = span_payload {
                flush_payload_sync(payload);
            }
            if let Some(debug) = debug_payload {
                write_entry_sync(&debug.root, &debug.date, &debug.line);
            }
        }
    }
}

/// Prepared JSONL debug log line awaiting persistence.
struct PendingDebugLog {
    root: PathBuf,
    date: String,
    line: String,
}

struct SpanFlushPayload {
    root: PathBuf,
    state_db: Option<PathBuf>,
    ctx: WorktreeSpanContext,
    trace_id: TraceId,
    span_id: SpanId,
    parent_span_id: Option<SpanId>,
    operation: String,
    status: String,
    started_utc: String,
    finished_utc: String,
    duration_ms: u64,
    attributes: Map<String, Value>,
    retain_traces: usize,
    max_retained_trace_mib: u64,
}

fn flush_payload_sync(payload: SpanFlushPayload) {
    let layout = resolve_repo_layout(&payload.root).ok(); // allow-discard: best-effort trace flush outside git repo
    let primary = layout
        .as_ref()
        .map(|l| l.primary_worktree.clone())
        .or_else(|| primary_worktree_root(&payload.root))
        .unwrap_or_else(|| payload.root.clone());
    // allow-discard: best-effort trace flush falls back to raw primary path
    let primary = acdd_core::fs::canonicalize_path(&primary).unwrap_or(primary);
    let lock_path = layout
        .as_ref()
        .map(|l| l.traces_lock_path.clone())
        .unwrap_or_else(|| primary.join(".acdd/traces.lock"));

    let Ok(_guard) = acquire_exclusive(&lock_path) else {
        return;
    };

    let run_rel_dir = Path::new(".acdd/run").join(payload.ctx.run_id.as_str());
    let rel = run_rel_dir.join("traces.jsonl");
    if ensure_confined_dir_all(&primary, &run_rel_dir).is_ok() {
        let event = json!({
            "kind": "span",
            "trace_id": payload.trace_id,
            "span_id": payload.span_id,
            "parent_span_id": payload.parent_span_id,
            "run_id": payload.ctx.run_id.as_str(),
            "node_id": payload.ctx.node_id,
            "operation": payload.operation,
            "status": payload.status,
            "started_at": payload.started_utc,
            "finished_at": payload.finished_utc,
            "duration_ms": payload.duration_ms,
            "attributes": payload.attributes,
        });
        if let Ok(mut line) = serde_json::to_string(&event) {
            line.push('\n');
            let mut open_opts = OpenOptions::new();
            open_opts.create(true).append(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                open_opts.mode(0o600);
            }
            // allow-discard: best-effort trace persistence
            if let Ok(mut file) = open_confined(&primary, &rel, &mut open_opts) {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "trace persistence is best-effort"
                )]
                let _ = file.write_all(line.as_bytes());
            }
        }
    }

    enforce_trace_retention(
        &primary,
        payload.state_db.as_deref(),
        payload.ctx.run_id.as_str(),
        payload.retain_traces,
        payload.max_retained_trace_mib,
    );
}

impl Drop for SpanGuard {
    fn drop(&mut self) {
        self.flush();
    }
}

fn resolve_retention_state_db(primary: &Path, explicit_state_db: Option<&Path>) -> Option<PathBuf> {
    if let Some(explicit) = acdd_core::config::resolve_custom_db_path(primary, explicit_state_db) {
        return Some(explicit);
    }
    let adapter = acdd_core::config::load_adapter(primary, None).ok()?; // allow-discard: fail closed on retention if config unreadable
    Some(adapter.resolve_state_db_path(primary))
}

fn enforce_trace_retention(
    primary: &Path,
    state_db: Option<&Path>,
    current_run_id: &str,
    retain_traces: usize,
    max_retained_trace_mib: u64,
) {
    let Some(resolved_state_db) = resolve_retention_state_db(primary, state_db) else {
        // Fail closed when workspace config cannot be read/parsed; never guess DB paths and delete run dirs.
        return;
    };
    // Fail closed if `state.sqlite` exists but cannot be opened/queried (corrupt/locked/symlink).
    let max_total_bytes = max_retained_trace_mib.saturating_mul(1024 * 1024);
    #[expect(
        clippy::let_underscore_must_use,
        reason = "retention is best-effort; failures keep traces"
    )]
    // allow-discard: best-effort retention; failures keep traces
    let _ = prune_old_run_trace_dirs_for_state_db(
        primary,
        resolved_state_db,
        retain_traces,
        Some(max_total_bytes),
        Some(current_run_id),
    );
    let today_log = format!(
        "{DEBUG_LOG_PREFIX}{}{DEBUG_LOG_SUFFIX}",
        utc_date_and_timestamp().0
    );
    prune_old_debug_logs(
        primary,
        retain_traces,
        max_retained_trace_mib,
        Some(&today_log),
        None,
    );
}

struct DebugLogCandidate {
    name: String,
    mtime: std::time::SystemTime,
    bytes: u64,
    path: PathBuf,
}

/// Pure retention selector returning debug log paths that exceed count or byte bounds.
fn select_debug_logs_to_prune(
    entries: Vec<DebugLogCandidate>,
    exempt_file: Option<&str>,
    reserved_active_bytes: Option<u64>,
    retain_traces: usize,
    max_total_bytes: u64,
) -> Vec<PathBuf> {
    let mut kept_count = usize::from(exempt_file.is_some() && reserved_active_bytes.is_some());
    let mut kept_bytes = reserved_active_bytes.unwrap_or(0);
    let mut candidates = Vec::new();
    for entry in entries {
        if exempt_file == Some(entry.name.as_str()) {
            if reserved_active_bytes.is_none() {
                kept_count = kept_count.saturating_add(1);
                kept_bytes = kept_bytes.saturating_add(entry.bytes);
            }
        } else {
            candidates.push(entry);
        }
    }
    // Sort newest first by filename (YYYY-MM-DD) descending, then mtime descending.
    candidates.sort_by(|a, b| b.name.cmp(&a.name).then_with(|| b.mtime.cmp(&a.mtime)));

    let max_files = retain_traces.max(1);
    let mut prune = Vec::new();
    let mut iter = candidates.into_iter();
    for candidate in iter.by_ref() {
        let next_bytes = kept_bytes.saturating_add(candidate.bytes);
        if kept_count < max_files && next_bytes <= max_total_bytes {
            kept_count = kept_count.saturating_add(1);
            kept_bytes = next_bytes;
        } else {
            prune.push(candidate.path);
            break;
        }
    }
    prune.extend(iter.map(|c| c.path));
    prune
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveLogAction {
    Append,
    Rotate,
    SkipOversized,
}

fn decide_active_log_action(
    active_bytes: u64,
    entry_bytes: u64,
    max_total_bytes: u64,
) -> ActiveLogAction {
    if entry_bytes > max_total_bytes {
        ActiveLogAction::SkipOversized
    } else if active_bytes.saturating_add(entry_bytes) > max_total_bytes {
        ActiveLogAction::Rotate
    } else {
        ActiveLogAction::Append
    }
}

/// Prunes old or oversized `.acdd/command-log-debug--*.jsonl` files under `retain_traces` and
/// `max_retained_trace_mib` bounds, exempting `exempt_file` and never following symlinks.
fn prune_old_debug_logs(
    primary: &Path,
    retain_traces: usize,
    max_retained_trace_mib: u64,
    exempt_file: Option<&str>,
    reserved_active_bytes: Option<u64>,
) {
    let acdd_dir = primary.join(".acdd");
    let Ok(dir_meta) = std::fs::symlink_metadata(&acdd_dir) else {
        return;
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&acdd_dir) else {
        return;
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with(DEBUG_LOG_PREFIX) || !name.ends_with(DEBUG_LOG_SUFFIX) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        found.push(DebugLogCandidate {
            name: name.to_owned(),
            mtime: meta.modified().unwrap_or(std::time::UNIX_EPOCH),
            bytes: meta.len(),
            path,
        });
    }

    let max_total_bytes = max_retained_trace_mib.saturating_mul(1024 * 1024);
    for old_path in select_debug_logs_to_prune(
        found,
        exempt_file,
        reserved_active_bytes,
        retain_traces,
        max_total_bytes,
    ) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "debug log pruning is best-effort and reruns later"
        )]
        // allow-discard: best-effort retention; failures keep logs
        let _ = std::fs::remove_file(old_path);
    }
}

fn utc_date_and_timestamp() -> (String, String) {
    let timestamp = now_utc_iso_ms();
    let date = timestamp
        .split_once('T')
        .map_or_else(|| timestamp.clone(), |(d, _)| d.to_owned());
    (date, timestamp)
}

fn report_log_error(operation: &str, destination: &Path, error: &dyn std::fmt::Display) {
    #[expect(
        clippy::let_underscore_must_use,
        reason = "stderr is the last-resort sink"
    )]
    let _ = writeln!(
        std::io::stderr().lock(),
        "debug log {operation} {}: {error}",
        destination.display()
    );
}

fn prepare_debug_log(
    root: &Path,
    date: &str,
    entry: &DebugLogEntry<'_>,
) -> Option<PendingDebugLog> {
    let resolved = primary_worktree_root(root).unwrap_or_else(|| root.to_path_buf());
    // allow-discard: best-effort debug log falls back to raw target root
    let target_root = acdd_core::fs::canonicalize_path(&resolved).unwrap_or(resolved);
    let destination = target_root
        .join(".acdd")
        .join(format!("command-log-debug--{date}.jsonl"));
    match serde_json::to_string(entry) {
        Ok(line) => Some(PendingDebugLog {
            root: target_root,
            date: date.to_owned(),
            line,
        }),
        Err(error) => {
            report_log_error("serialize", &destination, &error);
            None
        }
    }
}

/// Prepare an MCP debug log entry for persistence.
fn prepare_mcp_debug_log(
    root: &Path,
    tool: &str,
    parameters: &str,
    output: &serde_json::Value,
) -> Option<PendingDebugLog> {
    let (date_str, time_str) = utc_date_and_timestamp();

    let params_val = serde_json::from_str::<serde_json::Value>(parameters)
        .unwrap_or_else(|_| serde_json::Value::String(parameters.to_owned()));

    let entry = DebugLogEntry::Mcp {
        timestamp: time_str,
        tool,
        parameters: params_val,
        output: output.clone(),
    };

    prepare_debug_log(root, &date_str, &entry)
}

/// Persist a prepared debug log entry.
fn write_pending_debug_log(pending: PendingDebugLog) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn_blocking(move || {
            write_entry_sync(&pending.root, &pending.date, &pending.line);
        });
    } else {
        write_entry_sync(&pending.root, &pending.date, &pending.line);
    }
}

fn write_entry(root: &Path, date: &str, entry: &DebugLogEntry<'_>) {
    if let Some(pending) = prepare_debug_log(root, date, entry) {
        write_pending_debug_log(pending);
    }
}

/// Resolves `retain_traces` once per workspace root for the process lifetime.
fn cached_retain_traces(root: &Path) -> usize {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, usize>>> = OnceLock::new();
    let mut cache = CACHE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    *cache.entry(root.to_path_buf()).or_insert_with(|| {
        acdd_core::config::load_adapter(root, None)
            .map_or(acdd_core::config::DEFAULT_RETAIN_TRACES, |a| {
                a.retain_traces
            })
    })
}

fn write_entry_sync(root: &Path, date: &str, line: &str) {
    let resolved = primary_worktree_root(root).unwrap_or_else(|| root.to_path_buf());
    // allow-discard: best-effort debug log falls back to raw target root
    let target_root = acdd_core::fs::canonicalize_path(&resolved).unwrap_or(resolved);
    let rel_dir = Path::new(".acdd");
    let file_name = format!("{DEBUG_LOG_PREFIX}{date}{DEBUG_LOG_SUFFIX}");
    let rel_file = rel_dir.join(&file_name);
    let directory = target_root.join(rel_dir);
    let destination = target_root.join(&rel_file);
    if let Err(error) = ensure_confined_dir_all(&target_root, rel_dir) {
        report_log_error("create directory", &directory, &error);
        return;
    }
    let retain_traces = cached_retain_traces(&target_root);
    let max_total_bytes = DEFAULT_MAX_RETAINED_TRACE_MIB.saturating_mul(1024 * 1024);
    let entry_bytes = u64::try_from(line.len().saturating_add(1)).unwrap_or(u64::MAX);
    let active_bytes = std::fs::symlink_metadata(&destination)
        .ok()
        .filter(|m| !m.file_type().is_symlink() && m.is_file())
        .map_or(0, |m| m.len());
    let action = decide_active_log_action(active_bytes, entry_bytes, max_total_bytes);
    let resulting_active_bytes = match action {
        ActiveLogAction::SkipOversized => {
            report_log_error(
                "skip oversized entry in",
                &destination,
                &format!("entry {entry_bytes} bytes exceeds {max_total_bytes}-byte cap"),
            );
            return;
        }
        ActiveLogAction::Rotate => entry_bytes,
        ActiveLogAction::Append => active_bytes.saturating_add(entry_bytes),
    };
    prune_old_debug_logs(
        &target_root,
        retain_traces,
        DEFAULT_MAX_RETAINED_TRACE_MIB,
        Some(&file_name),
        Some(resulting_active_bytes),
    );
    let mut open_opts = OpenOptions::new();
    open_opts.create(true);
    if action == ActiveLogAction::Rotate {
        open_opts.write(true).truncate(true);
    } else {
        open_opts.append(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open_opts.mode(0o600);
    }
    let mut file = match open_confined(&target_root, &rel_file, &mut open_opts) {
        Ok(file) => file,
        Err(error) => {
            report_log_error("open", &destination, &error);
            return;
        }
    };
    if let Err(error) = writeln!(file, "{line}") {
        report_log_error("write", &destination, &error);
    }
}

#[derive(Serialize)]
#[serde(tag = "source", rename_all = "snake_case")]
/// Structured event payload written to daily JSONL telemetry logs.
enum DebugLogEntry<'a> {
    /// Entry emitted for a CLI command execution.
    Cli {
        /// UTC timestamp (`HH:MM:SS.mmmZ`) when the CLI event was recorded.
        timestamp: String,
        /// Top-level CLI command name.
        command: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        /// Redacted serialized CLI arguments when present.
        parameters: Option<serde_json::Value>,
        /// Redacted serialized command output or error summary.
        output: serde_json::Value,
    },
    /// Entry emitted for an MCP tool invocation.
    Mcp {
        /// UTC timestamp (`HH:MM:SS.mmmZ`) when the MCP event was recorded.
        timestamp: String,
        /// MCP tool name.
        tool: &'a str,
        /// Redacted JSON tool call arguments.
        parameters: serde_json::Value,
        /// Redacted tool result payload or error summary.
        output: serde_json::Value,
    },
}

/// Appends a redacted CLI execution record to today's debug log when `debug: true` is enabled.
pub fn log_cli(
    root: &Path,
    command: &str,
    parameters: Option<&serde_json::Value>,
    output: &serde_json::Value,
) {
    let (date_str, time_str) = utc_date_and_timestamp();

    let entry = DebugLogEntry::Cli {
        timestamp: time_str,
        command,
        parameters: parameters.cloned(),
        output: output.clone(),
    };

    write_entry(root, &date_str, &entry);
}

#[cfg(test)]
mod tests {
    use super::{
        decide_active_log_action, select_debug_logs_to_prune, ActiveLogAction, DebugLogCandidate,
    };
    use std::path::PathBuf;
    use std::time::{Duration, UNIX_EPOCH};

    fn cand(name: &str, secs: u64, bytes: u64) -> DebugLogCandidate {
        DebugLogCandidate {
            name: name.to_owned(),
            mtime: UNIX_EPOCH + Duration::from_secs(secs),
            bytes,
            path: PathBuf::from(name),
        }
    }

    #[test]
    fn select_debug_logs_to_prune_enforces_count_and_byte_caps() {
        let today = "command-log-debug--2099-01-01.jsonl";
        let old = "command-log-debug--2020-01-01.jsonl";
        let mid = "command-log-debug--2020-01-02.jsonl";
        let new = "command-log-debug--2020-01-03.jsonl";

        let by_count = select_debug_logs_to_prune(
            vec![
                cand(today, 1, 10),
                cand(old, 10, 10),
                cand(mid, 20, 10),
                cand(new, 30, 10),
            ],
            Some(today),
            None,
            2,
            1024,
        );
        assert_eq!(by_count, vec![PathBuf::from(mid), PathBuf::from(old)]);

        // Cleanup without a pending write or on-disk active file must not evict within-bound history.
        let cleanup = select_debug_logs_to_prune(
            vec![cand(mid, 20, 10), cand(new, 30, 10)],
            Some(today),
            None,
            2,
            1024,
        );
        assert!(cleanup.is_empty());
        // New day file not yet on disk still reserves 1 slot on write; reserved bytes evict hist.
        let new_day = select_debug_logs_to_prune(
            vec![cand(mid, 20, 10), cand(new, 30, 10)],
            Some(today),
            Some(50),
            2,
            1024,
        );
        assert_eq!(new_day, vec![PathBuf::from(mid)]);
        let post_write = select_debug_logs_to_prune(
            vec![cand(today, 1, 1), cand(new, 30, 127)],
            Some(today),
            Some(2),
            2,
            128,
        );
        assert_eq!(post_write, vec![PathBuf::from(new)]);

        // Strict oldest-first eviction: 600 fits in 1000, 500 does not, so 100 is also evicted.
        let uneven = select_debug_logs_to_prune(
            vec![cand(new, 30, 600), cand(mid, 20, 500), cand(old, 10, 100)],
            None,
            None,
            10,
            1000,
        );
        assert_eq!(uneven, vec![PathBuf::from(mid), PathBuf::from(old)]);

        assert_eq!(
            decide_active_log_action(900, 50, 1000),
            ActiveLogAction::Append
        );
        assert_eq!(
            decide_active_log_action(960, 50, 1000),
            ActiveLogAction::Rotate
        );
        assert_eq!(
            decide_active_log_action(0, 1001, 1000),
            ActiveLogAction::SkipOversized
        );
    }

    #[test]
    fn span_guard_set_error_records_code_and_compact_summary() {
        use super::{SpanGuard, MAX_SPAN_ERROR_BYTES};
        use serde_json::{json, Value};
        use std::path::Path;

        let mut guard = SpanGuard::from_worktree_context(Path::new("."), None, "op", 1);
        let long_msg = format!("  line1\n\tline2   {}  ", "é".repeat(200));
        guard.set_error(Some("STALE_CLAIM_REVISION"), &long_msg);
        assert_eq!(guard.status, "error");
        assert_eq!(
            guard.attributes.get("error_code"),
            Some(&json!("STALE_CLAIM_REVISION"))
        );
        let summary = guard
            .attributes
            .get("error")
            .and_then(Value::as_str)
            .unwrap();
        assert!(summary.starts_with("line1 line2 "));
        assert!(!summary.contains('\n'));
        assert!(summary.len() <= MAX_SPAN_ERROR_BYTES);
        assert!(summary.ends_with("..."));

        let mut no_code = SpanGuard::from_worktree_context(Path::new("."), None, "op2", 1);
        no_code.set_error(None, "boom");
        assert_eq!(no_code.status, "error");
        assert!(!no_code.attributes.contains_key("error_code"));
        assert_eq!(no_code.attributes.get("error"), Some(&json!("boom")));
    }
}
