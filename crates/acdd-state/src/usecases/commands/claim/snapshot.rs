//! Claim context response assembly and full-detail claim snapshot persistence.

use crate::context::{GateContextAssembler, SnapshotContextInput};
use crate::store::traits::StateBackend;
use crate::types::NodeStatus;
use crate::usecases::config::StateEngineConfig;
use acdd_core::contracts::ids::{RunId, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::CompositeDomainProvider;
use std::path::{Path, PathBuf};

pub(super) struct PreparedClaim {
    resp: crate::context::ClaimResp,
    base_rel: PathBuf,
    md_rel: PathBuf,
    snapshot_md: Option<String>,
    snapshot_error: Option<AcddError>,
}

fn encode_claim_node_id(node_id: &str) -> String {
    const MAX_SLUG_BYTES: usize = 48;
    let mut slug = String::with_capacity(node_id.len().min(MAX_SLUG_BYTES));
    let mut prev_dash = true;
    for b in node_id.bytes() {
        if b.is_ascii_alphanumeric() || b == b'.' {
            slug.push(b.to_ascii_lowercase() as char);
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() == MAX_SLUG_BYTES {
            break;
        }
    }
    let slug = slug.trim_matches(['-', '.']);
    let digest = acdd_core::format::hash::sha256_hex(node_id.as_bytes());
    let hash12 = &digest[..12];
    if slug.is_empty() {
        hash12.to_owned()
    } else {
        format!("{slug}-{hash12}")
    }
}

fn claim_snapshot_paths(
    run_id: &RunId,
    node_id: &str,
    claim_revision: u32,
) -> (PathBuf, PathBuf, String) {
    use acdd_core::config::ACDD_DIR;

    let encoded = encode_claim_node_id(node_id);
    let base_rel = Path::new(ACDD_DIR).join("run").join(run_id.as_str());
    let md_rel = base_rel.join(format!("claim-{encoded}-r{claim_revision}.md"));
    let md_rel_str = md_rel.to_string_lossy().replace('\\', "/");
    (base_rel, md_rel, md_rel_str)
}

pub(super) fn publish_prepared_claim_snapshot(
    primary: &Path,
    backend: &dyn StateBackend,
    run_id: &RunId,
    node_id: &str,
    claim_revision: u32,
    worker_id: &WorkerId,
    mut prepared: PreparedClaim,
) -> Result<crate::context::ClaimResp, AcddError> {
    if let Some(err) = prepared.snapshot_error {
        return Err(err);
    }
    let Some(md) = prepared.snapshot_md else {
        prepared.resp.clear_full_claim_path();
        return Ok(prepared.resp);
    };
    let abs_dir =
        acdd_core::fs::confined_dirs::ensure_confined_dir_all(primary, &prepared.base_rel)
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "failed to create claim snapshot directory '{}': {err}",
                        prepared.base_rel.display()
                    ),
                )
            })?;
    let Some(file_name) = prepared.md_rel.file_name() else {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "invalid claim snapshot path '{}': missing filename",
                prepared.md_rel.display()
            ),
        ));
    };
    let target = abs_dir.join(file_name);
    let published = acdd_core::fs::atomic::atomic_write_if(&target, md.as_bytes(), false, &|| {
        let latest = backend
            .load_run_graph(run_id)
            .map_err(std::io::Error::other)?;
        Ok(latest.is_some_and(|snap| {
            snap.nodes.iter().any(|n| {
                n.node_id.as_str() == node_id
                    && n.claim_revision == claim_revision
                    && n.worker_id.as_ref() == Some(worker_id)
                    && n.status == NodeStatus::InProgress
            })
        }))
    })
    .map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "failed to persist claim snapshot '{}': {err}",
                prepared.md_rel.display()
            ),
        )
    })?;
    if !published {
        prepared.resp.clear_full_claim_path();
    }
    Ok(prepared.resp)
}

pub(super) fn assemble_claim_response(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    machine_profile: &crate::machine::MachineProfileInput,
    input: SnapshotContextInput<'_>,
) -> Result<PreparedClaim, AcddError> {
    let run_id = input.snapshot.run.run_id.clone();
    let node_id = input.node.node_id.clone();
    let (base_rel, md_rel, md_rel_str) =
        claim_snapshot_paths(&run_id, node_id.as_str(), input.claim_revision);
    let budget = crate::usecases::submit::live_budget_status(
        (config, backend),
        provider,
        machine_profile,
        &crate::usecases::submit::BudgetTarget {
            snapshot: input.snapshot,
            node: input.node,
            worktree: &input.worktree,
            tree: &input.candidate_tree,
            policy: &input.path_policy,
        },
    );
    let mut ctx_req = GateContextAssembler::build_request_from_snapshot(input)?;
    ctx_req.budget = budget;
    ctx_req.full_claim_path = Some(md_rel_str.clone());
    let swarm_state = backend.load_swarm_runtime_state(&run_id)?;
    let inputs = swarm_state
        .node_inputs
        .get(node_id.as_str())
        .or(swarm_state.run_inputs.as_ref());
    let resp = GateContextAssembler::assemble_with_envelope_budget(
        &ctx_req,
        provider,
        inputs,
        config.claim_envelope_budget.as_ref(),
    )?;
    let (snapshot_md, snapshot_error) = {
        let mut full_req = ctx_req;
        full_req.full_detail = true;
        full_req.response_max_bytes = crate::context::CLAIM_FULL_MAX_BYTES;
        full_req.hard_max_bytes = None;
        full_req.full_claim_path = Some(md_rel_str);
        match GateContextAssembler::assemble(&full_req, provider, inputs) {
            Ok(full_resp) => (
                Some(crate::context::render_claim_prompt_markdown(
                    &full_resp, None,
                )),
                None,
            ),
            Err(err) => (None, Some(err)),
        }
    };
    Ok(PreparedClaim {
        resp,
        base_rel,
        md_rel,
        snapshot_md,
        snapshot_error,
    })
}

#[cfg(test)]
mod tests {
    use super::claim_snapshot_paths;
    use acdd_core::contracts::ids::RunId;

    #[test]
    fn claim_snapshot_paths_separate_root_task_and_revisions() {
        let run_id = RunId::new("run-snap").unwrap();
        let (_, _, root_r1) = claim_snapshot_paths(&run_id, "root:phase.build", 1);
        let (_, _, task_r1) = claim_snapshot_paths(&run_id, "task:phase:build", 1);
        let (_, _, task_r2) = claim_snapshot_paths(&run_id, "task:phase:build", 2);
        let (_, _, underscore_r1) = claim_snapshot_paths(&run_id, "root:a_b", 1);
        let (_, _, hex_literal_r1) = claim_snapshot_paths(&run_id, "root:a_5fb", 1);
        let (_, _, upper_r1) = claim_snapshot_paths(&run_id, "task:Foo:build", 1);
        let (_, _, lower_r1) = claim_snapshot_paths(&run_id, "task:foo:build", 1);
        let long_id = format!("task:{}:build", "A".repeat(290));
        let (_, long_rel, _) = claim_snapshot_paths(&run_id, &long_id, 1);
        let long_name = long_rel.file_name().unwrap().to_string_lossy();

        assert_ne!(root_r1, task_r1, "root: and task: must not collide");
        assert_ne!(task_r1, task_r2, "revisions must not share a snapshot path");
        assert_ne!(
            underscore_r1, hex_literal_r1,
            "encoding must remain injective for underscores"
        );
        assert_ne!(
            upper_r1, lower_r1,
            "case-only node IDs must not collide on case-insensitive filesystems"
        );
        assert_eq!(
            upper_r1,
            upper_r1.to_ascii_lowercase(),
            "snapshot path must be lowercase"
        );
        assert!(
            long_name.len() <= 255,
            "snapshot filename must stay <= 255 bytes, got {}: {long_name}",
            long_name.len()
        );
        assert!(root_r1.ends_with("-r1.md"));
        assert!(task_r2.ends_with("-r2.md"));
        assert!(long_name.ends_with("-r1.md"));
    }
}
