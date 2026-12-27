//! Conventional commit message synthesis for `save: commit` and `save: handoff` submissions.

use crate::types::RunGraphSnapshot;
use crate::usecases::dto::SubmitReq;
use crate::usecases::lifecycle::read_confined_utf8;
use acdd_core::contracts::ids::NodeCursor;
use serde_json::Value;
use std::path::Path;

/// Inputs for synthesizing a single canonical gate commit message.
pub(super) struct CommitMessageCtx<'a> {
    pub(super) cursor: &'a NodeCursor,
    pub(super) snapshot: &'a RunGraphSnapshot,
    pub(super) req: &'a SubmitReq,
    pub(super) spec_title: Option<&'a str>,
    pub(super) task_target: Option<&'a str>,
}

fn is_ephemeral_goal_id(id: &str) -> bool {
    id.starts_with("GOAL-goal-")
}

fn clean_non_goal(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty() && !is_ephemeral_goal_id(s))
}

pub(super) fn clean_spec_title(raw: &str, run_name: &str) -> Option<String> {
    let candidate = raw.trim();
    let stripped = if !run_name.is_empty() {
        candidate
            .strip_prefix(run_name)
            .and_then(|rest| rest.strip_prefix(':'))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(candidate)
    } else {
        candidate
    };
    clean_non_goal(Some(stripped)).map(str::to_owned)
}

pub(super) fn extract_spec_title(raw: &str, run_name: &str) -> Option<String> {
    let candidate = raw.lines().find_map(|line| {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("title:") {
            let value = rest.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            return (!value.is_empty()).then_some(value);
        }
        trimmed
            .strip_prefix("# ")
            .map(str::trim)
            .filter(|v| !v.is_empty())
    })?;
    clean_spec_title(candidate, run_name)
}

pub(super) fn read_spec_title(
    primary: &Path,
    worktree: &Path,
    spec_path: Option<&str>,
    run_name: &str,
) -> Option<String> {
    let rel = spec_path?;
    let raw = read_confined_utf8(worktree, rel)
        .or_else(|_| read_confined_utf8(primary, rel))
        .ok()?;
    extract_spec_title(&raw, run_name)
}

fn wrap_commit_subject(raw: &str) -> (String, Option<String>) {
    const MAX_SUBJECT_CHARS: usize = 80;
    let trimmed = raw.trim();
    let mut lines = trimmed.lines();
    let first = lines.next().unwrap_or("").trim();
    let has_extra_lines = lines.any(|l| !l.trim().is_empty());
    if first.chars().count() <= MAX_SUBJECT_CHARS {
        return (
            first.to_owned(),
            has_extra_lines.then(|| trimmed.to_owned()),
        );
    }
    let byte_limit = first
        .char_indices()
        .nth(MAX_SUBJECT_CHARS)
        .map_or(first.len(), |(idx, _)| idx);
    let split = first[..byte_limit]
        .rfind(char::is_whitespace)
        .filter(|&idx| idx > 0)
        .unwrap_or(byte_limit);
    (
        first[..split].trim_end().to_owned(),
        Some(trimmed.to_owned()),
    )
}

fn default_commit_subject(ctx: &CommitMessageCtx<'_>, evidence_summary: Option<&str>) -> String {
    let run_name = ctx.snapshot.run.run_name.as_str();
    let spec_id = clean_non_goal(ctx.snapshot.run.spec_id.as_ref().map(|s| s.as_str()));
    let clean_title = clean_non_goal(ctx.spec_title);
    let clean_target = ctx.task_target.map(str::trim).filter(|s| !s.is_empty());
    let fallback_name =
        (!run_name.is_empty() && !run_name.starts_with("goal-")).then_some(run_name);
    match ctx.cursor {
        NodeCursor::Task { task, .. } => {
            let detail = clean_target
                .or(evidence_summary)
                .or(clean_title)
                .or(spec_id)
                .or(fallback_name)
                .unwrap_or("deliver task");
            format!("feat({task}): {detail}")
        }
        NodeCursor::Root(gates) => {
            let gate_id = gates.last().map_or("root", |g| g.as_str());
            if let Some(detail) = evidence_summary.or(clean_title) {
                format!("chore({gate_id}): {detail}")
            } else if let Some(id) = spec_id {
                format!("chore({gate_id}): {id} ({run_name})")
            } else {
                format!(
                    "chore({gate_id}): {}",
                    fallback_name.unwrap_or("complete gate")
                )
            }
        }
    }
}

pub(super) fn format_gate_commit_message(ctx: &CommitMessageCtx<'_>) -> String {
    let run_name = ctx.snapshot.run.run_name.as_str();
    let spec_line = ctx
        .snapshot
        .run
        .spec_id
        .as_ref()
        .map(|s| s.as_str().trim())
        .filter(|s| !s.is_empty());
    let explicit_summary = ctx
        .req
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let evidence_summary = ctx
        .req
        .custom_evidence
        .as_ref()
        .and_then(|v| v.get("summary"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_subject = explicit_summary
        .map(str::to_owned)
        .unwrap_or_else(|| default_commit_subject(ctx, evidence_summary));
    let (subject, body) = wrap_commit_subject(&raw_subject);
    let spec = spec_line.map_or_else(String::new, |id| format!("\nSpec: {id}"));
    if let Some(body) = body {
        format!(
            "{subject}\n\n{body}\n\nGate: {}\nRun: {run_name}{spec}",
            ctx.cursor
        )
    } else {
        format!("{subject}\n\nGate: {}\nRun: {run_name}{spec}", ctx.cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn gate_commit_message_prefers_summary_then_spec_title_over_goal_placeholders() {
        let mut snapshot = crate::harness::RunHarness::build_sample_graph(
            "goal-20261223174729-1",
            "goal-20261223174729-1",
            "/tmp",
            None,
            &["t1"],
        )
        .expect("sample graph");
        snapshot.run.spec_id = Some("GOAL-goal-20261223174729-1".parse().expect("spec id"));
        let cursor =
            NodeCursor::root(vec!["handoff".parse().expect("gate id")]).expect("root cursor");
        let mut req = SubmitReq {
            run: None,
            node: "handoff".to_owned(),
            action: crate::types::SubmitAction::Pass,
            worker_id: "w".parse().expect("worker"),
            claim_revision: None,
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        };

        let title = extract_spec_title(
            "title: \"goal-20261223174729-1: Release v0.9.4\"\n",
            snapshot.run.run_name.as_str(),
        );
        assert_eq!(title.as_deref(), Some("Release v0.9.4"));
        assert_eq!(
            clean_spec_title(
                "goal-20261223174729-1: Release v0.9.5",
                snapshot.run.run_name.as_str()
            )
            .as_deref(),
            Some("Release v0.9.5")
        );
        assert_eq!(
            clean_spec_title("GOAL-goal-20261223174729-1", snapshot.run.run_name.as_str()),
            None
        );
        let from_title = format_gate_commit_message(&CommitMessageCtx {
            cursor: &cursor,
            snapshot: &snapshot,
            req: &req,
            spec_title: title.as_deref(),
            task_target: None,
        });
        assert!(from_title.starts_with(
            "chore(handoff): Release v0.9.4\n\nGate: handoff\nRun: goal-20261223174729-1\nSpec: GOAL-goal-20261223174729-1"
        ));

        let fallback = format_gate_commit_message(&CommitMessageCtx {
            cursor: &cursor,
            snapshot: &snapshot,
            req: &req,
            spec_title: None,
            task_target: None,
        });
        assert_eq!(
            fallback,
            "chore(handoff): complete gate\n\nGate: handoff\nRun: goal-20261223174729-1\nSpec: GOAL-goal-20261223174729-1"
        );

        let task_cursor = NodeCursor::task(
            "t1".parse().expect("task ref"),
            vec!["deliver".parse().expect("gate id")],
        );
        let from_target = format_gate_commit_message(&CommitMessageCtx {
            cursor: &task_cursor,
            snapshot: &snapshot,
            req: &req,
            spec_title: title.as_deref(),
            task_target: Some("Add retry policy"),
        });
        assert!(from_target.starts_with("feat(t1): Add retry policy\n\nGate: t1.deliver"));

        req.custom_evidence = Some(json!({ "summary": "reconcile lint rules" }));
        let from_evidence = format_gate_commit_message(&CommitMessageCtx {
            cursor: &cursor,
            snapshot: &snapshot,
            req: &req,
            spec_title: title.as_deref(),
            task_target: None,
        });
        assert!(from_evidence.starts_with("chore(handoff): reconcile lint rules\n\nGate: handoff"));
        req.custom_evidence = None;

        let long_utf8 = format!(
            "feat(t1): {} — extra detail line\nsecond line preserved",
            "é".repeat(45)
        );
        req.summary = Some(long_utf8.clone());
        let wrapped = format_gate_commit_message(&CommitMessageCtx {
            cursor: &task_cursor,
            snapshot: &snapshot,
            req: &req,
            spec_title: title.as_deref(),
            task_target: None,
        });
        let first_line = wrapped.lines().next().expect("subject");
        assert!(first_line.chars().count() <= 80);
        assert!(wrapped.contains("second line preserved"));
        assert!(wrapped.contains(&long_utf8));

        req.summary = Some("chore(release): prepare v0.9.4".to_owned());
        let from_summary = format_gate_commit_message(&CommitMessageCtx {
            cursor: &cursor,
            snapshot: &snapshot,
            req: &req,
            spec_title: title.as_deref(),
            task_target: None,
        });
        assert!(from_summary.starts_with("chore(release): prepare v0.9.4\n\nGate: handoff"));
    }
}
