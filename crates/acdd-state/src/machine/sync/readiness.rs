//! Container readiness reconciliation and canonical `seq_order` computation for `sync`.

use super::patch::{is_target_precompleted_skip, PatchAccumulator};
use crate::machine::graph::{is_pre_task_root_node, is_swarm_container_node};
use crate::machine::inputs::MachineProfileInput;
use crate::machine::tree::gate_def::resolve_gate_def_in_snapshot;
use crate::machine::tree::nav::collect_descendant_nodes_with_added;
use crate::types::{GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot};
use acdd_core::errors::AcddError;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn reconcile_container_children<'a>(
    container_id: &str,
    demote: bool,
    snap: &'a RunGraphSnapshot,
    target: &RunGraphSnapshot,
    added: &mut [GateNodeRecord],
    acc: &mut PatchAccumulator<'a>,
    profile: Option<&MachineProfileInput>,
) -> Result<(), AcddError> {
    let child_ids = ordered_children_ids(container_id, snap, target, added);
    let limit = match profile {
        Some(p) => {
            if let Some(c) = snap.nodes.iter().chain(added.iter()).find(|n| {
                n.node_id.as_str() == container_id
                    && n.kind == NodeKind::Container
                    && !n.is_shard_root()
            }) {
                let gate = resolve_gate_def_in_snapshot(snap, p, c)?;
                (gate.mode == acdd_core::GateMode::Parallel)
                    .then(|| gate.max_concurrency.unwrap_or(usize::MAX).max(1))
            } else {
                None
            }
        }
        None => None,
    };
    if let Some(limit) = limit {
        let prof = profile.expect("checked Some");
        reconcile_parallel_children(&child_ids, limit, snap, target, added, acc, prof)?;
    } else {
        reconcile_ordered_sequence(&child_ids, demote, snap, target, added, acc, profile)?;
    }
    Ok(())
}

fn try_demote_container_node<'a>(
    node_id: &str,
    snap: &'a RunGraphSnapshot,
    added: &mut [GateNodeRecord],
    acc: &mut PatchAccumulator<'a>,
) -> bool {
    let desc: Vec<String> = collect_descendant_nodes_with_added(snap, added, node_id)
        .into_iter()
        .map(|d| d.node_id.as_str().to_owned())
        .collect();
    let desc_safe = desc.iter().all(|did| {
        snap.nodes
            .iter()
            .chain(added.iter())
            .find(|x| x.node_id.as_str() == did.as_str())
            .is_some_and(|x| x.claim_revision == 0)
            && acc
                .status(snap, added, did)
                .is_some_and(|st| matches!(st, NodeStatus::Pending | NodeStatus::Ready))
    });
    if !desc_safe {
        return false;
    }
    acc.set_status(snap, added, node_id, NodeStatus::Pending);
    for did in desc {
        if acc.status(snap, added, &did) == Some(NodeStatus::Ready) {
            acc.set_status(snap, added, &did, NodeStatus::Pending);
        }
    }
    true
}

fn demote_ready_ordered_nodes<'a>(
    ordered_ids: &[String],
    snap: &'a RunGraphSnapshot,
    added: &mut [GateNodeRecord],
    acc: &mut PatchAccumulator<'a>,
) {
    let mut seen_non_terminal = false;
    for id in ordered_ids {
        if let Some(a) = added.iter_mut().find(|a| a.node_id.as_str() == id.as_str()) {
            if seen_non_terminal && a.status == NodeStatus::Ready {
                a.status = NodeStatus::Pending;
            } else if !matches!(a.status, NodeStatus::Completed | NodeStatus::Cancelled) {
                seen_non_terminal = true;
            }
            continue;
        }
        let Some(n) = snap
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == id.as_str())
        else {
            continue;
        };
        let eff = acc.effective_status(n);
        if !(seen_non_terminal && eff == NodeStatus::Ready && n.claim_revision == 0) {
            if !matches!(eff, NodeStatus::Completed | NodeStatus::Cancelled) {
                seen_non_terminal = true;
            }
            continue;
        }
        if n.kind != NodeKind::Container {
            acc.upsert(n, |patch| patch.new_status = NodeStatus::Pending);
        } else if !try_demote_container_node(n.node_id.as_str(), snap, added, acc) {
            seen_non_terminal = true;
        }
    }
}

fn is_precompleted_skip_in_sync<'a>(
    id: &str,
    snap: &'a RunGraphSnapshot,
    target: &RunGraphSnapshot,
    added: &[GateNodeRecord],
    acc: &PatchAccumulator<'a>,
) -> bool {
    acc.status(snap, added, id) == Some(NodeStatus::Completed)
        || target
            .nodes
            .iter()
            .any(|t| t.node_id.as_str() == id && is_target_precompleted_skip(t))
}

pub(super) fn reconcile_parallel_children<'a>(
    ordered_ids: &[String],
    limit: usize,
    snap: &'a RunGraphSnapshot,
    target: &RunGraphSnapshot,
    added: &mut [GateNodeRecord],
    acc: &mut PatchAccumulator<'a>,
    profile: &MachineProfileInput,
) -> Result<(), AcddError> {
    let active_count = ordered_ids
        .iter()
        .filter(|id| acc.status(snap, added, id).is_some_and(is_active_status))
        .count();
    let to_ready: Vec<String> = ordered_ids
        .iter()
        .filter(|id| {
            acc.status(snap, added, id) == Some(NodeStatus::Pending)
                && !is_precompleted_skip_in_sync(id, snap, target, added, acc)
        })
        .take(limit.saturating_sub(active_count))
        .cloned()
        .collect();
    for id in to_ready {
        acc.set_status(snap, added, &id, NodeStatus::Ready);
        if snap
            .nodes
            .iter()
            .chain(added.iter())
            .any(|n| n.node_id.as_str() == id.as_str() && n.kind == NodeKind::Container)
        {
            reconcile_container_children(&id, false, snap, target, added, acc, Some(profile))?;
        }
    }
    Ok(())
}

/// Shared sequential readiness reconciler for root sequences, root containers, and task gates.
pub(super) fn reconcile_ordered_sequence<'a>(
    ordered_ids: &[String],
    demote: bool,
    snap: &'a RunGraphSnapshot,
    target: &RunGraphSnapshot,
    added: &mut [GateNodeRecord],
    acc: &mut PatchAccumulator<'a>,
    profile: Option<&MachineProfileInput>,
) -> Result<(), AcddError> {
    if demote {
        demote_ready_ordered_nodes(ordered_ids, snap, added, acc);
    }

    if ordered_ids
        .iter()
        .any(|id| acc.status(snap, added, id).is_some_and(is_active_status))
    {
        return Ok(());
    }

    if let Some(first_pending) = ordered_ids.iter().find(|id| {
        acc.status(snap, added, id) == Some(NodeStatus::Pending)
            && !is_precompleted_skip_in_sync(id, snap, target, added, acc)
    }) {
        acc.set_status(snap, added, first_pending, NodeStatus::Ready);
        if snap
            .nodes
            .iter()
            .chain(added.iter())
            .any(|n| n.node_id.as_str() == first_pending.as_str() && n.kind == NodeKind::Container)
        {
            reconcile_container_children(first_pending, demote, snap, target, added, acc, profile)?;
        }
    }
    Ok(())
}

pub(super) fn ordered_children_ids(
    parent_id: &str,
    snap: &RunGraphSnapshot,
    target: &RunGraphSnapshot,
    added: &[GateNodeRecord],
) -> Vec<String> {
    let live: BTreeSet<&str> = snap
        .nodes
        .iter()
        .chain(added.iter())
        .filter(|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_id))
        .map(|n| n.node_id.as_str())
        .collect();
    let mut ids: Vec<String> = target
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_id)
                && live.contains(n.node_id.as_str())
        })
        .map(|n| n.node_id.as_str().to_owned())
        .collect();
    let mut extras: Vec<&GateNodeRecord> = snap
        .nodes
        .iter()
        .chain(added.iter())
        .filter(|n| {
            n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_id)
                && !ids.iter().any(|id| id == n.node_id.as_str())
        })
        .collect();
    extras.sort_by_key(|n| n.seq_order);
    ids.extend(extras.into_iter().map(|n| n.node_id.as_str().to_owned()));
    ids
}

pub(super) fn reconcile_root_readiness<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    target: &RunGraphSnapshot,
    target_first_tasks_seq: Option<u32>,
    acc: &mut PatchAccumulator<'a>,
    added_nodes: &mut [GateNodeRecord],
    pre_ok: bool,
) -> Result<(), AcddError> {
    let top_ids_for = |added: &[GateNodeRecord], want_pre: bool| -> Vec<String> {
        let mut ids: Vec<String> = target
            .nodes
            .iter()
            .filter(|n| {
                n.parent_id.is_none()
                    && !is_swarm_container_node(target, n)
                    && target_first_tasks_seq.is_some_and(|ts| n.seq_order < ts) == want_pre
                    && (snapshot.nodes.iter().any(|e| e.node_id == n.node_id)
                        || added.iter().any(|a| a.node_id == n.node_id))
            })
            .map(|n| n.node_id.as_str().to_owned())
            .collect();
        if want_pre {
            for n in &snapshot.nodes {
                if n.parent_id.is_none()
                    && is_pre_task_root_node(snapshot, n)
                    && !ids.iter().any(|id| id == n.node_id.as_str())
                {
                    ids.push(n.node_id.as_str().to_owned());
                }
            }
        }
        ids
    };

    if !pre_ok {
        let pre_top_ids = top_ids_for(added_nodes, true);
        reconcile_ordered_sequence(
            &pre_top_ids,
            true,
            snapshot,
            target,
            added_nodes,
            acc,
            Some(profile),
        )?;
    }

    let has_empty_pending_swarm = snapshot.nodes.iter().chain(added_nodes.iter()).any(|n| {
        n.kind == NodeKind::Container
            && !n.is_shard_root()
            && is_swarm_container_node(snapshot, n)
            && !snapshot
                .nodes
                .iter()
                .chain(added_nodes.iter())
                .any(|c| c.parent_id.as_ref().map(|p| p.as_str()) == Some(n.node_id.as_str()))
            && acc
                .status(snapshot, added_nodes, n.node_id.as_str())
                .is_some_and(|st| !matches!(st, NodeStatus::Completed | NodeStatus::Cancelled))
    });
    let all_tasks_done = pre_ok
        && !has_empty_pending_swarm
        && snapshot
            .nodes
            .iter()
            .chain(added_nodes.iter())
            .filter(|n| n.is_shard_root())
            .all(|n| {
                acc.status(snapshot, added_nodes, n.node_id.as_str())
                    .is_some_and(|st| matches!(st, NodeStatus::Completed | NodeStatus::Cancelled))
            });
    if all_tasks_done {
        let post_top_ids = top_ids_for(added_nodes, false);
        reconcile_ordered_sequence(
            &post_top_ids,
            true,
            snapshot,
            target,
            added_nodes,
            acc,
            Some(profile),
        )?;
    }

    let container_ids: Vec<(String, bool)> = snapshot
        .nodes
        .iter()
        .chain(added_nodes.iter())
        .filter(|n| {
            n.kind == NodeKind::Container
                && !is_swarm_container_node(snapshot, n)
                && acc
                    .status(snapshot, added_nodes, n.node_id.as_str())
                    .is_some_and(|st| matches!(st, NodeStatus::Ready | NodeStatus::InProgress))
        })
        .map(|n| {
            let from_snap = snapshot.nodes.iter().any(|s| s.node_id == n.node_id);
            (
                n.node_id.as_str().to_owned(),
                !n.is_shard_root() && from_snap,
            )
        })
        .collect();
    for (cid, demote) in container_ids {
        reconcile_container_children(
            &cid,
            demote,
            snapshot,
            target,
            added_nodes,
            acc,
            Some(profile),
        )?;
    }
    Ok(())
}

fn build_target_subtree_ends(target: &RunGraphSnapshot) -> Vec<usize> {
    let target_idx_by_id: BTreeMap<&str, usize> = target
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.node_id.as_str(), i))
        .collect();
    let mut subtree_end: Vec<usize> = (0..target.nodes.len()).collect();
    for i in (0..target.nodes.len()).rev() {
        let parent_idx = target.nodes[i]
            .parent_id
            .as_ref()
            .and_then(|pid| target_idx_by_id.get(pid.as_str()));
        if let Some(&p_idx) = parent_idx {
            subtree_end[p_idx] = subtree_end[p_idx].max(subtree_end[i]);
        }
    }
    subtree_end
}

fn collect_orphan_children_by_parent(
    snapshot: &RunGraphSnapshot,
    added_nodes: &[GateNodeRecord],
    target_ids: &BTreeSet<&str>,
) -> BTreeMap<String, Vec<(String, u32)>> {
    let mut orphan_by_parent: BTreeMap<String, Vec<(String, u32)>> = BTreeMap::new();
    for n in snapshot
        .nodes
        .iter()
        .chain(added_nodes.iter())
        .filter(|n| !target_ids.contains(n.node_id.as_str()))
    {
        if let Some(pid) = n.parent_id.as_ref().map(|p| p.as_str()) {
            orphan_by_parent
                .entry(pid.to_owned())
                .or_default()
                .push((n.node_id.as_str().to_owned(), n.seq_order));
        }
    }
    for children in orphan_by_parent.values_mut() {
        children.sort_by_key(|(_, seq)| *seq);
    }
    orphan_by_parent
}

fn apply_reconciled_seq_orders(
    snapshot: &RunGraphSnapshot,
    added_nodes: &mut [GateNodeRecord],
    ordered_ids: Vec<String>,
) -> Vec<(String, u32)> {
    let existing_seq: BTreeMap<&str, u32> = snapshot
        .nodes
        .iter()
        .map(|n| (n.node_id.as_str(), n.seq_order))
        .collect();
    let added_idx: BTreeMap<String, usize> = added_nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.node_id.as_str().to_owned(), i))
        .collect();
    let mut updates = Vec::new();
    for (new_seq, nid) in (0u32..).zip(ordered_ids) {
        if let Some(&idx) = added_idx.get(nid.as_str()) {
            added_nodes[idx].set_seq_order(new_seq);
        } else if existing_seq.get(nid.as_str()).copied() != Some(new_seq) {
            updates.push((nid, new_seq));
        }
    }
    updates
}

pub(super) fn compute_reconciled_seq_order(
    snapshot: &RunGraphSnapshot,
    target: &RunGraphSnapshot,
    added_nodes: &mut [GateNodeRecord],
) -> Vec<(String, u32)> {
    let live_ids: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .chain(added_nodes.iter())
        .map(|n| n.node_id.as_str())
        .collect();
    let target_ids: BTreeSet<&str> = target.nodes.iter().map(|n| n.node_id.as_str()).collect();
    let subtree_end = build_target_subtree_ends(target);
    let orphan_by_parent = collect_orphan_children_by_parent(snapshot, added_nodes, &target_ids);

    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut ordered_ids: Vec<String> = Vec::with_capacity(live_ids.len());

    let mut extra_roots: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            ((n.kind == NodeKind::Container && is_swarm_container_node(snapshot, n))
                || (n.task_ref.is_some()
                    && n.parent_id
                        .as_ref()
                        .is_none_or(|pid| !live_ids.contains(pid.as_str()))))
                && !target_ids.contains(n.node_id.as_str())
        })
        .collect();
    extra_roots.sort_by_key(|n| n.seq_order);
    let mut next_extra = 0usize;

    let mut open_ends: Vec<(usize, usize)> = Vec::new();
    for (idx, t_node) in target.nodes.iter().enumerate() {
        while extra_roots
            .get(next_extra)
            .is_some_and(|extra| t_node.parent_id.is_none() && extra.seq_order <= t_node.seq_order)
        {
            push_subtree(
                extra_roots[next_extra].node_id.as_str(),
                &orphan_by_parent,
                &live_ids,
                &mut seen,
                &mut ordered_ids,
            );
            next_extra += 1;
        }
        if live_ids.contains(t_node.node_id.as_str())
            && seen.insert(t_node.node_id.as_str().to_owned())
        {
            ordered_ids.push(t_node.node_id.as_str().to_owned());
        }
        open_ends.push((idx, subtree_end[idx]));
        while open_ends.last().is_some_and(|&(_, end)| end == idx) {
            let (done_idx, _) = open_ends.pop().expect("checked non-empty");
            let done_id = target.nodes[done_idx].node_id.as_str();
            for (oid, _) in orphan_by_parent.get(done_id).into_iter().flatten() {
                push_subtree(
                    oid,
                    &orphan_by_parent,
                    &live_ids,
                    &mut seen,
                    &mut ordered_ids,
                );
            }
        }
    }

    for extra in &extra_roots[next_extra..] {
        push_subtree(
            extra.node_id.as_str(),
            &orphan_by_parent,
            &live_ids,
            &mut seen,
            &mut ordered_ids,
        );
    }
    let mut remaining: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .chain(added_nodes.iter())
        .filter(|n| !seen.contains(n.node_id.as_str()))
        .collect();
    remaining.sort_by_key(|n| n.seq_order);
    ordered_ids.extend(remaining.into_iter().map(|n| n.node_id.as_str().to_owned()));

    apply_reconciled_seq_orders(snapshot, added_nodes, ordered_ids)
}

fn push_subtree(
    node_id: &str,
    orphan_by_parent: &BTreeMap<String, Vec<(String, u32)>>,
    live_ids: &BTreeSet<&str>,
    seen: &mut BTreeSet<String>,
    out: &mut Vec<String>,
) {
    if live_ids.contains(node_id) && seen.insert(node_id.to_owned()) {
        out.push(node_id.to_owned());
    }
    for (child_id, _) in orphan_by_parent.get(node_id).into_iter().flatten() {
        push_subtree(child_id, orphan_by_parent, live_ids, seen, out);
    }
}

fn is_active_status(status: NodeStatus) -> bool {
    matches!(
        status,
        NodeStatus::Ready | NodeStatus::InProgress | NodeStatus::Stale | NodeStatus::Escalated
    )
}
