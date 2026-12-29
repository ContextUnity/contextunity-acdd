//! `acdd-gw guard diff` subcommand rendering typed host `TreeOid` and guard diff findings.

use crate::exec::tree_snapshot::capture_working_tree_and_diff;
use acdd_core::contracts::guard::{
    GuardDiffFinding, GuardDiffFindingKind, GuardDiffReport, GuardVerdict, TaintClass,
};
use acdd_core::errors::{AcddError, ErrorCode};
use clap::{Args, Subcommand};
use serde::Serialize;
use std::path::PathBuf;
use std::str::FromStr;

const GUARD_DIFF_CLI_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Args)]
pub(super) struct GuardArgs {
    #[command(subcommand)]
    command: GuardCommand,
}

#[derive(Debug, Subcommand)]
enum GuardCommand {
    /// Capture host TreeOid and scan candidate + control-plane diffs for guard hazards.
    Diff {
        /// Target Git worktree root.
        #[arg(long, default_value = ".")]
        worktree: PathBuf,
        /// Taint classification applied to scanned inputs.
        #[arg(long, default_value = "untrusted_workspace")]
        taint: String,
        /// Emit structured JSON output.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Clone, Serialize)]
struct GuardDiffCliReport {
    schema_version: u32,
    tree_oid: String,
    report: GuardDiffReport,
}

fn finding_label(kind: GuardDiffFindingKind) -> &'static str {
    match kind {
        GuardDiffFindingKind::HiddenUnicode => "hidden_unicode",
        GuardDiffFindingKind::ProtectedControlPlaneEdit => "protected_control_plane_edit",
        GuardDiffFindingKind::HiddenHtmlComment => "hidden_html_comment",
        GuardDiffFindingKind::ObfuscatedBlob => "obfuscated_blob",
        GuardDiffFindingKind::HookBypassDirective => "hook_bypass_directive",
        GuardDiffFindingKind::InputBudgetExceeded => "input_budget_exceeded",
    }
}

fn format_finding(f: &GuardDiffFinding) -> String {
    format!(
        "  [{}] {} {}:{} (+{}) effect={} {}",
        f.verdict,
        finding_label(f.kind),
        f.path,
        f.line,
        f.byte_offset,
        f.effect,
        f.message
    )
}

fn report_verdict_result(report: &GuardDiffReport, tree_oid: &str) -> Result<(), AcddError> {
    match report.verdict {
        GuardVerdict::Allow => Ok(()),
        GuardVerdict::Ask | GuardVerdict::Deny => Err(AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!(
                "guard diff verdict {} ({} findings) at tree {tree_oid}",
                report.verdict,
                report.findings.len()
            ),
        )),
    }
}

pub(super) fn run_guard(args: GuardArgs) -> Result<(), AcddError> {
    match args.command {
        GuardCommand::Diff {
            worktree,
            taint,
            json,
        } => {
            let taint = TaintClass::from_str(&taint)?;
            let snapshot = capture_working_tree_and_diff(&worktree, taint)?;
            let tree_oid = snapshot.tree_oid.as_str().to_owned();
            if json {
                let payload = GuardDiffCliReport {
                    schema_version: GUARD_DIFF_CLI_SCHEMA_VERSION,
                    tree_oid: tree_oid.clone(),
                    report: snapshot.report.clone(),
                };
                let text = serde_json::to_string_pretty(&payload).map_err(|e| {
                    AcddError::new(
                        ErrorCode::GuardIsolationUnavailable,
                        format!("failed to serialize guard diff report: {e}"),
                    )
                })?;
                println!("{text}");
            } else {
                println!(
                    "tree_oid={} verdict={} scanned={} findings={}",
                    tree_oid,
                    snapshot.report.verdict,
                    snapshot.report.scanned_files,
                    snapshot.report.findings.len()
                );
                for f in &snapshot.report.findings {
                    println!("{}", format_finding(f));
                }
            }
            report_verdict_result(&snapshot.report, &tree_oid)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acdd_core::contracts::guard::GuardEffect;

    #[test]
    fn verdict_and_finding_mapping_matrix() {
        let kinds = [
            (GuardDiffFindingKind::HiddenUnicode, "hidden_unicode"),
            (
                GuardDiffFindingKind::ProtectedControlPlaneEdit,
                "protected_control_plane_edit",
            ),
            (
                GuardDiffFindingKind::HiddenHtmlComment,
                "hidden_html_comment",
            ),
            (GuardDiffFindingKind::ObfuscatedBlob, "obfuscated_blob"),
            (
                GuardDiffFindingKind::HookBypassDirective,
                "hook_bypass_directive",
            ),
            (
                GuardDiffFindingKind::InputBudgetExceeded,
                "input_budget_exceeded",
            ),
        ];
        for (kind, label) in kinds {
            let f = GuardDiffFinding {
                path: "skills/demo/SKILL.md".to_owned(),
                line: 2,
                byte_offset: 5,
                kind,
                verdict: GuardVerdict::Deny,
                effect: GuardEffect::ControlPlaneMutation,
                message: "hazard".to_owned(),
            };
            assert_eq!(finding_label(kind), label);
            assert!(format_finding(&f).contains(label));
        }

        let allow = GuardDiffReport {
            schema_version: 1,
            verdict: GuardVerdict::Allow,
            findings: Vec::new(),
            scanned_files: 0,
        };
        assert!(report_verdict_result(&allow, "abc").is_ok());

        for verdict in [GuardVerdict::Ask, GuardVerdict::Deny] {
            let report = GuardDiffReport {
                schema_version: 1,
                verdict,
                findings: Vec::new(),
                scanned_files: 1,
            };
            assert!(report_verdict_result(&report, "abc").is_err(), "{verdict}");
        }
    }
}
