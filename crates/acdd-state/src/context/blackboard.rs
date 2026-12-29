//! Tier 5 blackboard relevance filtering, deduplication, and compaction.

use super::budget::{record_omitted_section, MAX_BLACKBOARD_CHARS, MAX_BLACKBOARD_ITEMS};
use super::types::{ClaimContextRequest, ClaimResp};
use crate::machine::gate::lens::Lens;
use crate::types::{BlackboardRecord, BlackboardStatus, BlackboardTopic, GateNodeRecord, NodeKind};
use acdd_core::errors::AcddError;
use serde_json::json;
use std::collections::BTreeSet;

fn blackboard_target_matches_node(
    candidate: &str,
    node: &GateNodeRecord,
    include_task_siblings: bool,
) -> bool {
    if candidate == node.node_id.as_str()
        || node.parent_id.as_ref().map(|p| p.as_str()) == Some(candidate)
    {
        return true;
    }
    node.task_ref.as_ref().is_some_and(|tref| {
        let prefix = format!("task:{tref}");
        candidate == prefix
            || (include_task_siblings
                && candidate
                    .strip_prefix(&prefix)
                    .is_some_and(|rest| rest.starts_with(':')))
    })
}

fn is_blackboard_relevant_to_node(item: &BlackboardRecord, node: &GateNodeRecord) -> bool {
    if !(node.kind == NodeKind::Gate && node.task_ref.is_some()) {
        return true;
    }
    let Some(source_node) = item.node_id.as_ref().map(|n| n.as_str()) else {
        return true;
    };
    if source_node.starts_with("root:") {
        return true;
    }
    blackboard_target_matches_node(source_node, node, true)
        || item
            .recipient_node_id
            .as_ref()
            .is_some_and(|rec| blackboard_target_matches_node(rec.as_str(), node, true))
}

fn is_budget_decision_payload(trimmed: &str) -> bool {
    trimmed.starts_with("BUDGET_OVERRIDE:")
        || BlackboardRecord::parse_numeric_budget_approval(trimmed).is_some()
}

fn blackboard_dedup_key(item: &BlackboardRecord) -> (String, String) {
    let trimmed = item.payload.trim();
    if item.topic == BlackboardTopic::Decisions && is_budget_decision_payload(trimmed) {
        let scope_key = match item
            .node_id
            .as_ref()
            .or(item.recipient_node_id.as_ref())
            .map(|n| n.as_str())
        {
            Some(nid) if nid.starts_with("task:") => {
                let rest = &nid["task:".len()..];
                let task_part = rest.split(':').next().unwrap_or(rest);
                format!("task:{task_part}")
            }
            Some(nid) => nid.to_owned(),
            None => String::new(),
        };
        return ("decisions:budget_override".to_owned(), scope_key);
    }
    (item.topic.to_string(), trimmed.to_owned())
}

fn is_priority_blackboard_topic(topic: BlackboardTopic) -> bool {
    matches!(
        topic,
        BlackboardTopic::Decisions | BlackboardTopic::Blockers
    )
}

fn select_blackboard_items(req: &ClaimContextRequest) -> (Vec<&BlackboardRecord>, usize) {
    let mut priority = Vec::new();
    let mut notes = Vec::new();
    for item in &req.blackboard_items {
        if item.status != BlackboardStatus::Open
            || matches!(
                item.topic,
                BlackboardTopic::Deferred | BlackboardTopic::Findings
            )
            || !is_blackboard_relevant_to_node(item, &req.node)
        {
            continue;
        }
        if is_priority_blackboard_topic(item.topic) {
            priority.push(item);
        } else {
            notes.push(item);
        }
    }
    if priority.is_empty() && notes.is_empty() {
        return (Vec::new(), 0);
    }
    let mut deduped = Vec::new();
    let mut seen_keys = BTreeSet::new();
    for item in priority.iter().chain(notes.iter()).rev() {
        if seen_keys.insert(blackboard_dedup_key(item)) {
            deduped.push(*item);
        }
    }
    deduped.reverse();
    let relevant_total = deduped.len();
    let (mut priority_dedup, notes_dedup): (Vec<_>, Vec<_>) = deduped
        .into_iter()
        .partition(|item| is_priority_blackboard_topic(item.topic));
    let selected = if priority_dedup.len() >= MAX_BLACKBOARD_ITEMS {
        let start = priority_dedup.len().saturating_sub(MAX_BLACKBOARD_ITEMS);
        priority_dedup.drain(start..).collect()
    } else {
        let remaining_slots = MAX_BLACKBOARD_ITEMS - priority_dedup.len();
        let notes_start = notes_dedup.len().saturating_sub(remaining_slots);
        priority_dedup.extend(&notes_dedup[notes_start..]);
        priority_dedup
    };
    (selected, relevant_total)
}

const MAX_BLACKBOARD_POINTER_CHARS: usize = 120;

fn is_blackboard_targeting_claimed_node(item: &BlackboardRecord, node: &GateNodeRecord) -> bool {
    item.node_id
        .as_ref()
        .is_some_and(|c| blackboard_target_matches_node(c.as_str(), node, false))
        || item
            .recipient_node_id
            .as_ref()
            .is_some_and(|c| blackboard_target_matches_node(c.as_str(), node, false))
}

fn compact_blackboard_summary(payload: &str) -> String {
    const ELLIPSIS: &str = "...";
    let body_limit = MAX_BLACKBOARD_POINTER_CHARS.saturating_sub(ELLIPSIS.len());
    let mut out = String::new();
    let mut count = 0usize;
    let mut truncated = false;
    for word in payload.split_whitespace() {
        if !out.is_empty() {
            if count >= MAX_BLACKBOARD_POINTER_CHARS {
                truncated = true;
                break;
            }
            out.push(' ');
            count += 1;
        }
        for ch in word.chars() {
            if count >= MAX_BLACKBOARD_POINTER_CHARS {
                truncated = true;
                break;
            }
            out.push(ch);
            count += 1;
        }
        if truncated {
            break;
        }
    }
    if truncated {
        let mut cut: String = out.chars().take(body_limit).collect();
        cut.push_str(ELLIPSIS);
        cut
    } else {
        out
    }
}

pub(super) fn apply_tier5_blackboard(
    resp: &mut ClaimResp,
    running_bytes: &mut usize,
    req: &ClaimContextRequest,
    target_cap: usize,
    hard_cap: usize,
) -> Result<usize, AcddError> {
    let (selected, relevant_total) = select_blackboard_items(req);
    if relevant_total == 0 {
        return Ok(0);
    }
    let latest_target_decision_id = selected
        .iter()
        .rev()
        .find(|item| {
            item.topic == BlackboardTopic::Decisions
                && is_blackboard_targeting_claimed_node(item, &req.node)
        })
        .and_then(|item| item.id);
    let optional_target_cap = req.optional_target_cap();
    for item in selected {
        let keep_full = req.full_detail
            || item.topic == BlackboardTopic::Blockers
            || (item.topic == BlackboardTopic::Decisions
                && (is_budget_decision_payload(item.payload.trim())
                    || (item.id.is_some() && item.id == latest_target_decision_id)));
        let entry = if keep_full {
            let truncated_payload: String =
                item.payload.chars().take(MAX_BLACKBOARD_CHARS).collect();
            json!({
                "id": item.id,
                "author": item.author,
                "topic": item.topic,
                "status": item.status,
                "gate": item.gate,
                "payload": truncated_payload,
                "created_at": item.created_at,
            })
        } else {
            json!({
                "id": item.id,
                "author": item.author,
                "topic": item.topic,
                "status": item.status,
                "gate": item.gate,
                "payload": compact_blackboard_summary(&item.payload),
                "compact": true,
                "created_at": item.created_at,
            })
        };
        let delta = Lens::json_array_item_delta("blackboard", resp.blackboard.is_empty(), &entry);
        if *running_bytes + delta <= optional_target_cap {
            resp.push_blackboard_entry(entry);
            *running_bytes += delta;
        } else {
            break;
        }
    }
    if resp.blackboard.len() < relevant_total {
        record_omitted_section(
            resp,
            running_bytes,
            "blackboard",
            target_cap,
            hard_cap,
            Some(relevant_total),
        )?;
    }
    Ok(relevant_total)
}
