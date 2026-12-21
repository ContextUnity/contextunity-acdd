use super::super::diff_paths::{collect_active_diff_paths, collect_staged_diff_paths};
use super::super::specs_digest::combine_file_hashes;
use super::super::worktree_db::{
    local_adapter_path_for_worktree, resolve_worktree_config, worktree_code_db_candidate,
    WorktreeConfig,
};
use super::super::worktree_scope::{
    collect_scoped_worktree_files, for_each_candidate_file, index_generation,
};
use super::categories::GatedCategories;
use super::common::LintDomainProvider;
use acdd_core::config::{Adapter, ACDD_CONFIG_FILE};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::file_roles::classify_path;
use acdd_core::format::hash::sha256_hex;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::fs::workspace_paths::is_doc_path;
use acdd_core::path_policy::normalize_rel_path;
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};
use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
use acdd_index::db::{lint as db_lint, CodeMapReader};
use acdd_index::languages::{self, dependency_registry::DependencyRegistry};
use acdd_index::pipeline::CodeMapStore;
use acdd_index::scanner::{self, ScanReport};
use acdd_lint::{ArchitectureConfig, LintCategory, LintSeverity};
use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LintCheckParams {
    categories: Option<Vec<LintCategory>>,
    severity: Option<LintSeverity>,
    rules: Option<Vec<String>>,
    target: Option<String>,
}

fn parse_lint_check_params(params: &Value) -> Result<LintCheckParams> {
    if params.is_null() {
        return Ok(LintCheckParams::default());
    }
    serde_json::from_value(params.clone()).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid lint.lint parameters: {err}"),
        )
        .into()
    })
}

fn resolve_lint_scope_paths(req: &DomainCheckReq) -> Option<Vec<String>> {
    if req.admitted_scope.is_empty() {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut paths = Vec::new();
    for entry in req.admitted_scope.iter().chain(&req.changed_paths) {
        let trimmed = entry.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            paths.push(trimmed.to_owned());
        }
    }
    (!paths.is_empty()).then_some(paths)
}

fn hash_file_or_marker(path: &Path, missing_marker: &str) -> String {
    match fs::read(path) {
        Ok(bytes) => sha256_hex(&bytes),
        Err(_) => missing_marker.to_owned(),
    }
}

fn compute_lint_live_digest(
    root: &Path,
    req: &DomainCheckReq,
    worktree_adapter: &Adapter,
    lint: &ArchitectureConfig,
    scoped_paths: Option<&[String]>,
) -> String {
    let mut file_hashes: BTreeMap<String, String> = BTreeMap::new();

    // allow-discard: skip unconfined config path in digest
    if let Ok(cfg_path) = checked_child(&req.worktree, Path::new(ACDD_CONFIG_FILE)) {
        file_hashes.insert(
            format!("__adapter__:{ACDD_CONFIG_FILE}"),
            hash_file_or_marker(&cfg_path, "<missing>"),
        );
    }
    if let Some(explicit) = local_adapter_path_for_worktree(root, &req.worktree, worktree_adapter) {
        file_hashes.insert(
            format!("__adapter_explicit__:{}", explicit.display()),
            hash_file_or_marker(&explicit, "<missing>"),
        );
    }
    // allow-discard: optional digest salt
    if let Ok(arch_digest) = acdd_core::format::hash::sha256_serde_json_hex(lint) {
        file_hashes.insert("__adapter_architecture__".to_owned(), arch_digest);
    }
    let allow_hash = checked_child(&req.worktree, Path::new(acdd_lint::DEFAULT_LINT_ALLOW_PATH))
        .map_or_else(
            |_| "<invalid>".to_owned(),
            |p| hash_file_or_marker(&p, "<missing>"),
        );
    file_hashes.insert("__lint_allow__".to_owned(), allow_hash);
    if !req.deferred_public_seams.is_empty() {
        // allow-discard: optional digest salt
        if let Ok(d) = acdd_core::format::hash::sha256_serde_json_hex(&req.deferred_public_seams) {
            file_hashes.insert("__deferred_public_seams__".to_owned(), d);
        }
    }

    let include_all_sources = scoped_paths.is_none();
    for_each_candidate_file(&req.worktree, &req.path_policy, true, |abs, rel| {
        let role = classify_path(&rel);
        if role.is_doc() {
            if !role.is_archive() {
                file_hashes.insert(rel, hash_file_or_marker(abs, "<missing>"));
            }
        } else if include_all_sources && languages::for_path(Path::new(&rel)).is_some() {
            file_hashes.insert(rel, hash_file_or_marker(abs, "<missing>"));
        }
    });

    if let Some(scope) = scoped_paths {
        hash_scoped_lint_sources(req, scope, &mut file_hashes);
    }

    combine_file_hashes(&file_hashes)
}

fn hash_scoped_lint_sources(
    req: &DomainCheckReq,
    scope: &[String],
    file_hashes: &mut BTreeMap<String, String>,
) {
    for rel in collect_scoped_worktree_files(&req.worktree, scope, &req.path_policy) {
        if is_doc_path(&rel) || languages::for_path(Path::new(&rel)).is_none() {
            continue;
        }
        // allow-discard: skip unconfined source path in digest
        if let Ok(abs) = checked_child(&req.worktree, Path::new(&rel)) {
            file_hashes.insert(rel, hash_file_or_marker(&abs, "<deleted>"));
        }
    }
    for rel in &req.changed_paths {
        let Some(norm) = normalize_rel_path(rel) else {
            continue;
        };
        if is_doc_path(&norm) || languages::for_path(Path::new(&norm)).is_none() {
            continue;
        }
        let hash = checked_child(&req.worktree, Path::new(&norm)) // allow-discard: unconfined path treated as deleted in digest
            .ok()
            .filter(|abs| abs.is_file())
            .map_or_else(
                || "<deleted>".to_owned(),
                |abs| hash_file_or_marker(&abs, "<deleted>"),
            );
        file_hashes.insert(norm, hash);
    }
}

fn rebuild_index(
    store: &CodeMapStore<'_>,
    adapter_path: Option<&Path>,
    cache_dir: Option<&Path>,
) -> Result<()> {
    store.build(adapter_path, cache_dir)?;
    Ok(())
}

/// Ensures `db` reflects the live workspace files and adapter configuration, using delta updates when valid.
pub(crate) fn ensure_fresh_worktree_index(
    worktree: &Path,
    db: &Path,
    adapter: &Adapter,
    adapter_path: Option<&Path>,
    cache_dir: Option<&Path>,
    pre_scan: Option<&ScanReport>,
) -> Result<()> {
    let store = CodeMapStore::new(worktree, db);
    let default_wt_db = acdd_core::config::resolve_code_db_path(worktree, None);
    if db == default_wt_db
        && super::super::worktree_db::try_refresh_linked_overlay(
            worktree,
            db,
            adapter,
            adapter_path,
            cache_dir,
            pre_scan,
            None,
        )?
    {
        return Ok(());
    }
    store.validate_target()?;
    let session = match CodeMapReader::open_locked(db, worktree) {
        Ok(session) => session,
        Err(err) if err.is_rebuild_required() || !db.exists() => {
            return rebuild_index(&store, adapter_path, cache_dir);
        }
        Err(err) => return Err(err.into()),
    };

    let persisted = session.reader().read_policy(worktree)?;
    if persisted.digest != adapter.digest
        || persisted.adapter_path != adapter.adapter_path
        || persisted.linked_workspaces != adapter.linked_workspaces
    {
        drop(session);
        return rebuild_index(&store, adapter_path, cache_dir);
    }

    let previous = session.reader().inventory_snapshot()?;
    let owned_scan;
    let scan = match pre_scan {
        Some(s) => s,
        None => {
            let watched: BTreeSet<String> = previous.iter().map(|e| e.path.clone()).collect();
            owned_scan = scanner::scan_reusing_watching(worktree, adapter, &previous, &watched)?;
            &owned_scan
        }
    };

    let manifests = DependencyRegistry::try_collect_with_paths(
        worktree,
        Some(adapter),
        &scan.dependency_manifests,
    )?;
    let previous_manifest_digest = session.reader().manifest_digest()?;
    if previous_manifest_digest.as_deref() != Some(manifests.digest()) {
        drop(session);
        return rebuild_index(&store, adapter_path, cache_dir);
    }

    let prev_map: BTreeMap<&str, _> = previous.iter().map(|e| (e.path.as_str(), e)).collect();
    let curr_map: BTreeMap<&str, _> = scan.entries.iter().map(|e| (e.path.as_str(), e)).collect();
    let changed: BTreeSet<&str> = prev_map
        .keys()
        .chain(curr_map.keys())
        .filter(|path| match (prev_map.get(**path), curr_map.get(**path)) {
            (Some(old), Some(new)) => {
                old.digest != new.digest || old.language != new.language || old.is_doc != new.is_doc
            }
            _ => true,
        })
        .copied()
        .collect();
    drop(session);

    if changed.is_empty() {
        return Ok(());
    }

    let has_excluded = changed
        .iter()
        .any(|p| !curr_map.contains_key(p) && scan.matched_excluded.contains(*p));
    let exact_unresolved = scanner::exact_paths_exist(
        worktree,
        adapter,
        changed
            .iter()
            .copied()
            .filter(|p| !curr_map.contains_key(p) && !scan.matched_excluded.contains(*p)),
    )?;
    if has_excluded || !exact_unresolved.is_empty() {
        return rebuild_index(&store, adapter_path, cache_dir);
    }

    let modified: Vec<PathBuf> = changed.into_iter().map(PathBuf::from).collect();
    match store.delta(&modified, adapter_path, cache_dir) {
        Ok(()) => Ok(()),
        Err(err) if err.is_source_snapshot_mismatch() => {
            rebuild_index(&store, adapter_path, cache_dir)
        }
        Err(err) => Err(err.into()),
    }
}

impl LintDomainProvider {
    pub(super) fn observe_lint_freshness(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<FreshnessObservation> {
        parse_lint_check_params(params)?;
        let WorktreeConfig {
            adapter: worktree_adapter,
            lint,
        } = resolve_worktree_config(&self.root, &req.worktree, &self.config, &self.lint)?;
        let scoped_paths = resolve_lint_scope_paths(req);
        let (wt_db, primary_db) =
            worktree_code_db_candidate(&self.root, &req.worktree, self.code_db.as_deref());
        let index_gen = if wt_db.is_file() {
            let reader = CodeMapReader::open_raw_confined_readonly(&wt_db)?;
            index_generation(Some(&reader))
        } else if let Some((base_db, overlay_path)) =
            super::super::worktree_db::linked_worktree_overlay_paths(&req.worktree, &primary_db)
        {
            let reader = CodeMapReader::open_with_overlay(&base_db, &overlay_path)?;
            index_generation(Some(&reader))
        } else if primary_db.is_file()
            && acdd_index::db::facade::overlay::linked_worktree_primary(&req.worktree)?.is_some()
        {
            let reader = CodeMapReader::open_raw_confined_readonly(&primary_db)?;
            index_generation(Some(&reader))
        } else {
            "no-index".to_owned()
        };
        let live_digest = compute_lint_live_digest(
            &self.root,
            req,
            &worktree_adapter,
            &lint,
            scoped_paths.as_deref(),
        );
        Ok(FreshnessObservation::Passed {
            index_generation: Some(index_gen.clone()),
            execution_digest_salt: Some(format!(
                "index_generation={index_gen};live_files_digest={live_digest}"
            )),
        })
    }

    pub(super) fn run_lint_check(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        let parsed = parse_lint_check_params(params)?;
        let WorktreeConfig {
            adapter: worktree_adapter,
            lint,
        } = resolve_worktree_config(&self.root, &req.worktree, &self.config, &self.lint)?;
        let gated =
            GatedCategories::resolve(&worktree_adapter.modules, parsed.categories.as_deref())?;
        let local_adapter_path =
            local_adapter_path_for_worktree(&self.root, &req.worktree, &self.config);
        let scoped_paths = resolve_lint_scope_paths(req);
        let live_digest = compute_lint_live_digest(
            &self.root,
            req,
            &worktree_adapter,
            &lint,
            scoped_paths.as_deref(),
        );

        let (wt_db, primary_db) =
            worktree_code_db_candidate(&self.root, &req.worktree, self.code_db.as_deref());
        let default_wt_db = acdd_core::config::resolve_code_db_path(&req.worktree, None);
        let is_linked_default = wt_db == default_wt_db
            && acdd_index::db::facade::overlay::linked_worktree_primary(&req.worktree)?.is_some();
        let pre_scan = if is_linked_default || !wt_db.is_file() {
            let scan = scanner::scan_with_adapter(&req.worktree, &worktree_adapter)?;
            if scan.entries.is_empty() {
                return Ok(DomainCheckOutcome::Passed {
                    summary: "lint.lint: no indexable files in worktree".to_owned(),
                    diagnostics: Vec::new(),
                    execution_digest_salt: Some(format!(
                        "index_generation=no-index;live_files_digest={live_digest}"
                    )),
                });
            }
            Some(scan)
        } else {
            None
        };
        ensure_fresh_worktree_index(
            &req.worktree,
            &wt_db,
            &worktree_adapter,
            local_adapter_path.as_deref(),
            None,
            pre_scan.as_ref(),
        )?;

        let session = if is_linked_default || !wt_db.is_file() {
            if let Some((base_db, overlay_path)) =
                super::super::worktree_db::linked_worktree_overlay_paths(&req.worktree, &primary_db)
            {
                acdd_index::db::LockedCodeMapSession::open_with_overlay(&base_db, &overlay_path)?
            } else if primary_db.is_file() {
                let primary_root =
                    acdd_index::db::facade::overlay::linked_worktree_primary(&req.worktree)?
                        .unwrap_or_else(|| self.root.clone());
                CodeMapReader::open_locked(&primary_db, &primary_root)?
            } else {
                CodeMapReader::open_locked(&wt_db, &req.worktree)?
            }
        } else {
            CodeMapReader::open_locked(&wt_db, &req.worktree)?
        };
        let index_gen = index_generation(Some(session.reader()));
        let page = QueryOptions::resolve(
            &ResponsePolicy::default(),
            Some(100),
            0,
            Some(Detail::Full),
            None,
        )?;
        let target = parsed
            .target
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let rule_ids = parsed.rules.as_deref().filter(|r| !r.is_empty());
        let lint_req = db_lint::LintRequest {
            target,
            paths: scoped_paths.as_deref(),
            categories: gated.categories.as_deref(),
            rule_ids,
            minimum_severity: parsed.severity,
            architecture: Some(&lint),
            workspace_root: Some(&req.worktree),
            page: &page,
        };
        let has_diff = !req.changed_paths.is_empty()
            || req.baseline_ref.is_some()
            || !req.deferred_public_seams.is_empty();
        let diff_ctx = has_diff.then_some(db_lint::LintDiffContext {
            diff_paths: req.changed_paths.as_slice(),
            baseline_ref: req.baseline_ref.as_deref(),
            deferred_public_seams: req.deferred_public_seams.as_slice(),
            ..Default::default()
        });
        let report = session
            .reader()
            .run_lint_with_diff(&lint_req, diff_ctx.as_ref())?;
        let errors = report
            .pointer("/summary/errors")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let warnings = report
            .pointer("/summary/warnings")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let rules_evaluated = report
            .pointer("/summary/rules_evaluated")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let pulse = super::edit_pulse::live_edit_request(
            (&req.worktree, &req.path_policy, req.baseline_ref.as_deref()),
            &req.changed_paths,
            &lint,
            &worktree_adapter,
        );
        let ratchets = ratchet_diagnostics(session.reader(), req, &pulse);
        if errors == 0 {
            let mut xray_diagnostics = ratchets;
            xray_diagnostics.extend(collect_lint_pass_xray_diagnostics(
                session.reader(),
                req,
                &report,
            ));
            if gated.docs_skipped {
                xray_diagnostics.push(
                    "[lint.skipped] category 'docs' skipped: subsystem 'docs' is disabled"
                        .to_owned(),
                );
            }
            return Ok(DomainCheckOutcome::Passed {
                summary: format!(
                    "lint.lint passed ({warnings} warning(s), {rules_evaluated} rule(s) evaluated)"
                ),
                diagnostics: xray_diagnostics,
                execution_digest_salt: Some(format!(
                    "index_generation={index_gen};live_files_digest={live_digest}"
                )),
            });
        }

        let mut diagnostics: Vec<String> = report
            .get("items")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|item| item.get("severity").and_then(Value::as_str) == Some("error"))
                    .map(|item| {
                        let rule_id = item.get("rule_id").and_then(Value::as_str).unwrap_or("");
                        let path = item.get("path").and_then(Value::as_str).unwrap_or("");
                        let line = item
                            .get("line")
                            .and_then(Value::as_u64)
                            .map(|l| format!(":{l}"))
                            .unwrap_or_default();
                        let message = item.get("message").and_then(Value::as_str).unwrap_or("");
                        format!("[{rule_id}] {path}{line}: {message}")
                    })
                    .collect()
            })
            .unwrap_or_default();
        let detail = diagnostics
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ");
        diagnostics.extend(ratchets);
        let summary = if detail.is_empty() {
            format!("lint.lint failed with {errors} error(s) and {warnings} warning(s)")
        } else {
            format!("lint.lint failed with {errors} error(s) and {warnings} warning(s): {detail}")
        };
        Ok(DomainCheckOutcome::Failed {
            summary,
            diagnostics,
        })
    }
}

/// Edit-pulse ratchet advisories of the changed paths, delivered whether lint passes or fails.
fn ratchet_diagnostics(
    reader: &CodeMapReader,
    req: &DomainCheckReq,
    pulse: &db_lint::EditPulseRequest<'_>,
) -> Vec<String> {
    let findings = (!req.changed_paths.is_empty())
        .then(|| acdd_index::db::evaluate_edit_pulse(Some(reader), pulse).ok()) // allow-discard: edit_pulse ratchet hints are best-effort
        .flatten()
        .map(|report| report.findings)
        .unwrap_or_default();
    let is_ratchet = |kind: &str| db_lint::edit_pulse::RatchetKind::parse(kind).is_some();
    (findings.iter().filter(|f| is_ratchet(&f.kind)))
        .take(6)
        .map(|f| {
            format!(
                "[edit_pulse.{}] {}:{} — {}",
                f.kind, f.path, f.line, f.message
            )
        })
        .collect()
}

fn collect_lint_pass_xray_diagnostics(
    reader: &CodeMapReader,
    req: &DomainCheckReq,
    report: &Value,
) -> Vec<String> {
    let mut xray_diagnostics = Vec::new();
    if req.changed_paths.is_empty() {
        return xray_diagnostics;
    }
    // allow-discard: xray cochange hints are best-effort
    if let Ok(siblings) = reader.untouched_cochange_siblings(
        &req.worktree,
        &req.changed_paths,
        Some(&req.path_policy),
        3,
    ) {
        for (changed, sibling, count) in siblings {
            xray_diagnostics.push(format!(
                "[xray.cochange] untouched sibling '{sibling}' relates to '{changed}' ({count} shared commits/callees)"
            ));
        }
    }
    if let Some(hints) = report.get("diff_reuse_hints").and_then(Value::as_array) {
        for hint in hints.iter().filter_map(Value::as_str).take(3) {
            xray_diagnostics.push(hint.to_owned());
        }
    }
    xray_diagnostics
}

/// Resolve changed workspace-relative paths and baseline ref for `acdd lint --staged | --changed | --base <ref>`.
pub(crate) fn resolve_cli_lint_diff(
    worktree: &Path,
    staged: bool,
    changed: bool,
    base: Option<&str>,
) -> Result<Option<(Vec<String>, Option<String>)>> {
    match (staged, changed, base) {
        (false, false, None) => Ok(None),
        (true, false, None) => {
            acdd_core::git::ensure_git_repo(worktree)?;
            let head = acdd_core::git::git_head_oid(worktree)?.map(|_| "HEAD".to_owned());
            let paths = collect_staged_diff_paths(worktree);
            Ok(Some((paths.into_iter().collect(), head)))
        }
        (false, true, None) => {
            acdd_core::git::ensure_git_repo(worktree)?;
            let head = acdd_core::git::git_head_oid(worktree)?.map(|_| "HEAD".to_owned());
            let mut paths = collect_active_diff_paths(worktree, None);
            if head.is_none() {
                paths.extend(collect_staged_diff_paths(worktree));
            }
            Ok(Some((paths.into_iter().collect(), head)))
        }
        (false, false, Some(base_ref)) => {
            acdd_core::git::ensure_git_repo(worktree)?;
            let trimmed = base_ref.trim();
            anyhow::ensure!(
                !trimmed.is_empty() && !trimmed.starts_with('-'),
                "invalid --base ref '{base_ref}'"
            );
            // An unresolvable base scopes to the working-tree changes against `HEAD`; the diff-scoped rules list
            // themselves as skipped with the reason.
            let resolved = acdd_core::git::resolve_git_tree_or_commit(worktree, trimmed).is_ok();
            let paths = collect_active_diff_paths(worktree, resolved.then_some(trimmed));
            Ok(Some((
                paths.into_iter().collect(),
                Some(trimmed.to_owned()),
            )))
        }
        _ => anyhow::bail!("--staged, --changed, and --base are mutually exclusive"),
    }
}

/// Atomically persist an operator-regenerated `.acdd/lint/allow.yaml` baseline file.
pub(crate) fn write_lint_allow_file(
    root: &Path,
    rel_path: &Path,
    allow_obj: &acdd_lint::LintAllowFile,
) -> Result<()> {
    acdd_core::fs::atomic::atomic_write(
        &root.join(rel_path),
        allow_obj.to_yaml()?.as_bytes(),
        false,
    )?;
    Ok(())
}
