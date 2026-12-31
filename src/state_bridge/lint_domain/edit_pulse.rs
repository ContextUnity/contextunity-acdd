//! `lint.edit_pulse` context lens: ranked live-edit findings for the changed or admitted paths.

use super::super::diff_paths::{collect_active_diff_paths, effective_baseline_ref};
use super::super::spec_collection::collect_memory_owner_overlaps;
use super::super::worktree_db::{
    open_strict_readonly_code_snapshot, resolve_worktree_config, WorktreeConfig,
};
use super::super::worktree_scope::collect_scoped_worktree_files;
use super::common::LintDomainProvider;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::DomainContextReq;
use acdd_state::context::budget::pack_json_lens;
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

impl LintDomainProvider {
    pub(super) fn provide_edit_pulse(&self, req: &DomainContextReq) -> Result<Value> {
        let diff_paths = collect_active_diff_paths(&req.worktree, req.baseline_ref.as_deref());
        let mut target_paths: Vec<String> = diff_paths.into_iter().collect();
        if target_paths.is_empty() && !req.admitted_scope.is_empty() {
            target_paths =
                collect_scoped_worktree_files(&req.worktree, &req.admitted_scope, &req.path_policy);
        }
        if target_paths.is_empty() {
            return Ok(pack_json_lens(
                [("kind", json!("edit_pulse"))],
                Vec::new().into_iter(),
                req.max_bytes,
            )
            .0);
        }

        let WorktreeConfig {
            adapter: worktree_adapter,
            lint,
        } = resolve_worktree_config(&self.root, &req.worktree, &self.config, &self.lint)?;
        let snapshot =
            open_strict_readonly_code_snapshot(&self.root, &req.worktree, self.code_db.as_deref());
        let report = acdd_code::reader::codemap::evaluate_edit_pulse(
            snapshot.as_ref().map(|s| s.reader()),
            &live_edit_request(
                (&req.worktree, &req.path_policy, req.baseline_ref.as_deref()),
                &target_paths,
                &lint,
                &worktree_adapter,
            ),
        )?;
        let memory_overlaps = collect_memory_owner_overlaps(
            &req.workspace_root,
            &req.worktree,
            &worktree_adapter,
            &target_paths,
            &BTreeSet::new(),
        );

        let mut items: Vec<(u64, Value)> = Vec::new();
        for finding in report.findings {
            let score = (1_u64 << 32).saturating_sub(u64::from(finding.priority));
            let mut entry = json!({
                "kind": finding.kind,
                "priority": finding.priority,
                "path": finding.path,
                "line": finding.line,
                "message": finding.message,
            });
            if !finding.external_callers.is_empty() {
                entry["external_callers"] = json!(finding.external_callers);
            }
            if !finding.covering_tests.is_empty() {
                entry["covering_tests"] = json!(finding.covering_tests);
            }
            items.push((score, entry));
        }
        for overlap in memory_overlaps {
            items.push((
                1_u64 << 24,
                json!({
                    "kind": "memory_overlap",
                    "spec_id": overlap.spec_id,
                    "ref": overlap.item_ref,
                    "summary": overlap.summary,
                    "path": overlap.path,
                }),
            ));
        }
        items.sort_by_key(|a| std::cmp::Reverse(a.0));
        Ok(pack_json_lens(
            [("kind", json!("edit_pulse"))],
            items.into_iter(),
            req.max_bytes,
        )
        .0)
    }
}

/// The live-edit pulse request over `paths` of a gate worktree against its effective baseline.
pub(super) fn live_edit_request<'a>(
    (worktree, policy, baseline_ref): (&'a Path, &'a WorkspacePathPolicy, Option<&'a str>),
    paths: &'a [String],
    lint: &'a acdd_code::lint_contract::ArchitectureConfig,
    adapter: &'a acdd_core::config::Adapter,
) -> acdd_code::spectrum::lint::EditPulseRequest<'a> {
    acdd_code::spectrum::lint::EditPulseRequest {
        workspace_root: worktree,
        paths,
        architecture: Some(lint),
        policy,
        git_baseline: Some(effective_baseline_ref(baseline_ref)),
        adapter: Some(adapter),
        link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
    }
}
