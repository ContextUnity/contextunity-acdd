//! Spec attachment, identifier resolution, and goal scope derivation helpers for `start`.

use super::common::normalize_spec_relpath;
use crate::store::traits::StateBackend;
use crate::types::{AttachedSpecItemSummary, AttachedSpecRecord};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::deps::verify_run_level_depends_on;
use crate::usecases::dto::StartReq;
use crate::usecases::lifecycle::read_confined_utf8;
use crate::workflow::ResolvedWorkflow;
use acdd_core::config::{Adapter, SpecConfig, ACDD_CONFIG_FILE, ACDD_DIR};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::spec::discovery::collections::parse_spec_at_relpath;
use acdd_core::spec::discovery::workspace::{collect_workspace_specs, WorkspaceSpecScan};
use acdd_core::spec::{SpecDocument, SpecStatus};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(super) fn collect_requested_specs(req: &StartReq) -> Vec<String> {
    let mut specs = Vec::new();
    for raw in req.spec_path.iter().chain(req.spec_paths.iter()) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !specs.iter().any(|existing| existing == trimmed) {
            specs.push(trimmed.to_owned());
        }
    }
    specs
}

fn resolve_spec_relpath(
    source: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    raw_spec: &str,
    cached_scan: &mut Option<WorkspaceSpecScan>,
) -> Result<String, AcddError> {
    let norm = normalize_spec_relpath(raw_spec)?;
    if !raw_spec.contains('/') && !raw_spec.ends_with(".md") {
        if checked_child(source, Path::new(&norm)).is_ok_and(|abs| abs.is_file()) {
            return Ok(norm);
        }
        let scan = cached_scan.get_or_insert_with(|| collect_workspace_specs(source, collections));
        let matches: Vec<String> = scan
            .specs
            .iter()
            .filter(|entry| entry.doc.id == raw_spec.trim())
            .map(|entry| entry.rel_path.clone())
            .collect();
        match matches.as_slice() {
            [single] => return Ok(single.clone()),
            many if many.len() > 1 => {
                return Err(AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!(
                        "ambiguous spec identifier '{}' matched {} files: {}",
                        raw_spec.trim(),
                        many.len(),
                        many.join(", ")
                    ),
                ));
            }
            _ => {}
        }
    }
    Ok(norm)
}

fn summarize_field_value(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Array(items) => {
            let scalars: Option<Vec<String>> = items
                .iter()
                .map(|v| match v {
                    serde_json::Value::String(s) => Some(s.clone()),
                    serde_json::Value::Bool(b) => Some(b.to_string()),
                    serde_json::Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect();
            scalars
                .map(|vals| vals.join(", "))
                .or_else(|| serde_json::to_string(value).ok())
        }
        serde_json::Value::Object(_) => serde_json::to_string(value).ok(),
    }
}

pub(super) fn build_attached_spec_record(
    rel_path: &str,
    collection: Option<String>,
    doc: &SpecDocument,
) -> AttachedSpecRecord {
    let fields = doc
        .fields
        .iter()
        .filter_map(|(k, v)| summarize_field_value(v).map(|s| (k.clone(), s)))
        .collect();
    let items = doc
        .items
        .iter()
        .filter(|(_, list)| !list.is_empty())
        .map(|(col_key, list)| {
            let summaries = list
                .iter()
                .map(|entry| AttachedSpecItemSummary {
                    item: entry.item.clone(),
                    item_ref: entry.item_ref.as_str().to_owned(),
                    status: format!("{:?}", entry.status).to_ascii_lowercase(),
                })
                .collect();
            (col_key.clone(), summaries)
        })
        .collect();
    let spec_type = doc
        .spec
        .clone()
        .or_else(|| collection.clone())
        .unwrap_or_else(|| doc.doc_type.clone());
    AttachedSpecRecord {
        spec_id: acdd_core::contracts::ids::SpecId::new(&doc.id)
            .expect("validated spec document id"),
        spec_type,
        collection,
        path: rel_path.to_owned(),
        title: doc.title.clone(),
        digest: doc.digest.clone(),
        fields,
        items,
    }
}

pub(super) fn parse_attached_specs(
    source: &Path,
    checkout: &StateEngineConfig,
    backend: &dyn StateBackend,
    collections: &BTreeMap<String, SpecConfig>,
    requested_specs: &[String],
) -> Result<Vec<(String, Option<String>, SpecDocument)>, AcddError> {
    let mut seen_paths = BTreeSet::new();
    let mut seen_ids = BTreeSet::new();
    let mut parsed_specs = Vec::with_capacity(requested_specs.len());
    let mut cached_scan = None;
    for raw_spec in requested_specs {
        let norm_rel = resolve_spec_relpath(source, collections, raw_spec, &mut cached_scan)?;
        if !seen_paths.insert(norm_rel.clone()) {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("duplicate spec attachment '{norm_rel}' in start"),
            ));
        }
        let raw_content = read_confined_utf8(source, &norm_rel)?;
        let (col, doc) = parse_spec_at_relpath(&raw_content, &norm_rel, collections)?;
        if !seen_ids.insert(doc.id.clone()) {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("duplicate spec ID '{}' attached in start", doc.id),
            ));
        }
        if matches!(doc.status, SpecStatus::Completed | SpecStatus::Cancelled) {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!(
                    "cannot start run from spec '{}' with terminal status '{:?}'",
                    doc.id, doc.status
                ),
            ));
        }
        verify_run_level_depends_on(checkout, backend, &doc)?;
        parsed_specs.push((norm_rel, col, doc));
    }
    Ok(parsed_specs)
}

pub(super) fn resolve_goal_scope(
    primary: &Path,
    checkout: &StateEngineConfig,
    source_override: Option<&Adapter>,
    resolved: &ResolvedWorkflow,
    requested_scope: Vec<String>,
) -> Result<Vec<String>, AcddError> {
    if let Some(pattern) = requested_scope
        .iter()
        .find(|pattern| !acdd_core::path_policy::is_valid_scope_glob(pattern))
    {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("goal run has invalid or non-normalized scope glob '{pattern}'"),
        ));
    }
    if !requested_scope.is_empty()
        || resolved.goal_scope != crate::workflow::GoalScopePolicy::SpecPlanning
    {
        return Ok(requested_scope);
    }
    let docs_roots = match source_override {
        Some(adapter) => adapter.docs.clone(),
        None if primary.join(ACDD_CONFIG_FILE).is_file() => {
            acdd_core::config::load_adapter(primary, None)
                .map(|adapter| adapter.docs)
                .unwrap_or_default()
        }
        None => Vec::new(),
    };
    Ok(derive_spec_planning_scope(primary, checkout, &docs_roots))
}

fn derive_spec_planning_scope(
    primary: &Path,
    checkout: &StateEngineConfig,
    docs_roots: &[String],
) -> Vec<String> {
    let mut scope = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push_entry = |raw: &str, check_file: bool| {
        let Some(norm) = acdd_core::path_policy::normalize_rel_path(raw) else {
            return;
        };
        let pat = if norm.contains(['*', '?', '[', '{'])
            || (check_file
                && (checked_child(primary, Path::new(&norm)).is_ok_and(|p| p.is_file())
                    || Path::new(&norm).extension().is_some()))
        {
            norm
        } else {
            format!("{norm}/**")
        };
        if acdd_core::path_policy::is_valid_scope_glob(&pat) && seen.insert(pat.clone()) {
            scope.push(pat);
        }
    };

    for col in acdd_core::spec::effective_spec_collections(&checkout.spec_collections).values() {
        for raw in col.patterns() {
            push_entry(raw, false);
        }
    }

    if docs_roots.is_empty() {
        push_entry("docs/**", false);
        push_entry("ROADMAP.md", true);
    } else {
        for raw in docs_roots {
            push_entry(raw, true);
        }
        if primary.join("ROADMAP.md").is_file() {
            push_entry("ROADMAP.md", true);
        }
    }

    for dir in &checkout.workflows_dirs {
        push_entry(dir, false);
    }
    push_entry(&format!("{ACDD_DIR}/workflows/**"), false);
    scope
}
