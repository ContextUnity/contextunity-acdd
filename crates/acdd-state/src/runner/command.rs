//! Bounded gate command execution, process-group isolation, and env sanitization.

use super::process::{
    open_unique_run_log_file, run_isolated_process, shell_command, utf8_tail, BoundedLogWriter,
    StreamKind,
};
use crate::workflow::schema::TestFilterConfig;
use crate::workflow::{
    render_command_with_scope_target, render_command_with_test_filter, resolve_command_for_scope,
    CommandDef, ResolvedCommandInvocation, ResourceLimits,
};
use acdd_core::contracts::ids::{NodeCursor, RunId};
use acdd_core::errors::{AcddError, ErrorCode};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

/// Parameters for executing a resolved gate command slot.
#[derive(Debug, Clone)]
pub struct CommandExecReq {
    /// Owning run identifier.
    pub run_id: RunId,
    /// Target node cursor.
    pub node_cursor: NodeCursor,
    /// Active claim revision.
    pub claim_revision: u32,
    /// Working directory where the command executes.
    pub worktree: PathBuf,
    /// Primary workspace root holding `.acdd/run/<run_id>/logs/`.
    pub primary_worktree: PathBuf,
    /// Configured command slot name.
    pub command_id: acdd_core::contracts::ids::CommandId,
    /// Resolved command definition (`Script`, `Detailed`, or `Pattern`).
    pub command: CommandDef,
    /// Admitted scope globs/paths used for pattern matching and `{scope_target}`.
    pub scope: Vec<String>,
    /// Profile-level path-pattern `{scope_target}` argument fallbacks.
    pub profile_scope_args: BTreeMap<String, String>,
    /// Optional `--test` target supplied by caller.
    pub test_target: Option<String>,
    /// Resource and timeout limits from `profile.limits`.
    pub limits: ResourceLimits,
}

/// Captured execution outcome and bounded stderr diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandExecOutcome {
    /// Exact shell command line executed.
    pub command_line: String,
    /// Process exit code (`None` on signal/timeout).
    pub exit_code: Option<i32>,
    /// Whether execution exceeded timeout and was killed via `kill(-pgid, SIGKILL)`.
    pub timed_out: bool,
    /// Whether execution was aborted externally.
    pub aborted: bool,
    /// Bounded tail of stderr for diagnostics.
    pub stderr_tail: String,
    /// Log path relative to `.acdd/run/<run_id>/`.
    pub log_relpath: String,
}

/// Scrub ambient orchestrator and Git variables from project verification child processes.
pub(crate) fn sanitize_command_process(cmd: &mut Command) {
    for key in [
        "TRACEPARENT",
        "ACDD_CONFIG",
        "ACDD_DB",
        "ACDD_EXTRACTION_CACHE_DIR",
        "ACDD_WORKFLOW",
        "ACDD_STATE_DB",
        "ACDD_CODE_DB",
        "ACDD_WORKSPACE_ROOT",
        "ACDD_AGENT_SESSION_ID",
        "ACDD_AGENT_MODE",
        "ACDD_AGENT_MODELS",
        "ACDD_MODEL",
        "ACDD_REASONING",
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
    ] {
        cmd.env_remove(key);
    }

    let git_env_keys: Vec<OsString> = std::env::vars_os()
        .filter_map(|(k, _)| k.to_string_lossy().starts_with("GIT_").then_some(k))
        .collect();
    for key in git_env_keys {
        cmd.env_remove(key);
    }

    let cmd_git_keys: Vec<OsString> = cmd
        .get_envs()
        .filter(|(k, _)| k.to_string_lossy().starts_with("GIT_"))
        .map(|(k, _)| k.to_os_string())
        .collect();
    for key in cmd_git_keys {
        cmd.env_remove(key);
    }
}

fn invocation_match_paths<'a>(
    inv: &'a ResolvedCommandInvocation,
    admitted_scope: &'a [String],
) -> &'a [String] {
    if inv.matched_paths.is_empty() {
        admitted_scope
    } else {
        &inv.matched_paths
    }
}

/// Render one resolved command invocation into one or more independent shell commands by
/// expanding `{scope_target}` per unique matched target before `{test_filter}`.
fn render_invocation_command(
    inv: &ResolvedCommandInvocation,
    admitted_scope: &[String],
    profile_scope_args: &BTreeMap<String, String>,
    test_target: Option<&str>,
) -> Result<Vec<String>, AcddError> {
    if inv.post_always {
        return Ok(vec![inv.command.clone()]);
    }
    let match_paths = invocation_match_paths(inv, admitted_scope);
    let effective_scope_args: Cow<'_, BTreeMap<String, String>> = if profile_scope_args.is_empty() {
        Cow::Borrowed(&inv.scope_args_by_pattern)
    } else if inv.scope_args_by_pattern.is_empty() {
        Cow::Borrowed(profile_scope_args)
    } else {
        let mut merged = profile_scope_args.clone();
        for (k, v) in &inv.scope_args_by_pattern {
            merged.insert(k.clone(), v.clone());
        }
        Cow::Owned(merged)
    };
    let cmds_with_scope =
        render_command_with_scope_target(&inv.command, &effective_scope_args, match_paths)?;
    cmds_with_scope
        .into_iter()
        .map(|cmd| render_command_with_test_filter(&cmd, inv.test_filter.as_ref(), test_target))
        .collect()
}

/// Reject file-path-like `--test` filters (`.rs::` or `tests/` prefix) with a module-path hint.
pub(crate) fn validate_test_target_filter(test_target: Option<&str>) -> Result<(), AcddError> {
    let Some(raw) = test_target else {
        return Ok(());
    };
    let trimmed = raw.trim();
    if trimmed.contains(".rs::")
        || trimmed.starts_with("tests/")
        || trimmed.starts_with("./tests/")
        || trimmed.starts_with("tests\\")
        || trimmed.starts_with(".\\tests\\")
    {
        return Err(AcddError::new(
            ErrorCode::CommandTestFilterUnsupported,
            format!(
                "invalid --test filter '{trimmed}': looks like a file path, not a test/module filter"
            ),
        )
        .with_hint(
            "pass a Rust module/test filter (e.g. 'module_path::test_fn'), not a file path like 'tests/foo.rs::bar'",
        ));
    }
    Ok(())
}

/// Parses executed test count (`passed + failed`, excluding `ignored`) from Cargo/libtest
/// `test result:` summary lines. Does not count `running N tests`, which includes `#[ignore]`.
fn parse_tests_executed_from_line(line: &str) -> Option<usize> {
    let rest = line.trim().strip_prefix("test result:")?;
    let mut total = 0usize;
    let mut saw_field = false;
    for part in rest.split(';') {
        let words: Vec<&str> = part.split_whitespace().collect();
        if words.len() >= 2 {
            let label = words[words.len() - 1];
            if matches!(label, "passed" | "failed") {
                if let Ok(n) = words[words.len() - 2].parse::<usize>() {
                    total = total.saturating_add(n);
                    saw_field = true;
                }
            }
        }
    }
    saw_field.then_some(total)
}

struct PrimaryTestFilterTracker<'a> {
    target: Option<&'a str>,
    saw_primary_test_cmd: bool,
    checked_before_post_always: bool,
    /// Total executed tests observed across summary lines (`None` if no summary line seen yet).
    observed_tests: Option<usize>,
}

impl<'a> PrimaryTestFilterTracker<'a> {
    fn new(target: Option<&'a str>) -> Self {
        Self {
            target,
            saw_primary_test_cmd: false,
            checked_before_post_always: false,
            observed_tests: None,
        }
    }

    fn is_primary_test_invocation(inv: &ResolvedCommandInvocation) -> bool {
        !inv.post_always
            && inv.test_filter.is_some()
            && !matches!(inv.test_filter, Some(TestFilterConfig::Enabled(false)))
    }

    fn begin_invocation(&mut self, inv: &ResolvedCommandInvocation) -> bool {
        let track = self.target.is_some() && Self::is_primary_test_invocation(inv);
        self.saw_primary_test_cmd |= track;
        track
    }

    fn observe_line(&mut self, line: &str) {
        if let Some(count) = parse_tests_executed_from_line(line) {
            self.observed_tests = Some(self.observed_tests.unwrap_or(0).saturating_add(count));
        }
    }

    fn zero_test_error(&self) -> Option<String> {
        let target = self.target?;
        (self.saw_primary_test_cmd && self.observed_tests == Some(0)).then(|| {
            format!(
                "error: explicit --test filter '{target}' matched 0 tests across primary test invocations"
            )
        })
    }

    fn fail_if_zero_before_post_always(
        &mut self,
        is_post_always: bool,
        log_writer: &mut BoundedLogWriter,
        stderr_retained: &mut String,
    ) -> Result<bool, AcddError> {
        if !is_post_always || self.checked_before_post_always {
            return Ok(false);
        }
        self.checked_before_post_always = true;
        if let Some(msg) = self.zero_test_error() {
            record_zero_test_failure(log_writer, stderr_retained, &msg)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn finalize_if_zero(
        &self,
        timed_out: bool,
        last_exit_code: &mut Option<i32>,
        log_writer: &mut BoundedLogWriter,
        stderr_retained: &mut String,
    ) -> Result<(), AcddError> {
        if !self.checked_before_post_always && !timed_out && *last_exit_code == Some(0) {
            if let Some(msg) = self.zero_test_error() {
                record_zero_test_failure(log_writer, stderr_retained, &msg)?;
                *last_exit_code = Some(1);
            }
        }
        Ok(())
    }
}

/// Render every invocation and deduplicate identical full command strings across invocations
/// (first occurrence wins) without splitting `&&` chains, preserving working-directory state and
/// per-command timeout budgets. Returns `(invocation_index, command)` pairs in execution order.
pub(crate) fn render_deduped_segments(
    invocations: &[ResolvedCommandInvocation],
    admitted_scope: &[String],
    profile_scope_args: &BTreeMap<String, String>,
    test_target: Option<&str>,
) -> Result<Vec<(usize, String)>, AcddError> {
    validate_test_target_filter(test_target)?;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for (idx, inv) in invocations.iter().enumerate() {
        for cmd in render_invocation_command(inv, admitted_scope, profile_scope_args, test_target)?
        {
            if seen.insert(cmd.clone()) {
                out.push((idx, cmd));
            }
        }
    }
    Ok(out)
}

/// Execute gate command(s) in an isolated process group with bounded line/log capture.
pub fn execute_gate_commands(req: &CommandExecReq) -> Result<CommandExecOutcome, AcddError> {
    if !req.worktree.is_dir() {
        return Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!(
                "command worktree '{}' does not exist",
                req.worktree.display()
            ),
        ));
    }

    let invocations = resolve_command_for_scope(&req.command, &req.scope)?;
    if invocations.is_empty() {
        return Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!(
                "command slot '{}' matched no paths in admitted scope",
                req.command_id
            ),
        ));
    }

    let segments = render_deduped_segments(
        &invocations,
        &req.scope,
        &req.profile_scope_args,
        req.test_target.as_deref(),
    )?;
    let (_log_path, log_relpath, file) = open_unique_run_log_file(
        &req.primary_worktree,
        &req.run_id,
        &req.node_cursor,
        req.claim_revision,
    )?;
    let mut log_writer = BoundedLogWriter::new(file, req.limits.max_log_bytes);
    let mut rendered_commands = Vec::with_capacity(segments.len());
    let mut last_exit_code = None;
    let mut timed_out = false;
    let max_capture_bytes = req.limits.max_capture_bytes;
    let mut captured_bytes = 0usize;
    let mut stderr_retained = String::new();
    let mut filter_tracker = PrimaryTestFilterTracker::new(req.test_target.as_deref());

    for (idx, rendered_cmd) in segments {
        let inv = &invocations[idx];
        if filter_tracker.fail_if_zero_before_post_always(
            inv.post_always,
            &mut log_writer,
            &mut stderr_retained,
        )? {
            last_exit_code = Some(1);
            break;
        }
        let track_primary = filter_tracker.begin_invocation(inv);
        let timeout = Duration::from_secs(
            inv.timeout_seconds
                .unwrap_or(req.limits.max_command_timeout_seconds)
                .min(req.limits.max_command_timeout_seconds)
                .max(1),
        );
        rendered_commands.push(rendered_cmd.clone());

        let mut cmd = shell_command(&rendered_cmd);
        cmd.current_dir(&req.worktree);
        sanitize_command_process(&mut cmd);

        let outcome = run_isolated_process(
            &mut cmd,
            None,
            timeout,
            req.limits.max_line_bytes,
            &mut |stream, line| {
                if track_primary {
                    filter_tracker.observe_line(line);
                }
                log_writer.write_line(line).map_err(|err| {
                    AcddError::new(
                        ErrorCode::GateVerificationFailed,
                        format!("failed writing command log: {err}"),
                    )
                })?;
                observe_bounded_output(
                    stream,
                    line,
                    max_capture_bytes,
                    &mut captured_bytes,
                    &mut stderr_retained,
                );
                Ok(())
            },
        )?;

        last_exit_code = outcome.exit_code;
        timed_out = outcome.timed_out;
        if timed_out || last_exit_code != Some(0) {
            break;
        }
    }

    filter_tracker.finalize_if_zero(
        timed_out,
        &mut last_exit_code,
        &mut log_writer,
        &mut stderr_retained,
    )?;

    let stderr_tail = utf8_tail(&stderr_retained, req.limits.diagnostic_inline_bytes).to_owned();

    Ok(CommandExecOutcome {
        command_line: rendered_commands.join(" && "),
        exit_code: last_exit_code,
        timed_out,
        aborted: false,
        stderr_tail,
        log_relpath,
    })
}

fn record_zero_test_failure(
    log_writer: &mut BoundedLogWriter,
    stderr_retained: &mut String,
    msg: &str,
) -> Result<(), AcddError> {
    log_writer.write_line(msg).map_err(|err| {
        AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("failed writing command log: {err}"),
        )
    })?;
    if !stderr_retained.is_empty() {
        stderr_retained.push('\n');
    }
    stderr_retained.push_str(msg);
    Ok(())
}

fn observe_bounded_output(
    stream: StreamKind,
    line: &str,
    max_capture_bytes: usize,
    captured_bytes: &mut usize,
    stderr_retained: &mut String,
) {
    if *captured_bytes < max_capture_bytes {
        let avail = max_capture_bytes - *captured_bytes;
        let take = line.len().min(avail);
        let cut = acdd_core::format::json::utf8_floor_boundary(line, take);
        *captured_bytes = captured_bytes.saturating_add(cut + 1);
        if stream == StreamKind::Stderr {
            if !stderr_retained.is_empty() {
                stderr_retained.push('\n');
            }
            stderr_retained.push_str(&line[..cut]);
        }
    } else if stream == StreamKind::Stderr {
        // Even if capture limit is reached, preserve bounded stderr tail for diagnostics.
        if !stderr_retained.is_empty() {
            stderr_retained.push('\n');
        }
        stderr_retained.push_str(line);
        if stderr_retained.len() > max_capture_bytes {
            *stderr_retained = utf8_tail(stderr_retained, max_capture_bytes).to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{render_deduped_segments, sanitize_command_process};
    use crate::workflow::ResolvedCommandInvocation;
    use std::collections::BTreeMap;
    use std::process::Command;

    fn inv(command: &str) -> ResolvedCommandInvocation {
        ResolvedCommandInvocation {
            command: command.to_owned(),
            test_filter: None,
            timeout_seconds: None,
            scope_args_by_pattern: BTreeMap::new(),
            matched_paths: Vec::new(),
            post_always: false,
        }
    }

    #[test]
    fn deduped_segments_run_shared_chain_steps_once_and_keep_quoted_chains_whole() {
        let mut first = inv("cargo clippy --test a && cargo test --test a {test_filter}");
        first.test_filter = Some(crate::workflow::schema::TestFilterConfig::Template(
            "{test}".to_owned(),
        ));
        let dup = first.clone();
        let mut post = inv("cargo test --test commitment_integrity");
        post.post_always = true;
        let invs = [first, dup, inv("sh -c 'x && y'"), post];
        let scope = vec!["crates/acdd-state/src/lib.rs".to_owned()];
        let scope_args = BTreeMap::from([(
            "crates/acdd-state/**".to_owned(),
            "--package acdd-state --lib".to_owned(),
        )]);
        let segs = render_deduped_segments(&invs, &scope, &scope_args, Some("my_test")).unwrap();
        let cmds: Vec<&str> = segs.iter().map(|(_, c)| c.as_str()).collect();
        assert_eq!(
            cmds,
            [
                "cargo clippy --test a && cargo test --test a 'my_test'",
                "sh -c 'x && y' --package acdd-state --lib 'my_test'",
                "cargo test --test commitment_integrity",
            ]
        );
        assert_eq!(segs[2].0, 3);
    }

    #[test]
    fn sanitize_command_process_scrubs_orchestrator_and_all_git_vars() {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(
            "for k in TRACEPARENT ACDD_CONFIG ACDD_DB ACDD_EXTRACTION_CACHE_DIR ACDD_WORKFLOW ACDD_STATE_DB ACDD_CODE_DB ACDD_WORKSPACE_ROOT ACDD_AGENT_SESSION_ID ACDD_AGENT_MODE ACDD_AGENT_MODELS ACDD_MODEL ACDD_REASONING GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR GIT_AUTHOR_NAME; do eval v=\\$$k; if [ -n \"$v\" ]; then echo \"LEAK:$k=$v\"; fi; done; echo \"KEEP:$ACDD_KEEP_OK\""
        );
        cmd.env("TRACEPARENT", "00-1111-2222-01")
            .env("ACDD_CONFIG", "/x/acdd.yaml")
            .env("ACDD_DB", "/x/code.sqlite")
            .env("ACDD_EXTRACTION_CACHE_DIR", "/x/cache")
            .env("ACDD_WORKFLOW", "code")
            .env("ACDD_STATE_DB", "/x/state.sqlite")
            .env("ACDD_CODE_DB", "/x/code-map.sqlite")
            .env("ACDD_WORKSPACE_ROOT", "/x")
            .env("ACDD_AGENT_SESSION_ID", "sess-1")
            .env("ACDD_AGENT_MODE", "subagent")
            .env("ACDD_AGENT_MODELS", "m1:high,m2")
            .env("ACDD_MODEL", "m1")
            .env("ACDD_REASONING", "high")
            .env("GIT_DIR", "/x/.git")
            .env("GIT_WORK_TREE", "/x")
            .env("GIT_INDEX_FILE", "/x/.git/index")
            .env("GIT_OBJECT_DIRECTORY", "/x/.git/objects")
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", "/y/.git/objects")
            .env("GIT_COMMON_DIR", "/x/.git")
            .env("GIT_AUTHOR_NAME", "Tester")
            .env("ACDD_KEEP_OK", "yes");

        sanitize_command_process(&mut cmd);
        let output = cmd.output().unwrap();
        assert!(output.status.success());
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(!stdout.contains("LEAK:"), "unexpected env leak: {stdout}");
        assert!(stdout.contains("KEEP:yes"));
    }

    #[test]
    fn validate_test_target_filter_matrix() {
        use super::validate_test_target_filter;
        use acdd_core::errors::ErrorCode;

        let cases = [
            (None, true),
            (Some("module_path::test_fn"), true),
            (Some("core_test"), true),
            (Some("tests/core.rs::test_fn"), false),
            (Some("./tests/core.rs::test_fn"), false),
            (Some("tests/core"), false),
            (Some("src/foo.rs::bar"), false),
        ];
        for (target, ok) in cases {
            let res = validate_test_target_filter(target);
            assert_eq!(res.is_ok(), ok, "target={target:?}");
            if !ok {
                let err = res.unwrap_err();
                assert_eq!(err.code, ErrorCode::CommandTestFilterUnsupported);
                assert!(err.hint.is_some());
            }
        }
    }

    #[test]
    fn parse_tests_executed_from_line_matrix() {
        use super::parse_tests_executed_from_line;

        let cases = [
            ("running 0 tests", None),
            ("running 3 tests", None),
            (
                "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out",
                Some(0),
            ),
            (
                "test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out",
                Some(0),
            ),
            (
                "test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out",
                Some(2),
            ),
            (
                "test result: FAILED. 1 passed; 1 failed; 2 ignored; 0 measured; 0 filtered out",
                Some(2),
            ),
            ("Compiling acdd v0.1.0", None),
        ];
        for (line, expected) in cases {
            assert_eq!(parse_tests_executed_from_line(line), expected, "{line}");
        }
    }
}
