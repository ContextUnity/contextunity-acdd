//! Canonical Markdown prompt rendering for `ClaimResp` across CLI, MCP, and role runners.

mod contract;
mod lenses;

use self::contract::{render_contract_markdown, render_slice_markdown};
use self::lenses::render_context_lenses_markdown;
use super::types::ClaimResp;
use serde_json::Value;

/// Render `ClaimResp` into Markdown for `RoleDef.runner` `stdin` delivery using optional `prompt_template`.
pub fn render_claim_prompt_markdown(claim: &ClaimResp, template: Option<&str>) -> String {
    let default_md = render_default_markdown(claim);
    let Some(tpl) = template.map(str::trim).filter(|s| !s.is_empty()) else {
        return default_md;
    };

    let claim_json = serde_json::to_string_pretty(claim).unwrap_or_else(|_| "{}".to_owned());
    let contract_json =
        serde_json::to_string_pretty(&claim.contract).unwrap_or_else(|_| "{}".to_owned());
    let guidance_md = render_guidance_lines(&claim.guidance);
    let findings_json = claim
        .unresolved_findings
        .as_ref()
        .map(|v| serde_json::to_string_pretty(v).unwrap_or_default())
        .unwrap_or_default();
    let pre_task_json = claim
        .pre_task_slice
        .as_ref()
        .map(|v| serde_json::to_string_pretty(v).unwrap_or_default())
        .unwrap_or_default();
    let receipts_json = serde_json::to_string_pretty(&claim.dependency_receipts)
        .unwrap_or_else(|_| "[]".to_owned());
    let blackboard_json =
        serde_json::to_string_pretty(&claim.blackboard).unwrap_or_else(|_| "[]".to_owned());
    let lenses_json =
        serde_json::to_string_pretty(&claim.context_lenses).unwrap_or_else(|_| "{}".to_owned());

    let includes_authority = tpl.contains("{contract}") || tpl.contains("{claim_json}");
    let node_cursor = claim.node_cursor.to_string();
    let claim_rev = claim.claim_revision.to_string();
    let contract_rev = claim.contract_revision.to_string();
    let rendered = render_template_single_pass(tpl, |key| match key {
        "run_id" => Some(claim.run_id.as_str()),
        "node_cursor" => Some(&node_cursor),
        "claim_revision" => Some(&claim_rev),
        "contract_revision" => Some(&contract_rev),
        "worker_id" => Some(claim.worker_id.as_str()),
        "worktree" => Some(&claim.worktree),
        "candidate_tree" => Some(claim.candidate_tree.as_str()),
        "inspect_cmd" => Some(&claim.inspect_cmd),
        "contract" => Some(&contract_json),
        "guidance" => Some(&guidance_md),
        "unresolved_findings" => Some(&findings_json),
        "pre_task_slice" => Some(&pre_task_json),
        "dependency_receipts" => Some(&receipts_json),
        "blackboard" => Some(&blackboard_json),
        "context_lenses" => Some(&lenses_json),
        "claim_json" => Some(&claim_json),
        _ => None,
    });

    if includes_authority {
        rendered
    } else {
        format!("{rendered}\n\n{default_md}")
    }
}

/// Expand `{placeholder}` tokens in a single left-to-right pass so substituted values
/// are never re-scanned or recursively expanded.
fn render_template_single_pass<'a>(tpl: &str, lookup: impl Fn(&str) -> Option<&'a str>) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let key = &after_open[..close];
        if let Some(val) = lookup(key) {
            out.push_str(val);
            rest = &after_open[close + 1..];
        } else {
            out.push('{');
            rest = after_open;
        }
    }
    out.push_str(rest);
    out
}

fn render_guidance_lines(guidance: &[Value]) -> String {
    let mut top_bullets = Vec::new();
    let mut section_blocks = Vec::new();
    for item in guidance {
        let text = item
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| item.to_string());
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if matches!(
            acdd_core::markdown::parse_atx_heading(trimmed),
            Some((3, _))
        ) {
            section_blocks.push(trimmed.to_owned());
        } else {
            top_bullets.push(trimmed.to_owned());
        }
    }

    let mut out = String::new();
    if !top_bullets.is_empty() {
        for bullet in top_bullets {
            out.push_str("- ");
            out.push_str(&bullet);
            out.push('\n');
        }
        if !section_blocks.is_empty() {
            out.push('\n');
        }
    }
    for (idx, block) in section_blocks.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(block);
        out.push('\n');
    }
    out
}

fn format_cursor_value(val: &Value) -> String {
    if let Some(s) = val.as_str() {
        return s.to_owned();
    }
    if let Some(root) = val.get("Root").and_then(Value::as_array) {
        let joined: Vec<&str> = root.iter().filter_map(Value::as_str).collect();
        if !joined.is_empty() {
            return joined.join(".");
        }
    }
    if let Some(task_obj) = val.get("Task").and_then(Value::as_object) {
        if let Some(task) = task_obj.get("task").and_then(Value::as_str) {
            let gates: Vec<&str> = task_obj
                .get("gates")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            return if gates.is_empty() {
                task.to_owned()
            } else {
                format!("{task}.{}", gates.join("."))
            };
        }
    }
    val.to_string()
}

fn render_findings_markdown(out: &mut String, payload: &Value) {
    if let Some(findings) = payload.get("findings").filter(|v| !v.is_null()) {
        let kind = findings
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("defect");
        let summary = findings
            .get("summary")
            .and_then(Value::as_str)
            .unwrap_or_default();
        out.push_str(&format!("- **Kind**: `{kind}`\n"));
        if !summary.is_empty() {
            out.push_str(&format!("- **Summary**: {summary}\n"));
        }
        if let Some(bb_id) = findings
            .get("blackboard_message_id")
            .and_then(Value::as_i64)
        {
            out.push_str(&format!("- **Blackboard**: #{bb_id}\n"));
        }
        if let Some(items) = findings.get("items").and_then(Value::as_array) {
            for item in items {
                let sev = item
                    .get("severity")
                    .and_then(Value::as_str)
                    .unwrap_or("medium");
                let path = item.get("path").and_then(Value::as_str).unwrap_or("-");
                let msg = item
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let fix = item
                    .get("remediation")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                out.push_str(&format!("- [{sev}] `{path}`: {msg}"));
                if !fix.is_empty() {
                    out.push_str(&format!(" | Remediation: {fix}"));
                }
                out.push('\n');
            }
        }
    }
    if let Some(tail) = payload
        .get("failed_trace_log_tail")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        out.push_str("\n### Failed Trace Log Tail\n\n```text\n");
        out.push_str(tail);
        if !tail.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("```\n");
    }
}

fn render_default_markdown(claim: &ClaimResp) -> String {
    let mut out = format!(
        "# Gate Claim: `{}`\n\n\
         - Run: `{}`\n\
         - Claim Revision: `{}`\n\
         - Contract Revision: `{}`\n\
         - Worker: `{}`\n\
         - Worktree: `{}`\n\
         - Candidate Tree: `{}`\n\
         - Inspect: `{}`\n",
        claim.node_cursor,
        claim.run_id,
        claim.claim_revision,
        claim.contract_revision,
        claim.worker_id,
        claim.worktree,
        claim.candidate_tree,
        claim.inspect_cmd,
    );
    if let Some(ref path) = claim.full_claim_path {
        out.push_str(&format!("- Full Claim: `{path}`\n"));
    }
    if let Some(cycles) = claim.review_cycles {
        out.push_str(&format!(
            "- Review Cycles: `{}/{}` (cumulative rejections; reopen does not reset)\n",
            cycles.count, cycles.limit
        ));
    }
    if let Some(b) = claim.budget {
        let show = |v: Option<i64>| v.map_or_else(|| "-".to_owned(), |n| n.to_string());
        out.push_str(&format!(
            "- Budget: net_loc `{}` | max_net_loc `{}` | approved `{}` | remaining `{}`\n",
            b.net_loc,
            show(b.max_net_loc),
            show(b.approved),
            show(b.remaining)
        ));
    }
    if claim.context_reset_required {
        out.push_str(
            "\n> [!WARNING]\n\
             > **CONTEXT RESET REQUIRED**: A prior rejection triggered a `reset_context` route. \
             Discard cached worker assumptions, review unresolved findings and `acdd_blackboard` decisions, and implement cleanly from scratch.\n",
        );
    }
    out.push_str("\n## Contract\n\n");
    render_contract_markdown(&mut out, &claim.contract);
    if let Some(inputs) = claim.inputs.as_ref().filter(|v| !v.is_null()) {
        out.push_str("\n## Inputs\n\n```json\n");
        let serialized =
            serde_json::to_string_pretty(inputs).unwrap_or_else(|_| inputs.to_string());
        out.push_str(&serialized);
        out.push_str("\n```\n");
    }
    out.push_str("\n## Guidance\n\n");
    out.push_str(&render_guidance_lines(&claim.guidance));

    if let Some(findings) = &claim.unresolved_findings {
        out.push_str("\n## Unresolved Findings\n\n");
        render_findings_markdown(&mut out, findings);
    }
    if let Some(slice) = &claim.pre_task_slice {
        out.push_str("\n## Pre-Task Architectural Slice\n\n");
        render_slice_markdown(&mut out, slice);
    }
    render_dependency_receipts_markdown(&mut out, &claim.dependency_receipts);
    render_blackboard_markdown(&mut out, &claim.blackboard);
    if !claim.context_lenses.is_empty() {
        render_context_lenses_markdown(&mut out, &claim.context_lenses);
    }
    render_omitted_sections_markdown(&mut out, claim);
    out
}

fn render_dependency_receipts_markdown(out: &mut String, receipts: &[Value]) {
    if receipts.is_empty() {
        return;
    }
    out.push_str("\n## Dependency Receipts\n\n");
    for r in receipts {
        let cursor = r
            .get("node_cursor")
            .map(format_cursor_value)
            .unwrap_or_default();
        let tree = r
            .get("candidate_tree")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let oid = r
            .get("committed_oid")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && *s != "-");
        let ts = r
            .get("accepted_at")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match oid {
            Some(oid) => out.push_str(&format!("- `{cursor}` @ `{tree}` (commit `{oid}`, {ts})\n")),
            None => out.push_str(&format!("- `{cursor}` @ `{tree}` ({ts})\n")),
        }
    }
}

fn render_blackboard_markdown(out: &mut String, items: &[Value]) {
    if items.is_empty() {
        return;
    }
    out.push_str("\n## Blackboard\n\n");
    for item in items {
        let id = item
            .get("id")
            .and_then(Value::as_i64)
            .map(|v| format!("#{v}"))
            .unwrap_or_default();
        let topic = item.get("topic").and_then(Value::as_str).unwrap_or("notes");
        let author = item.get("author").and_then(Value::as_str).unwrap_or("-");
        let payload = item
            .get("payload")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if item.get("compact").and_then(Value::as_bool) == Some(true) {
            out.push_str(&format!("- {id} [{topic}] {payload}\n"));
        } else {
            out.push_str(&format!("- {id} [{topic} | {author}]: {payload}\n"));
        }
    }
}

fn render_omitted_sections_markdown(out: &mut String, claim: &ClaimResp) {
    let has_truncated_lens = claim
        .context_lenses
        .values()
        .any(|v| v.get("truncated").and_then(Value::as_bool) == Some(true));
    if claim.omitted_sections.is_empty() {
        if has_truncated_lens {
            out.push_str(&format!(
                "\n> [!NOTE]\n> {}\n",
                format_omitted_expand_hint(claim)
            ));
        }
        return;
    }
    out.push_str("\n## Omitted Sections\n\n");
    let mut needs_expand_hint = false;
    for section in &claim.omitted_sections {
        match section.as_str() {
            s if s == "blackboard" || s.starts_with("blackboard ") => out.push_str(&format!(
                "- {section} — inspect via `acdd blackboard --action read --limit 20 --run {}` / `acdd_blackboard`\n",
                claim.run_id
            )),
            "unresolved_findings" => out.push_str(&format!(
                "- {section} — inspect via `{}` / `acdd blackboard --action read --topic findings --run {}`\n",
                claim.inspect_cmd, claim.run_id
            )),
            "pre_task_slice" if !claim.omitted_proof_pointers.is_empty() => {
                let ptrs = claim
                    .omitted_proof_pointers
                    .iter()
                    .map(|p| format!("`{p}`"))
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!("- {section} — inspect proof via {ptrs}\n"));
            }
            other => {
                out.push_str(&format!("- {other}\n"));
                needs_expand_hint |= matches!(other, "pre_task_slice" | "dependency_receipts")
                    || other.starts_with("context:");
            }
        }
    }
    if needs_expand_hint || has_truncated_lens {
        out.push_str(&format!("- {}\n", format_omitted_expand_hint(claim)));
    }
}

fn format_omitted_expand_hint(claim: &ClaimResp) -> String {
    let saved_hint = claim
        .full_claim_path
        .as_deref()
        .map(|p| format!(" Read full saved claim: `{p}`."))
        .unwrap_or_default();
    if claim.full_detail {
        format!(
            "Already at `--detail full` budget; inspect remaining details via `acdd show --artifact proof --run {}`, `acdd blackboard --action read --run {}`, or targeted `code_map_*` / `get_doc` queries.{saved_hint}",
            claim.run_id, claim.run_id
        )
    } else {
        format!(
            "Expand omitted/truncated sections via `acdd claim {} --detail full --run {}` or `acdd context {} --run {} --detail full` (`acdd_state` / `acdd_claim` with `detail=\"full\"`).{saved_hint}",
            claim.node_cursor, claim.run_id, claim.node_cursor, claim.run_id
        )
    }
}
