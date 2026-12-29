//! Tier 2 rework diagnostics: unresolved findings, context-reset evaluation, and bounded tail reads.

use super::budget::record_omitted_section;
use super::types::{ClaimContextRequest, ClaimResp};
use crate::machine::gate::lens::Lens;
use crate::types::{
    ArtifactKind, ClaimOutcome, GateArtifactRecord, GateNodeRecord, NodeKind, NodeStatus,
    RejectionFindings, RunGraphSnapshot, TraceStatus,
};
use crate::workflow::GateDef;
use acdd_core::config::ACDD_DIR;
use acdd_core::errors::AcddError;
use acdd_core::format::json::utf8_tail;
use acdd_core::fs::confined_io::open_confined;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

fn latest_container_findings<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &GateNodeRecord,
) -> (BTreeSet<&'a str>, Option<&'a GateArtifactRecord>) {
    let container_node_ids: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            (n.parent_id == node.parent_id
                && matches!(n.kind, NodeKind::Gate | NodeKind::Container))
                || (node.parent_id.as_ref().map(|p| p.as_str()) == Some(n.node_id.as_str())
                    && n.kind == NodeKind::Container)
        })
        .map(|n| n.node_id.as_str())
        .collect();
    let latest_findings = snapshot
        .artifacts
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.kind == ArtifactKind::Findings && container_node_ids.contains(a.node_id.as_str())
        })
        .max_by(|(idx_a, a), (idx_b, b)| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.claim_revision.cmp(&b.claim_revision))
                .then_with(|| idx_a.cmp(idx_b))
        })
        .map(|(_, a)| a);
    (container_node_ids, latest_findings)
}

/// Return whether a prior rejection route with `reset_context: true` requires discarding cached worker context.
pub(crate) fn is_context_reset_required(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    _gate: &GateDef,
) -> bool {
    let (_, latest_findings) = latest_container_findings(snapshot, node);
    let last_passed_at = snapshot
        .claims
        .iter()
        .filter(|c| c.node_id == node.node_id && c.outcome == ClaimOutcome::Passed)
        .filter_map(|c| c.ended_at.as_deref())
        .max();
    let Some(art) = latest_findings else {
        return false;
    };
    if let Some(passed_ts) = last_passed_at {
        if art.created_at.as_str() < passed_ts {
            return false;
        }
        if art.created_at.as_str() == passed_ts
            && node.status == NodeStatus::Completed
            && node.accepted_tree.is_some()
        {
            return false;
        }
    }
    let Some(stored) = crate::machine::submit::parse_findings_artifact(&art.payload_json) else {
        return false;
    };
    if !stored.reset_worker_context {
        return false;
    }
    stored
        .reset_gate_id
        .as_ref()
        .is_some_and(|target_gate_id| target_gate_id == &node.gate_id)
}

/// Read at most the trailing `max_bytes` UTF-8 bytes from `reader` (total length `len`) via `SeekFrom::End`.
pub(super) fn read_tail_utf8<R: Read + Seek>(
    reader: &mut R,
    len: u64,
    max_bytes: usize,
) -> Option<String> {
    if max_bytes == 0 {
        return Some(String::new());
    }
    let take = len.min(max_bytes as u64);
    let read_len = len.min(take.saturating_add(3));
    let offset = i64::try_from(read_len).ok()?.checked_neg()?;
    reader.seek(SeekFrom::End(offset)).ok()?;
    let mut buf = Vec::with_capacity(usize::try_from(read_len).ok()?);
    reader.take(read_len).read_to_end(&mut buf).ok()?;
    let start_idx = if read_len < len {
        buf.iter()
            .position(|&b| (b & 0b1100_0000) != 0b1000_0000)
            .unwrap_or(buf.len())
    } else {
        0
    };
    let text = String::from_utf8_lossy(&buf[start_idx..]);
    Some(utf8_tail(&text, max_bytes).to_owned())
}

pub(super) fn resolve_rework_diagnostics(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    primary: &Path,
    max_bytes: usize,
) -> (Option<RejectionFindings>, Option<String>) {
    let (container_node_ids, latest_findings) = latest_container_findings(snapshot, node);

    let unresolved_findings = latest_findings.and_then(|art| {
        let art_node_resolved = snapshot.claims.iter().any(|c| {
            c.node_id == art.node_id
                && c.outcome == ClaimOutcome::Passed
                && c.claim_revision >= art.claim_revision
        });
        let container_completed = snapshot.nodes.iter().any(|n| {
            n.node_id == art.node_id
                && n.kind == NodeKind::Container
                && n.status == NodeStatus::Completed
        });
        if art_node_resolved || container_completed {
            return None;
        }
        let show_findings = if art.node_id == node.node_id {
            node.status == NodeStatus::Escalated
        } else {
            node.status != NodeStatus::Completed
        };
        if !show_findings {
            return None;
        }
        crate::machine::submit::parse_findings_artifact(&art.payload_json)
            .map(|stored| stored.findings)
    });

    let failed_trace_log_tail = snapshot
        .traces
        .iter()
        .filter(|t| container_node_ids.contains(t.node_id.as_str()))
        .max_by(|a, b| {
            a.trace_row_id
                .unwrap_or(0)
                .cmp(&b.trace_row_id.unwrap_or(0))
                .then_with(|| a.started_at.cmp(&b.started_at))
        })
        .filter(|t| !matches!(t.status, TraceStatus::Running | TraceStatus::Passed))
        .and_then(|trace| {
            let rel = Path::new(ACDD_DIR)
                .join("run")
                .join(snapshot.run.run_id.as_str())
                .join(&trace.log_relpath);
            let mut file = open_confined(primary, &rel, fs::OpenOptions::new().read(true)).ok()?; // allow-discard: missing trace log yields None tail
            let len = file.metadata().ok()?.len();
            read_tail_utf8(&mut file, len, max_bytes)
        });

    (unresolved_findings, failed_trace_log_tail)
}

pub(super) fn apply_tier2_findings(
    resp: &mut ClaimResp,
    running_bytes: &mut usize,
    req: &ClaimContextRequest,
    target_cap: usize,
    hard_cap: usize,
) -> Result<(), AcddError> {
    if req.unresolved_findings.is_none() && req.failed_trace_log_tail.is_none() {
        return Ok(());
    }
    let optional_target_cap = req.optional_target_cap();
    let tail = req
        .failed_trace_log_tail
        .as_deref()
        .map(|s| utf8_tail(s, req.profile.limits.diagnostic_inline_bytes));
    let base_bytes = *running_bytes;
    let candidates = [
        Some(json!({ "findings": req.unresolved_findings, "failed_trace_log_tail": tail })),
        (req.unresolved_findings.is_some() && tail.is_some())
            .then(|| json!({ "findings": req.unresolved_findings })),
    ]
    .into_iter()
    .flatten()
    .chain(
        std::iter::once_with(move || {
            if req.unresolved_findings.is_some() {
                return None;
            }
            let full_tail = req.failed_trace_log_tail.as_deref()?;
            let empty_payload = json!({ "findings": Value::Null, "failed_trace_log_tail": "" });
            let overhead = Lens::json_field_delta("unresolved_findings", &empty_payload);
            let available = optional_target_cap.saturating_sub(base_bytes + overhead);
            (available >= 64).then(|| {
                json!({
                    "findings": Value::Null,
                    "failed_trace_log_tail": utf8_tail(full_tail, available),
                })
            })
        })
        .flatten(),
    );
    for payload in candidates {
        let delta = Lens::json_field_delta("unresolved_findings", &payload);
        if *running_bytes + delta <= optional_target_cap {
            resp.attach_findings(payload);
            *running_bytes += delta;
            return Ok(());
        }
    }
    record_omitted_section(
        resp,
        running_bytes,
        "unresolved_findings",
        target_cap,
        hard_cap,
        None,
    )?;
    Ok(())
}
