//! Parameterized `code.diff_bounds` check enforcing changed-line and new-file limits between two trees.

use acdd_core::contracts::schema::SchemaDef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::normalize_rel_path;
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};
use acdd_state::usecases::submit::{git_diff_z, parse_numstat};
use anyhow::Result;
use serde_json::Value;

struct DiffBoundsParams<'a> {
    against_gate: &'a str,
    max_changed_lines: i64,
    allow_new_files: bool,
}

impl<'a> DiffBoundsParams<'a> {
    fn parse(params: &'a Value) -> Result<Self> {
        let against_gate = params
            .get("against_gate")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "code.diff_bounds requires non-empty string 'against_gate'",
                )
            })?;
        let max_changed_lines = params
            .get("max_changed_lines")
            .and_then(Value::as_i64)
            .filter(|&n| n >= 0)
            .ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "code.diff_bounds requires non-negative integer 'max_changed_lines'",
                )
            })?;
        let allow_new_files = params
            .get("allow_new_files")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(Self {
            against_gate,
            max_changed_lines,
            allow_new_files,
        })
    }

    fn salt(&self, base: &str, cand: &str) -> String {
        format!(
            "against={};base={base};candidate={cand};max={};allow_new={}",
            self.against_gate, self.max_changed_lines, self.allow_new_files
        )
    }
}

pub(super) fn diff_bounds_schema() -> SchemaDef {
    let mut schema = SchemaDef::object();
    schema
        .properties
        .insert("against_gate".to_owned(), SchemaDef::string());
    schema.properties.insert(
        "max_changed_lines".to_owned(),
        SchemaDef::of_type("integer"),
    );
    schema
        .properties
        .insert("allow_new_files".to_owned(), SchemaDef::of_type("boolean"));
    schema.required = vec!["against_gate".to_owned(), "max_changed_lines".to_owned()];
    schema
}

fn is_zero_tree(oid: &str) -> bool {
    oid.chars().all(|c| c == '0')
}

fn resolve_trees<'a>(
    params: &DiffBoundsParams<'_>,
    req: &'a DomainCheckReq,
) -> std::result::Result<(&'a str, &'a str), String> {
    let base = req
        .gate_trees
        .get(params.against_gate)
        .map(|t| t.as_str())
        .filter(|t| !is_zero_tree(t))
        .ok_or_else(|| {
            format!(
                "code.diff_bounds failed: sibling gate '{}' has no non-zero accepted/claim tree",
                params.against_gate
            )
        })?;
    let cand = req
        .candidate_tree
        .as_ref()
        .map(|t| t.as_str())
        .filter(|t| !is_zero_tree(t))
        .ok_or_else(|| "code.diff_bounds failed: candidate_tree is missing or zero".to_owned())?;
    Ok((base, cand))
}

fn collect_added_files(raw_name_status: &[u8], req: &DomainCheckReq) -> Vec<String> {
    let mut added = Vec::new();
    let mut iter = raw_name_status.split(|&b| b == 0).filter(|s| !s.is_empty());
    while let (Some(status), Some(path_bytes)) = (iter.next(), iter.next()) {
        if status == b"A" {
            if let Some(rel) = normalize_rel_path(&String::from_utf8_lossy(path_bytes)) {
                if req.path_policy.is_candidate_included(&rel) {
                    added.push(rel);
                }
            }
        }
    }
    added
}

fn collect_binary_files(raw_numstat: &[u8], req: &DomainCheckReq) -> Vec<String> {
    raw_numstat
        .split(|&b| b == 0)
        .filter_map(|rec| {
            let mut p = rec.splitn(3, |&b| b == b'\t');
            let (a, d, pb) = (p.next()?, p.next()?, p.next()?);
            if a != b"-" && d != b"-" {
                return None;
            }
            let rel = normalize_rel_path(&String::from_utf8_lossy(pb))?;
            req.path_policy.is_candidate_included(&rel).then_some(rel)
        })
        .collect()
}

pub(super) fn run_diff_bounds_check(
    params: &Value,
    req: &DomainCheckReq,
) -> Result<DomainCheckOutcome> {
    let parsed = DiffBoundsParams::parse(params)?;
    let (base, cand) = match resolve_trees(&parsed, req) {
        Ok(pair) => pair,
        Err(summary) => {
            return Ok(DomainCheckOutcome::Failed {
                summary,
                diagnostics: Vec::new(),
            });
        }
    };
    let raw_numstat = git_diff_z(&req.worktree, "--numstat", base, cand, None)?;
    let changed_lines: i64 = parse_numstat(&raw_numstat)
        .filter(|&(_, _, pb)| {
            normalize_rel_path(&String::from_utf8_lossy(pb))
                .is_some_and(|rel| req.path_policy.is_candidate_included(&rel))
        })
        .map(|(add, del, _)| add + del)
        .sum();

    let mut violations = Vec::new();
    let binary_files = collect_binary_files(&raw_numstat, req);
    if !binary_files.is_empty() {
        violations.push(format!(
            "binary files disallowed against '{}': {}",
            parsed.against_gate,
            binary_files.join(", ")
        ));
    }
    if changed_lines > parsed.max_changed_lines {
        violations.push(format!(
            "changed lines ({changed_lines}) exceed max_changed_lines ({}) against '{}'",
            parsed.max_changed_lines, parsed.against_gate
        ));
    }
    if !parsed.allow_new_files {
        let raw_status = git_diff_z(&req.worktree, "--name-status", base, cand, None)?;
        let added = collect_added_files(&raw_status, req);
        if !added.is_empty() {
            violations.push(format!(
                "new files disallowed against '{}': {}",
                parsed.against_gate,
                added.join(", ")
            ));
        }
    }
    if !violations.is_empty() {
        return Ok(DomainCheckOutcome::Failed {
            summary: format!("code.diff_bounds failed: {}", violations.join("; ")),
            diagnostics: violations,
        });
    }
    Ok(DomainCheckOutcome::Passed {
        summary: format!(
            "code.diff_bounds passed: {changed_lines}/{} changed lines against '{}'",
            parsed.max_changed_lines, parsed.against_gate
        ),
        diagnostics: Vec::new(),
        execution_digest_salt: Some(parsed.salt(base, cand)),
    })
}

pub(super) fn observe_diff_bounds_freshness(
    params: &Value,
    req: &DomainCheckReq,
) -> Result<FreshnessObservation> {
    let parsed = DiffBoundsParams::parse(params)?;
    match resolve_trees(&parsed, req) {
        Ok((base, cand)) => Ok(FreshnessObservation::Passed {
            index_generation: None,
            execution_digest_salt: Some(parsed.salt(base, cand)),
        }),
        Err(summary) => Ok(FreshnessObservation::Failed { summary }),
    }
}
