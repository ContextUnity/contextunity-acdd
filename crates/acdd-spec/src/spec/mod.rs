//! Markdown/YAML `SpecDocument` parser, ephemeral `--goal` materializer, and deterministic archive renderer.

mod parse;
mod render;
mod types;

pub use crate::deltas::is_safe_path_segment_id;
pub(crate) use parse::parse_spec_for_roadmap;
pub use parse::{
    extract_declared_citations, parse_spec, parse_spec_with_collections, parse_spec_with_schema,
    DeclaredCitation,
};
pub use render::{
    extract_spec_number, format_next_spec_id, materialize_ephemeral_goal_spec_with_options,
    render_archive_markdown_with_collections,
};
pub use types::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ExtendedScopeEntry, InvariantsState, SubtaskStatus};
    use acdd_core::contracts::ids::{
        CommitOid, GateId, NodeCursor, RunId, RunName, SubtaskRef, TaskRef, TreeOid, WorkerId,
    };
    use acdd_core::errors::ErrorCode;
    use std::collections::BTreeMap;

    fn oid_40(ch: char) -> String {
        std::iter::repeat_n(ch, 40).collect()
    }

    #[test]
    fn spec_parser_validation_matrix() {
        let valid_spec = r#"---
id: AC-008
title: "Unified engine"
doc_type: contract
workflow: code
status: active
owners: [crates/acdd-state/]
invariants: [INV-1]
acceptance_criteria: [AC-1]
repositories:
  - name: main
    path: .
---

# Unified engine

## Tasks

### task: core-types

```yaml
target: "Define core types"
scope:
  - crates/acdd-state/src/types.rs
depends_on: []
invariants: [INV-1]
subtasks:
  - subtask_ref: s1
    title: "Add enums"
    status: completed
    evidence: "cargo test -p acdd-state passed"
```

### task: profile-parser

```yaml
task_ref: profile-parser
target: "Parse profiles"
depends_on: [core-types]
tags: [code]
contract_revision: 2
status: planned
```
"#;

        let doc = parse_spec(valid_spec).unwrap();
        assert_eq!(doc.id, "AC-008");
        assert_eq!(doc.status, SpecStatus::Active);
        assert_eq!(doc.tasks.len(), 2);
        assert_eq!(doc.tasks[0].tags, vec!["default"]);
        assert_eq!(doc.tasks[0].contract_revision, 1);
        assert_eq!(doc.tasks[1].tags, vec!["code"]);
        assert_eq!(doc.tasks[1].contract_revision, 2);
        assert_eq!(
            doc.digest,
            acdd_core::format::hash::sha256_hex(valid_spec.as_bytes())
        );

        let bad_cases: &[(&str, &str)] = &[
            ("missing_frontmatter", "# No frontmatter\n"),
            (
                "spec_id_parent_traversal",
                "---\nid: \"../escape\"\ntitle: t\n---\n",
            ),
            (
                "spec_id_multi_segment",
                "---\nid: \"sub/AC-1\"\ntitle: t\n---\n",
            ),
            (
                "spec_id_backslash",
                "---\nid: \"sub\\\\AC-1\"\ntitle: t\n---\n",
            ),
            (
                "cancelled_without_reason",
                "---\nid: AC-1\ntitle: t\nstatus: cancelled\n---\n",
            ),
            (
                "repo_empty_path",
                "---\nid: AC-1\ntitle: t\nrepositories:\n  - name: r\n    path: \"  \"\n---\n",
            ),
            (
                "per_task_acdd_profile_rejected",
                "---\nid: AC-1\ntitle: t\n---\n\n### task: t1\n\n```yaml\nacdd_profile: custom\n```\n",
            ),
            (
                "legacy_task_proof_policy_rejected",
                "---\nid: AC-1\ntitle: t\n---\n\n### task: t1\n\n```yaml\nproof_policy: seam-test-first\n```\n",
            ),
            (
                "mismatched_task_ref",
                "---\nid: AC-1\ntitle: t\n---\n\n### task: t1\n\n```yaml\ntask_ref: t2\n```\n",
            ),
            (
                "duplicate_task_ref",
                "---\nid: AC-1\ntitle: t\n---\n\n### task: t1\n\n```yaml\ntarget: a\n```\n\n### task: t1\n\n```yaml\ntarget: b\n```\n",
            ),
            (
                "subtask_completed_without_evidence",
                "---\nid: AC-1\ntitle: t\n---\n\n### task: t1\n\n```yaml\nsubtasks:\n  - subtask_ref: s1\n    title: do\n    status: completed\n```\n",
            ),
            (
                "subtask_cancelled_blank_evidence",
                "---\nid: AC-1\ntitle: t\n---\n\n### task: t1\n\n```yaml\nsubtasks:\n  - subtask_ref: s1\n    title: do\n    status: cancelled\n    evidence: \"   \"\n```\n",
            ),
            (
                "zero_contract_revision",
                "---\nid: AC-1\ntitle: t\n---\n\n### task: t1\n\n```yaml\ncontract_revision: 0\n```\n",
            ),
            (
                "missing_yaml_fence",
                "---\nid: AC-1\ntitle: t\n---\n\n### task: t1\n\nJust prose.\n",
            ),
        ];

        for &(label, raw) in bad_cases {
            let err = parse_spec(raw).expect_err("expected parse failure");
            assert_eq!(err.code, ErrorCode::SpecSchemaInvalid, "{label}: {err}");
        }
    }

    #[test]
    fn ephemeral_goal_and_archive_renderer_roundtrip() {
        let run_id = RunId::new("run-001").unwrap();
        let run_name = RunName::new("fix-auth").unwrap();
        let ephemeral = materialize_ephemeral_goal_spec_with_options(
            &run_id,
            &run_name,
            "Fix token expiry bug",
            "code",
            &["src/auth.rs".to_owned()],
            &[],
            true,
        )
        .unwrap();

        let parsed = parse_spec(&ephemeral).unwrap();
        assert_eq!(parsed.id, "GOAL-run-001");
        assert_eq!(parsed.spec.as_deref(), Some("contract"));
        assert_eq!(parsed.goal.as_deref(), Some("Fix token expiry bug"));
        assert_eq!(parsed.workflow.as_deref(), Some("code"));
        assert_eq!(parsed.status, SpecStatus::Active);
        assert_eq!(parsed.tasks.len(), 1);
        assert_eq!(parsed.tasks[0].task_ref.as_str(), "goal");
        assert_eq!(parsed.tasks[0].scope, vec!["src/auth.rs"]);

        let task_ref = TaskRef::new("goal").unwrap();
        let receipt = Receipt {
            run_id: run_id.clone(),
            node_cursor: NodeCursor::task(task_ref.clone(), vec![GateId::new("deliver").unwrap()]),
            gate_id: GateId::new("deliver").unwrap(),
            worker_id: WorkerId::new("reviewer-1").unwrap(),
            claim_revision: 1,
            contract_revision: 2,
            candidate_tree: TreeOid::new(oid_40('a')).unwrap(),
            committed_oid: Some(CommitOid::new(oid_40('b')).unwrap()),
            accepted_at: "2026-11-17T10:00:00.000Z".to_owned(),
            need_proofs: BTreeMap::from([(
                "review".to_owned(),
                serde_json::json!({"decision": "pass"}),
            )]),
            rollup: Some(ReceiptRollup {
                verified_invariants: InvariantsState {
                    applicable: vec!["INV-1".to_owned()],
                    verified: vec!["INV-1".to_owned()],
                },
                decisions: vec!["Use constant-time compare".to_owned()],
                deferred_findings: vec![],
                review_summary: Some("All contours verified".to_owned()),
            }),
        };

        let mut task_receipts = BTreeMap::new();
        task_receipts.insert(task_ref.clone(), receipt.clone());

        let archive_input = ArchiveRenderInput {
            closure: ClosureSummary {
                status: SpecStatus::Completed,
                closed_at: "2026-11-17T10:30:00.000Z".to_owned(),
                target_base: Some("main".to_owned()),
                target_base_commit: Some(CommitOid::new(oid_40('c')).unwrap()),
                closed_commit: Some(CommitOid::new(oid_40('d')).unwrap()),
                task_receipts,
                rollup: ReceiptRollup {
                    verified_invariants: InvariantsState {
                        applicable: vec!["INV-1".to_owned()],
                        verified: vec!["INV-1".to_owned()],
                    },
                    decisions: vec!["Use constant-time compare".to_owned()],
                    deferred_findings: vec!["Follow-up docs nit".to_owned()],
                    review_summary: Some("Integration verified".to_owned()),
                },
                metrics_summary: BTreeMap::from([(
                    "tasks_completed".to_owned(),
                    serde_json::json!(1),
                )]),
            },
            tasks: BTreeMap::from([(
                task_ref.clone(),
                ArchiveTaskUpdate {
                    status: SpecStatus::Completed,
                    extended_scope: vec![ExtendedScopeEntry {
                        path: "tests/auth.rs".to_owned(),
                        reason: "Add regression test".to_owned(),
                    }],
                    subtasks: vec![Subtask {
                        subtask_ref: SubtaskRef::new("fix").unwrap(),
                        title: "Patch expiry check".to_owned(),
                        status: SubtaskStatus::Completed,
                        evidence: Some("cargo test auth passed".to_owned()),
                    }],
                    receipt: Some(receipt),
                },
            )]),
        };

        let (rendered_1, digest_1) = render_archive_markdown_with_collections(
            &ephemeral,
            &archive_input,
            None,
            &BTreeMap::new(),
        )
        .unwrap();
        let (rendered_2, digest_2) = render_archive_markdown_with_collections(
            &ephemeral,
            &archive_input,
            None,
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(rendered_1, rendered_2);
        assert_eq!(digest_1, digest_2);
        assert_eq!(
            digest_1,
            acdd_core::format::hash::sha256_hex(rendered_1.as_bytes())
        );

        let archived = parse_spec(&rendered_1).unwrap();
        assert_eq!(archived.status, SpecStatus::Completed);
        assert_eq!(
            archived.closure.as_ref().unwrap().target_base.as_deref(),
            Some("main")
        );
        assert_eq!(archived.tasks[0].status, SpecStatus::Completed);
        assert_eq!(archived.tasks[0].extended_scope.len(), 1);
        assert_eq!(archived.tasks[0].subtasks.len(), 1);
        assert!(archived.tasks[0].receipt.is_some());

        let id_cases: &[(&str, &str, Option<u32>)] = &[
            ("AC-007-foo", "AC", Some(7)),
            ("PLAN-012-bar", "PLAN", Some(12)),
            ("AC-bad", "AC", None),
        ];
        for &(raw_id, prefix, expected) in id_cases {
            assert_eq!(extract_spec_number(raw_id, prefix), expected);
        }
        assert_eq!(format_next_spec_id("AC", 3, Some(7)), "AC-008");
        assert_eq!(format_next_spec_id("PLAN", 3, None), "PLAN-001");
    }
}
