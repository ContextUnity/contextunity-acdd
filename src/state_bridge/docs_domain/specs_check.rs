//! `docs.specs` check parameter parsing, schema, and required-spec validation.

use super::super::specs_digest::{collect_spec_selectors, is_active_collection_spec_rel};
use acdd_core::config::SpecConfig;
use acdd_core::contracts::schema::SchemaDef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::normalize_rel_path;
use acdd_core::ports::DomainCheckReq;
use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DocsSpecsParams {
    #[serde(default)]
    pub(super) spec: Option<String>,
    #[serde(default)]
    pub(super) specs: Option<Vec<String>>,
    #[serde(default)]
    pub(super) required: bool,
}

pub(super) fn docs_specs_input_schema() -> SchemaDef {
    SchemaDef::closed_object([
        ("spec", SchemaDef::non_empty_string()),
        ("specs", SchemaDef::non_empty_array(SchemaDef::string())),
        ("required", SchemaDef::of_type("boolean")),
    ])
}

pub(super) fn parse_docs_specs_params(params: &Value) -> Result<DocsSpecsParams> {
    if params.is_null() {
        return Ok(DocsSpecsParams::default());
    }
    serde_json::from_value(params.clone()).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid docs.specs check parameters: {err}"),
        )
        .into()
    })
}

pub(super) fn resolve_target_spec_collections<'a>(
    params: &DocsSpecsParams,
    effective_cols: &'a BTreeMap<String, SpecConfig>,
) -> Result<Vec<(&'a String, &'a SpecConfig)>> {
    let selectors = collect_spec_selectors(&params.spec, &params.specs);
    if selectors.is_empty() {
        return Ok(effective_cols.iter().collect());
    }
    let mut resolved = Vec::new();
    let mut seen = BTreeSet::new();
    for sel in selectors {
        let matches = acdd_core::spec::matching_spec_collections(effective_cols, sel);
        if matches.is_empty() {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("docs.specs references unknown spec type or collection '{sel}'"),
            )
            .into());
        }
        for (col_key, col_cfg) in matches {
            if seen.insert(col_key.as_str()) {
                resolved.push((col_key, col_cfg));
            }
        }
    }
    Ok(resolved)
}

pub(super) fn check_required_specs(
    worktree: &Path,
    req: &DomainCheckReq,
    target_cols: &[(&String, &SpecConfig)],
    effective_cols: &BTreeMap<String, SpecConfig>,
) -> Option<String> {
    let labels: Vec<&str> = target_cols.iter().map(|(k, _)| k.as_str()).collect();
    let mut parse_errors = Vec::new();
    let mut changed_matches = false;
    for p in &req.changed_paths {
        let Some(norm) = normalize_rel_path(p) else {
            continue;
        };
        if !req.admitted_scope.is_empty()
            && !req
                .path_policy
                .is_scope_admitted(&norm, &req.admitted_scope)
        {
            continue;
        }
        if !effective_cols
            .values()
            .any(|cfg| is_active_collection_spec_rel(&norm, cfg))
        {
            continue;
        }
        let content =
            match acdd_core::fs::confined_io::read_confined_utf8(worktree, Path::new(&norm)) {
                Ok(c) => c,
                Err(err) => {
                    parse_errors.push(format!("{norm}: {err}"));
                    continue;
                }
            };
        let owning_col_key = acdd_core::spec::match_spec_collection(effective_cols, &norm);
        let owning_col = owning_col_key
            .as_deref()
            .and_then(|k| effective_cols.get(k).map(|cfg| (k, cfg)));
        let doc_spec = match acdd_core::spec::parse_spec_with_collections(
            &content,
            owning_col,
            effective_cols,
        ) {
            Ok(d) => d.spec,
            Err(err) => {
                parse_errors.push(format!("{norm}: {err}"));
                continue;
            }
        };
        if target_cols.iter().any(|(k, _)| {
            acdd_core::spec::schema::spec_matches_selector(
                doc_spec.as_deref(),
                owning_col_key.as_deref(),
                k.as_str(),
                effective_cols,
            )
        }) {
            changed_matches = true;
        }
    }
    if !parse_errors.is_empty() {
        return Some(format!(
            "docs.specs (required: true) failed to parse changed spec file(s): {}",
            parse_errors.join("; ")
        ));
    }
    if !changed_matches {
        return Some(format!(
            "docs.specs (required: true) found no changed active spec file in candidate matching [{}]",
            labels.join(", ")
        ));
    }
    None
}
