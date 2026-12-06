//! Container readiness reconciliation and canonical `seq_order` computation for `sync`.

use super::patch::{collect_descendant_ids, is_active_status, PatchAccumulator};
use crate::machine::graph::{is_pre_task_root_node, is_swarm_container_node};
use crate::machine::inputs::MachineProfileInput;
use crate::types::{GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot};
use std::collections::{BTreeMap, BTreeSet};

fn demote_ready_ordered_nodes<'a>(
    ordered_ids: &[String],
    snap: &'a RunGraphSnapshot,
    added: &mut [GateNodeRecord],
    acc: &mut PatchAccumulator<'a>,
) {
    let mut seen_non_terminal = false;
    for id in ordered_ids {
        if let Some(a) = added.iter().find(|n| &n.node_id == id) {
            if !matches!(a.status, NodeStatus::Completed | NodeStatus::Cancelled) {
                seen_non_terminal = true;
            }
            continue;
        }
        let Some(n) = snap.nodes.iter().find(|n| &n.node_id == id) else {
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
            continue;
        }
        let desc = collect_descendant_ids(snap, added, &n.node_id);
        let desc_safe = desc.iter().all(|did| {
            snap.nodes
                .iter()
                .chain(added.iter())
                .find(|x| &x.node_id == did)
                .is_some_and(|x| x.claim_revision == 0)
                && acc
                    .status(snap, added, did)
                    .is_some_and(|st| matches!(st, NodeStatus::Pending | NodeStatus::Ready))
        });
        if !desc_safe {
            seen_non_terminal = true;
            continue;
        }
        acc.set_status(snap, added, &n.node_id, NodeStatus::Pending);
        for did in desc {
            if acc.status(snap, added, &did) == Some(NodeStatus::Ready) {
                acc.set_status(snap, added, &did, NodeStatus::Pending);
            }
        }
    }
}

fn parallel_container_limit(
    container_id: &str,
    snap: &RunGraphSnapshot,
    added: &[GateNodeRecord],
    profile: &MachineProfileInput,
) -> Option<usize> {
    let container = snap
        .nodes
        .iter()
        .chain(added.iter())
        .find(|n| n.node_id == container_id && n.kind == NodeKind::Container)?;
    let gate =
        crate::machine::graph::resolve_gate_def_in_snapshot(snap, profile, container).ok()?;
    (gate.mode == acdd_core::GateMode::Parallel)
        .then(|| gate.max_concurrency.unwrap_or(usize::MAX).max(1))
}

fn reconcile_parallel_children<'a>(
    ordered_ids: &[String],
    limit: usize,
    snap: &'a RunGraphSnapshot,
    target: &RunGraphSnapshot,
    added: &mut [GateNodeRecord],
    acc: &mut PatchAccumulator<'a>,
    profile: &MachineProfileInput,
) {
    let active_count = ordered_ids
        .iter()
        .filter(|id| acc.status(snap, added, id).is_some_and(is_active_status))
        .count();
    let to_ready: Vec<String> = ordered_ids
        .iter()
        .filter(|id| acc.status(snap, added, id) == Some(NodeStatus::Pending))
        .take(limit.saturating_sub(active_count))
        .cloned()
        .collect();
    for id in to_ready {
        acc.set_status(snap, added, &id, NodeStatus::Ready);
        if snap
            .nodes
            .iter()
            .chain(added.iter())
            .any(|n| n.node_id == id && n.kind == NodeKind::Container)
        {
            let child_ids = ordered_children_ids(&id, snap, target, added);
            if let Some(child_limit) = parallel_container_limit(&id, snap, added, profile) {
                reconcile_parallel_children(
                    &child_ids,
                    child_limit,
                    snap,
                    target,
                    added,
                    acc,
                    profile,
                );
            } else {
                reconcile_ordered_sequence(
                    &child_ids,
                    false,
                    snap,
                    target,
                    added,
                    acc,
                    Some(profile),
                );
            }
        }
    }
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
) {
    if demote {
        demote_ready_ordered_nodes(ordered_ids, snap, added, acc);
    }

    if ordered_ids
        .iter()
        .any(|id| acc.status(snap, added, id).is_some_and(is_active_status))
    {
        return;
    }

    if let Some(first_pending) = ordered_ids
        .iter()
        .find(|id| acc.status(snap, added, id) == Some(NodeStatus::Pending))
    {
        acc.set_status(snap, added, first_pending, NodeStatus::Ready);
        if snap
            .nodes
            .iter()
            .chain(added.iter())
            .any(|n| &n.node_id == first_pending && n.kind == NodeKind::Container)
        {
            let child_ids = ordered_children_ids(first_pending, snap, target, added);
            if let Some(limit) =
                profile.and_then(|p| parallel_container_limit(first_pending, snap, added, p))
            {
                let prof = profile.expect("checked Some");
                reconcile_parallel_children(&child_ids, limit, snap, target, added, acc, prof);
            } else {
                reconcile_ordered_sequence(&child_ids, demote, snap, target, added, acc, profile);
            }
        }
    }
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
        .filter(|n| n.parent_id.as_deref() == Some(parent_id))
        .map(|n| n.node_id.as_str())
        .collect();
    let mut ids: Vec<String> = target
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_deref() == Some(parent_id) && live.contains(n.node_id.as_str()))
        .map(|n| n.node_id.clone())
        .collect();
    let mut extras: Vec<&GateNodeRecord> = snap
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_deref() == Some(parent_id) && !ids.contains(&n.node_id))
        .collect();
    extras.sort_by_key(|n| n.seq_order);
    ids.extend(extras.into_iter().map(|n| n.node_id.clone()));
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
) {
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
            .map(|n| n.node_id.clone())
            .collect();
        if want_pre {
            for n in &snapshot.nodes {
                if n.parent_id.is_none()
                    && is_pre_task_root_node(snapshot, n)
                    && !ids.contains(&n.node_id)
                {
                    ids.push(n.node_id.clone());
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
        );
    }
    let all_tasks_done = pre_ok
        && snapshot
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Task)
            .all(|n| {
                matches!(
                    acc.effective_status(n),
                    NodeStatus::Completed | NodeStatus::Cancelled
                )
            })
        && added_nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Task)
            .all(|n| matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled));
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
        );
    }
    let container_ids: Vec<String> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::Container
                && !is_swarm_container_node(snapshot, n)
                && matches!(
                    acc.effective_status(n),
                    NodeStatus::Ready | NodeStatus::InProgress
                )
        })
        .map(|n| n.node_id.clone())
        .collect();
    for cid in container_ids {
        let child_ids = ordered_children_ids(&cid, snapshot, target, added_nodes);
        if let Some(limit) = parallel_container_limit(&cid, snapshot, added_nodes, profile) {
            reconcile_parallel_children(
                &child_ids,
                limit,
                snapshot,
                target,
                added_nodes,
                acc,
                profile,
            );
        } else {
            reconcile_ordered_sequence(
                &child_ids,
                true,
                snapshot,
                target,
                added_nodes,
                acc,
                Some(profile),
            );
        }
    }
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
    let target_idx_by_id: BTreeMap<&str, usize> = target
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.node_id.as_str(), i))
        .collect();

    let mut subtree_end: Vec<usize> = (0..target.nodes.len()).collect();
    for i in (0..target.nodes.len()).rev() {
        if let Some(pid) = target.nodes[i].parent_id.as_deref() {
            if let Some(&p_idx) = target_idx_by_id.get(pid) {
                subtree_end[p_idx] = subtree_end[p_idx].max(subtree_end[i]);
            }
        }
    }

    let mut orphan_by_parent: BTreeMap<&str, Vec<&GateNodeRecord>> = BTreeMap::new();
    for n in &snapshot.nodes {
        if !target_ids.contains(n.node_id.as_str()) {
            if let Some(pid) = n.parent_id.as_deref() {
                orphan_by_parent.entry(pid).or_default().push(n);
            }
        }
    }
    for children in orphan_by_parent.values_mut() {
        children.sort_by_key(|n| n.seq_order);
    }

    fn push_subtree<'a>(
        node_id: &str,
        orphan_by_parent: &BTreeMap<&'a str, Vec<&'a GateNodeRecord>>,
        live_ids: &BTreeSet<&str>,
        seen: &mut BTreeSet<String>,
        out: &mut Vec<String>,
    ) {
        if live_ids.contains(node_id) && seen.insert(node_id.to_owned()) {
            out.push(node_id.to_owned());
        }
        if let Some(children) = orphan_by_parent.get(node_id) {
            for child in children {
                push_subtree(&child.node_id, orphan_by_parent, live_ids, seen, out);
            }
        }
    }

    let first_tasks_idx = target
        .nodes
        .iter()
        .position(|n| is_swarm_container_node(target, n));
    let first_post_idx = target.nodes.iter().enumerate().position(|(idx, n)| {
        first_tasks_idx.is_some_and(|t_idx| idx > t_idx)
            && n.parent_id.is_none()
            && !is_swarm_container_node(target, n)
    });
    let mut legacy_pre: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| is_pre_task_root_node(snapshot, n) && !target_ids.contains(n.node_id.as_str()))
        .collect();
    legacy_pre.sort_by_key(|n| n.seq_order);
    let mut legacy_tasks: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            ((n.kind == NodeKind::Container && is_swarm_container_node(snapshot, n))
                || n.kind == NodeKind::Task
                || n.kind == NodeKind::TaskGate)
                && !target_ids.contains(n.node_id.as_str())
        })
        .collect();
    legacy_tasks.sort_by_key(|n| n.seq_order);

    let mut ordered_ids = Vec::with_capacity(live_ids.len());
    let mut seen = BTreeSet::new();
    let mut open_ends: Vec<(usize, usize)> = Vec::new();
    let (mut flushed_pre, mut flushed_tasks) = (false, false);

    let flush_group =
        |group: &[&GateNodeRecord], seen: &mut BTreeSet<String>, out: &mut Vec<String>| {
            for n in group {
                push_subtree(&n.node_id, &orphan_by_parent, &live_ids, seen, out);
            }
        };

    for (idx, t_node) in target.nodes.iter().enumerate() {
        if !flushed_pre && (first_tasks_idx == Some(idx) || first_post_idx == Some(idx)) {
            flush_group(&legacy_pre, &mut seen, &mut ordered_ids);
            flushed_pre = true;
        }
        if !flushed_tasks && first_post_idx == Some(idx) {
            flush_group(&legacy_tasks, &mut seen, &mut ordered_ids);
            flushed_tasks = true;
        }
        if live_ids.contains(t_node.node_id.as_str()) && seen.insert(t_node.node_id.clone()) {
            ordered_ids.push(t_node.node_id.clone());
        }
        open_ends.push((idx, subtree_end[idx]));
        while open_ends.last().is_some_and(|&(_, end)| end == idx) {
            let (done_idx, _) = open_ends.pop().expect("checked non-empty");
            if let Some(orphans) = orphan_by_parent.get(target.nodes[done_idx].node_id.as_str()) {
                flush_group(orphans, &mut seen, &mut ordered_ids);
            }
        }
    }
    if !flushed_pre {
        flush_group(&legacy_pre, &mut seen, &mut ordered_ids);
    }
    if !flushed_tasks {
        flush_group(&legacy_tasks, &mut seen, &mut ordered_ids);
    }
    let mut remaining: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| !seen.contains(&n.node_id))
        .collect();
    remaining.sort_by_key(|n| n.seq_order);
    flush_group(&remaining, &mut seen, &mut ordered_ids);

    let mut seq_updates = Vec::new();
    for (next_seq, nid) in ordered_ids.into_iter().enumerate() {
        let seq = next_seq as u32;
        if let Some(existing) = snapshot.nodes.iter().find(|n| n.node_id == nid) {
            if existing.seq_order != seq {
                seq_updates.push((nid, seq));
            }
        } else if let Some(added) = added_nodes.iter_mut().find(|n| n.node_id == nid) {
            added.seq_order = seq;
        }
    }
    seq_updates
}
