//! Spec field resolution, badge projection, display filtering, and roadmap grouping.

use super::super::types::{ActiveRunMap, DiscoveredWorkspace, SpecInfo};
use crate::config::specs::{RoadmapBadgeKey, RoadmapGroupBy};
use crate::spec::document::{SpecDocument, SpecStatus};
use crate::spec::types::{
    RoadmapBadge, RoadmapGroup, RoadmapReq, RoadmapResp, RoadmapSpecEntry, RoadmapWave,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn passes_schema_visibility(info: &SpecInfo, req: &RoadmapReq) -> bool {
    req.all
        || req.spec.as_deref() == Some(info.effective_spec.as_str())
        || req.spec_id.as_ref().map(|id| id.as_str()) == Some(info.spec_id.as_str())
        || info.roadmap_visible
}

fn scalar_field_str(val: &Value) -> Option<String> {
    match val {
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(if *b { "true" } else { "false" }.to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn format_field_value(val: &Value) -> Option<String> {
    if let Some(s) = scalar_field_str(val) {
        return (!s.trim().is_empty()).then_some(s);
    }
    if let Value::Array(items) = val {
        let joined: Vec<String> = items
            .iter()
            .filter_map(scalar_field_str)
            .filter(|s| !s.trim().is_empty())
            .collect();
        return (!joined.is_empty()).then(|| joined.join(", "));
    }
    None
}

fn collect_spec_tags(doc: &SpecDocument) -> BTreeSet<String> {
    let mut tags = BTreeSet::new();
    if let Some(val) = doc.fields.get("tags") {
        match val {
            Value::String(s) if !s.trim().is_empty() => {
                tags.insert(s.clone());
            }
            Value::Array(items) => {
                for item in items {
                    if let Some(s) = item.as_str().filter(|s| !s.trim().is_empty()) {
                        tags.insert(s.to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    for task in &doc.tasks {
        tags.extend(task.tags.iter().cloned());
    }
    for item in doc.items.values().flatten() {
        tags.extend(item.tags.iter().cloned());
    }
    tags
}

fn spec_status_str(status: SpecStatus) -> &'static str {
    match status {
        SpecStatus::Planned => "planned",
        SpecStatus::Active => "active",
        SpecStatus::Completed => "completed",
        SpecStatus::Cancelled => "cancelled",
    }
}

fn readiness_label(status: &str) -> &str {
    if status == "planned" {
        "blocked"
    } else {
        status
    }
}

fn resolve_spec_field_value(
    info: &SpecInfo,
    effective_spec: &str,
    status: Option<&str>,
    key: &str,
) -> Option<String> {
    match key {
        "readiness" => status.map(|s| readiness_label(s).to_owned()),
        "spec" => Some(effective_spec.to_owned()),
        "status" => Some(
            status
                .map(str::to_owned)
                .unwrap_or_else(|| spec_status_str(info.doc.status).to_owned()),
        ),
        "doc_type" => Some(info.doc.doc_type.clone()),
        "workflow" => info.doc.workflow.clone(),
        "id" => Some(info.spec_id.as_str().to_owned()),
        "tags" => {
            let joined: Vec<String> = collect_spec_tags(&info.doc).into_iter().collect();
            (!joined.is_empty()).then(|| joined.join(", "))
        }
        other => info.doc.fields.get(other).and_then(format_field_value),
    }
}

fn spec_matches_field(
    info: &SpecInfo,
    effective_spec: &str,
    status: Option<&str>,
    key: &str,
    expected: &str,
) -> bool {
    match key {
        "readiness" => status.map(readiness_label) == Some(expected),
        "spec" => effective_spec == expected,
        "status" => status.unwrap_or_else(|| spec_status_str(info.doc.status)) == expected,
        "doc_type" => info.doc.doc_type == expected,
        "workflow" => info.doc.workflow.as_deref() == Some(expected),
        "id" => info.spec_id.as_str() == expected,
        "tags" => collect_spec_tags(&info.doc).contains(expected),
        other => match info.doc.fields.get(other) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(scalar_field_str)
                .any(|s| s == expected),
            Some(val) => scalar_field_str(val).as_deref() == Some(expected),
            None => false,
        },
    }
}

pub(super) fn project_badges(
    info: &SpecInfo,
    effective_spec: &str,
    status: &str,
    badge_names: &[RoadmapBadgeKey],
) -> Vec<RoadmapBadge> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for badge in badge_names {
        let key = badge.as_str().trim();
        if key.is_empty() || !seen.insert(key.to_owned()) {
            continue;
        }
        if let Some(value) = resolve_spec_field_value(info, effective_spec, Some(status), key) {
            out.push(RoadmapBadge {
                name: key.to_owned(),
                value,
            });
        }
    }
    out
}

/// Group all entries in a [`RoadmapResp`] along `axis` (`spec`, `status`, `doc_type`,
/// `readiness`, or a projected badge name), placing entries without a value into `(none)`.
pub fn group_roadmap_resp(resp: &RoadmapResp, axis: &RoadmapGroupBy) -> Vec<RoadmapGroup> {
    group_roadmap_entries_with(
        axis,
        &resp.in_progress,
        &resp.waves,
        &resp.archived,
        |_, _| None,
    )
}

fn group_roadmap_entries_with<F>(
    axis: &RoadmapGroupBy,
    in_progress: &[RoadmapSpecEntry],
    waves: &[RoadmapWave],
    archived: &[RoadmapSpecEntry],
    mut resolve_custom: F,
) -> Vec<RoadmapGroup>
where
    F: FnMut(&RoadmapSpecEntry, &str) -> Option<String>,
{
    let mut buckets: BTreeMap<String, Vec<RoadmapSpecEntry>> = BTreeMap::new();
    let mut none_bucket: Vec<RoadmapSpecEntry> = Vec::new();
    let all_entries = in_progress
        .iter()
        .chain(waves.iter().flat_map(|w| &w.specs))
        .chain(archived.iter());

    for entry in all_entries {
        let group_val = match axis {
            RoadmapGroupBy::Spec => Some(entry.spec.clone()),
            RoadmapGroupBy::Status => Some(entry.status.clone()),
            RoadmapGroupBy::DocType => Some(entry.doc_type.clone()),
            RoadmapGroupBy::Readiness => Some(readiness_label(&entry.status).to_owned()),
            RoadmapGroupBy::Wave => None,
            RoadmapGroupBy::Field(other) => resolve_custom(entry, other).or_else(|| {
                entry
                    .badges
                    .iter()
                    .find(|b| b.name == *other)
                    .map(|b| b.value.clone())
            }),
        };
        match group_val
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(label) => {
                buckets
                    .entry(label.to_owned())
                    .or_default()
                    .push(entry.clone());
            }
            None => none_bucket.push(entry.clone()),
        }
    }

    let mut groups: Vec<RoadmapGroup> = buckets
        .into_iter()
        .map(|(group, specs)| RoadmapGroup { group, specs })
        .collect();
    if !none_bucket.is_empty() {
        groups.push(RoadmapGroup {
            group: "(none)".to_owned(),
            specs: none_bucket,
        });
    }
    groups
}

pub(super) fn build_roadmap_groups(
    axis: &RoadmapGroupBy,
    in_progress: &[RoadmapSpecEntry],
    waves: &[RoadmapWave],
    archived: &[RoadmapSpecEntry],
    discovered: &DiscoveredWorkspace,
    active_runs_by_spec: &ActiveRunMap,
) -> Vec<RoadmapGroup> {
    group_roadmap_entries_with(axis, in_progress, waves, archived, |entry, other| {
        discovered
            .entry_spec_info(entry, active_runs_by_spec, true)
            .and_then(|info| {
                resolve_spec_field_value(info, &entry.spec, Some(&entry.status), other)
            })
    })
}

pub(super) fn passes_display_filter(
    info: &SpecInfo,
    status: Option<&str>,
    req: &RoadmapReq,
) -> bool {
    let effective_spec = info.effective_spec.as_str();
    if let Some(ref target_id) = req.spec_id {
        if info.spec_id != *target_id {
            return false;
        }
    }
    if let Some(ref target_col) = req.spec {
        if effective_spec != *target_col {
            return false;
        }
    }
    if !passes_schema_visibility(info, req) {
        return false;
    }
    if !req.tags.is_empty() {
        let doc_tags = collect_spec_tags(&info.doc);
        if !req.tags.iter().all(|t| doc_tags.contains(t.trim())) {
            return false;
        }
    }
    for raw in &req.fields {
        let Some((key, val)) = raw.split_once('=') else {
            return false;
        };
        if !spec_matches_field(info, effective_spec, status, key.trim(), val.trim()) {
            return false;
        }
    }
    true
}
