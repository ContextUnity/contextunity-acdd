//! Claim context assembly (`ClaimResp`) enforcing 6-tier budget reservation and prompt rendering.

mod blackboard;
pub mod budget;
mod diagnostics;
pub mod markdown;
pub mod pack;
pub(crate) mod slices;
pub mod tiers;
pub mod types;

#[cfg(test)]
pub(crate) use budget::CLAIM_DEFAULT_MAX_BYTES;
pub(crate) use budget::CLAIM_FULL_MAX_BYTES;
pub(crate) use diagnostics::is_context_reset_required;
pub use markdown::render_claim_prompt_markdown;
#[cfg(test)]
mod tests;
pub(crate) use types::{baseline_ref_for_node, ClaimEnvelopeBudget};
pub use types::{BudgetStatus, ClaimContextRequest, ClaimResp, REFERENCE_PATTERNS_PARAM};

/// Parameters for [`GateContextAssembler::build_request_from_snapshot`].
pub(crate) struct SnapshotContextInput<'a> {
    pub config: &'a dyn types::ContextRuntimeConfig,
    pub reader: &'a dyn crate::store::traits::StateReader,
    pub snapshot: &'a crate::types::RunGraphSnapshot,
    pub node: &'a crate::types::GateNodeRecord,
    pub gate: &'a crate::workflow::GateDef,
    pub profile: &'a crate::workflow::ResolvedWorkflow,
    pub claim_revision: u32,
    pub worker_id: acdd_core::contracts::ids::WorkerId,
    pub worktree: std::path::PathBuf,
    pub candidate_tree: acdd_core::contracts::ids::TreeOid,
    pub path_policy: acdd_core::path_policy::WorkspacePathPolicy,
    pub primary: &'a std::path::Path,
    pub detail: acdd_core::response::Detail,
}

use self::slices::{
    collect_dependency_receipts, extract_slice_and_proof_pointers, read_spec_readonly,
};
use crate::machine::gate::lens::Lens;
use crate::machine::gate::membrane::{contended_task_nodes, ScopeContention::Reserved};
use crate::machine::{container_scope, graph::find_shard_root};
use crate::types::{BlackboardListReq, BlackboardRecord, BlackboardStatus, ClaimOutcome, NodeKind};
use crate::workflow::{ProofDef, ProofKind};
use acdd_core::contracts::ids::{RunId, TreeOid};
use acdd_core::errors::AcddError;
use acdd_core::format::json::estimate_json_bytes;
use acdd_core::fs::path_identity::canonicalize_macos_var;
use acdd_core::ports::{CompositeDomainProvider, DomainTaskScope};
use acdd_core::response::{Detail, MAX_PAGE_SIZE};
use acdd_core::spec::{Subtask, SubtaskStatus};

fn paginate_open_blackboard(
    mut fetch_page: impl FnMut(usize, Option<u64>) -> Result<crate::types::BlackboardPage, AcddError>,
) -> Result<Vec<BlackboardRecord>, AcddError> {
    let mut items = Vec::new();
    let mut offset = 0usize;
    let mut generation = None;
    loop {
        let page = fetch_page(offset, generation)?;
        generation = Some(page.generation);
        let fetched = page.items.len();
        items.extend(page.items);
        offset = offset.saturating_add(fetched);
        if fetched == 0 || offset >= page.total {
            break;
        }
    }
    Ok(items)
}

/// Load all open blackboard entries for `run_id` using generation-pinned pagination.
fn load_all_open_blackboard(
    reader: &dyn crate::store::traits::StateReader,
    run_id: &RunId,
) -> Result<Vec<BlackboardRecord>, AcddError> {
    paginate_open_blackboard(|offset, generation| {
        reader.list_blackboard(
            run_id,
            &BlackboardListReq {
                status: Some(BlackboardStatus::Open),
                limit: MAX_PAGE_SIZE,
                offset,
                generation,
                ..BlackboardListReq::default()
            },
        )
    })
}

/// Single authoritative context builder shared by `claim`, `show`, and `run`.
pub struct GateContextAssembler;

impl GateContextAssembler {
    /// Build a [`ClaimContextRequest`] from a [`RunGraphSnapshot`] with container rework diagnostics and filtered blackboard state.
    pub(crate) fn build_request_from_snapshot(
        input: SnapshotContextInput<'_>,
    ) -> Result<ClaimContextRequest, AcddError> {
        let SnapshotContextInput {
            config,
            reader,
            snapshot,
            node,
            gate,
            profile,
            claim_revision,
            worker_id,
            worktree,
            candidate_tree,
            path_policy,
            primary,
            detail,
        } = input;
        let spec = read_spec_readonly(config, &snapshot.run);
        let skip_enrichment = matches!(gate.proof, ProofDef::Kind(ProofKind::None))
            && gate.pass.is_none()
            && gate.save.produces_receipt();
        let (unresolved_findings, failed_trace_log_tail) = diagnostics::resolve_rework_diagnostics(
            snapshot,
            node,
            primary,
            profile.limits.diagnostic_inline_bytes,
        );
        let context_reset_required = is_context_reset_required(snapshot, node, gate);
        let (pre_task_slice, dependency_receipts, blackboard_items, proof_pointers) =
            if skip_enrichment {
                (None, Vec::new(), Vec::new(), Vec::new())
            } else {
                let (slice, pointers) = extract_slice_and_proof_pointers(snapshot, node);
                let receipts = collect_dependency_receipts(snapshot, node);
                let bb = if config.blackboard_enabled() {
                    load_all_open_blackboard(reader, &snapshot.run.run_id)?
                } else {
                    Vec::new()
                };
                (slice, receipts, bb, pointers)
            };
        let shard_root = find_shard_root(snapshot, node);
        let shard_baseline_ref = shard_root
            .and_then(|sr| baseline_ref_for_node(snapshot, sr))
            .or_else(|| baseline_ref_for_node(snapshot, node));
        let is_zero_tree = |t: &TreeOid| t.as_str().bytes().all(|b| b == b'0');
        let worktree =
            if node.worktree.is_none() && node.kind == NodeKind::Gate && node.task_ref.is_some() {
                shard_root
                    .and_then(|sr| sr.worktree.as_deref())
                    .map(|wt| canonicalize_macos_var(std::path::Path::new(wt)))
                    .unwrap_or(worktree)
            } else {
                worktree
            };
        let mut rejected_claims: Vec<_> = snapshot
            .claims
            .iter()
            .filter(|c| {
                c.node_id == node.node_id
                    && c.outcome == ClaimOutcome::Rejected
                    && !is_zero_tree(&c.claim_tree)
            })
            .collect();
        rejected_claims.sort_by_key(|c| (&c.claimed_at, c.claim_revision));
        let rejected_claim_trees = rejected_claims
            .into_iter()
            .map(|c| c.claim_tree.clone())
            .collect();
        let reserved_task_scopes = if let Some(root) = shard_root {
            contended_task_nodes(snapshot, None, root.node_id.as_str(), None, Reserved)?
                .into_iter()
                .filter_map(|other| {
                    Some(DomainTaskScope {
                        task_ref: other.task_ref.clone()?,
                        scope: container_scope(snapshot, other),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut live_subtasks: Vec<_> = snapshot
            .subtasks
            .iter()
            .filter(|subtask| {
                node.task_ref.is_some()
                    && (subtask.node_id == node.node_id
                        || node.parent_id.as_ref().map(|p| p.as_str())
                            == Some(subtask.node_id.as_str()))
            })
            .map(|subtask| Subtask {
                subtask_ref: subtask.subtask_ref.clone(),
                title: subtask.title.clone(),
                status: subtask.status,
                evidence: subtask.evidence.clone(),
            })
            .collect();
        live_subtasks.sort_by_key(|subtask| subtask.status != SubtaskStatus::InProgress);
        Ok(ClaimContextRequest {
            run: snapshot.run.clone(),
            node: node.clone(),
            gate: gate.clone(),
            profile: profile.clone(),
            spec,
            live_subtasks,
            claim_revision,
            worker_id,
            worktree,
            candidate_tree,
            candidate_object_dir: None,
            path_policy,
            unresolved_findings,
            failed_trace_log_tail,
            pre_task_slice,
            dependency_receipts,
            blackboard_items,
            context_reset_required,
            review_cycles: crate::machine::task_review_cycles(
                snapshot,
                node,
                profile.limits.max_review_cycles,
            ),
            shard_baseline_ref,
            rejected_claim_trees,
            reserved_task_scopes,
            response_max_bytes: Lens::response_max_bytes(
                config.max_output_bytes(),
                matches!(detail, Detail::Full),
            ),
            hard_max_bytes: Some(Lens::hard_max_bytes(
                config.max_output_bytes(),
                matches!(detail, Detail::Full),
            )),
            full_detail: matches!(detail, Detail::Full),
            proof_pointers,
            budget: None,
            full_claim_path: None,
        })
    }

    /// Assemble `ClaimResp` under the strict 6-tier budget reservation order (`GuidanceBudgetExceeded` on Tier 1 or response hard-cap overflow).
    pub fn assemble(
        req: &ClaimContextRequest,
        provider: &CompositeDomainProvider,
        inputs: Option<&serde_json::Value>,
    ) -> Result<ClaimResp, AcddError> {
        Self::assemble_with_envelope_budget(req, provider, inputs, None)
    }

    /// Assemble `ClaimResp` while also enforcing an optional serialized caller envelope budget.
    pub fn assemble_with_envelope_budget(
        req: &ClaimContextRequest,
        provider: &CompositeDomainProvider,
        inputs: Option<&serde_json::Value>,
        envelope_budget: Option<&ClaimEnvelopeBudget>,
    ) -> Result<ClaimResp, AcddError> {
        Self::assemble_inner(req, provider, inputs, envelope_budget)
    }

    fn assemble_inner(
        req: &ClaimContextRequest,
        provider: &CompositeDomainProvider,
        inputs: Option<&serde_json::Value>,
        envelope_budget: Option<&ClaimEnvelopeBudget>,
    ) -> Result<ClaimResp, AcddError> {
        let (mut resp, node_cursor, mut running_bytes) = budget::preflight_mandatory(req)?;
        let response_hard_cap = req.effective_hard_max_bytes();
        let optional_target_cap = req.optional_target_cap();
        let target_cap = req.omitted_budget_cap(running_bytes);

        resp.add_attached_specs_evidence(
            &req.run.attached_specs,
            optional_target_cap.saturating_sub(running_bytes),
            req.full_detail,
            &mut running_bytes,
        );
        resp.add_swarm_inputs_evidence(
            inputs,
            optional_target_cap.saturating_sub(running_bytes),
            &mut running_bytes,
        );

        // Tier 2: Unresolved findings + tail of failed trace log.
        diagnostics::apply_tier2_findings(
            &mut resp,
            &mut running_bytes,
            req,
            target_cap,
            response_hard_cap,
        )?;

        // Tier 3: Pre-task architectural slice.
        tiers::apply_tier3_pre_task_slice(
            &mut resp,
            &mut running_bytes,
            req,
            target_cap,
            response_hard_cap,
        )?;

        // Tier 4: Completed dependency receipts.
        tiers::apply_tier4_receipts(
            &mut resp,
            &mut running_bytes,
            req,
            target_cap,
            response_hard_cap,
        )?;

        // Tier 5: Blackboard items (up to 8 x 1200 chars).
        let bb_relevant_total = blackboard::apply_tier5_blackboard(
            &mut resp,
            &mut running_bytes,
            req,
            target_cap,
            response_hard_cap,
        )?;

        // Tier 6: Dynamic DomainProvider context lenses in YAML declaration order.
        tiers::apply_tier6_context_lenses(
            &mut resp,
            &mut running_bytes,
            req,
            provider,
            &node_cursor,
            target_cap,
            bb_relevant_total,
        )?;
        running_bytes += budget::add_live_subtask_evidence(
            &mut resp.contract,
            &req.live_subtasks,
            optional_target_cap.saturating_sub(running_bytes),
        );

        debug_assert_eq!(running_bytes, estimate_json_bytes(&resp));

        // Exact serialized total_bytes fixpoint, unconditionally enforcing `response_hard_cap` and `envelope_budget`.
        let pointers_populated_in_tier3 = !resp.omitted_proof_pointers.is_empty();
        let (mut settled, _) = budget::enforce_hard_cap_with_reclaim(
            &mut resp,
            response_hard_cap,
            bb_relevant_total,
            envelope_budget,
        )?;
        if !pointers_populated_in_tier3
            && resp.pre_task_slice.is_none()
            && resp.omitted_sections.iter().any(|s| s == "pre_task_slice")
            && resp.omitted_proof_pointers.is_empty()
            && !req.proof_pointers.is_empty()
        {
            resp.omitted_proof_pointers = req.proof_pointers.clone();
            let (after_ptrs, _) = budget::enforce_hard_cap_with_reclaim(
                &mut resp,
                response_hard_cap,
                bb_relevant_total,
                envelope_budget,
            )?;
            settled = after_ptrs;
        }
        debug_assert!(settled <= response_hard_cap);

        Ok(resp)
    }
}

/// Assemble `ClaimResp` under the strict 6-tier budget reservation order (`GuidanceBudgetExceeded` on Tier 1 overflow).
#[cfg(test)]
pub(crate) fn build_claim_context(
    req: &ClaimContextRequest,
    provider: &CompositeDomainProvider,
) -> Result<ClaimResp, AcddError> {
    GateContextAssembler::assemble(req, provider, None)
}
