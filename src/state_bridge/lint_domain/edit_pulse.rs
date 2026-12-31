//! `lint.edit_pulse` context lens delegating live-edit evaluation to `acdd-code`.

use super::super::common::{code_provider_for, resolve_worktree_adapter};
use super::super::diff_paths::{collect_active_diff_paths, effective_baseline_ref};
use super::super::spec_collection::collect_memory_owner_overlaps;
use super::super::worktree_scope::collect_scoped_worktree_files;
use super::common::LintDomainProvider;
use acdd_core::ports::code_client::{
    CodeProviderClient, CodeRequest, CodeResponse, EffectiveAdapterWire,
};
use acdd_core::ports::DomainContextReq;
use acdd_state::context::budget::pack_json_lens;
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::BTreeSet;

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
        let worktree_adapter = resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?;
        let client = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        let resp = client.call(&CodeRequest::EditPulse {
            paths: target_paths.clone(),
            git_baseline: Some(effective_baseline_ref(req.baseline_ref.as_deref()).to_owned()),
            adapter: Some(EffectiveAdapterWire::from_adapter(&worktree_adapter)),
        })?;
        let findings = match resp {
            CodeResponse::EditPulse { findings, .. } => findings,
            other => anyhow::bail!("unexpected edit_pulse response: {other:?}"),
        };
        let memory_overlaps = collect_memory_owner_overlaps(
            &req.workspace_root,
            &req.worktree,
            &worktree_adapter,
            &target_paths,
            &BTreeSet::new(),
        );
        let mut items: Vec<(u64, Value)> = Vec::new();
        for finding in findings {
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
