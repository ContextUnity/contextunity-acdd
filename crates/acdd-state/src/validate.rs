//! Single canonical workspace, specification, profile, and dependency validator.
//!
//! Owned by `acdd-state` so `acdd validate`, `acdd start`, `acdd draft`, `acdd sync`,
//! `StateQuery::Validate`, and `docs check` share structural, profile, and state-backed checks.

use crate::machine::gate::membrane::{validate_tasks_against_profile, ScopeValidationIssue};
use crate::store::traits::StateReader;
use crate::usecases::config::StateEngineConfig;
use crate::usecases::deps::try_resolve_effective_state_db;
use crate::usecases::dto::{ValidateDiagnostic, ValidateResp};
use crate::usecases::lifecycle::{effective_modules_for_profile, validate_profile_fail_closed};
use crate::usecases::overlay::{validate_spec_dependencies, StateRuntimeOverlay};
use crate::workflow::{
    collect_workflow_glob_warnings, resolve_optional_workflow_ref_with_dirs,
    resolve_workflow_from_str_with_dirs, resolve_workflow_ref_with_dirs, validate_workflow,
    ResolvedWorkflow, WorkflowValidationOptions,
};
use acdd_core::config::{validate_external_spec_yaml, Adapter, ACDD_CONFIG_FILE, ACDD_DIR};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::path_policy::is_valid_scope_glob;
use acdd_core::ports::{is_rel_under_dirs, CompositeDomainProvider, ConfigScope, ConfigValidation};
use acdd_core::spec::discovery::collections::match_spec_collection;
use acdd_core::spec::discovery::confined::read_confined_utf8;
use acdd_core::spec::overlay::{DepRuntimeLookup, NoopRuntimeOverlay};
use acdd_core::spec::validate::{
    build_resp, fail, fail_state_err, load_strict_adapter, pass, scan_collection_specs,
    validate_spec_static_checks, ScannedSpec, SpecCheckCtx,
};
use acdd_core::spec::{parse_spec_with_collections, SpecDocument, SpecStatus};
use acdd_core::subsystems::SubsystemId;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn resolve_validation_state_db(
    root: &Path,
    explicit_config: Option<&Path>,
) -> Result<Option<PathBuf>, AcddError> {
    if explicit_config.is_some() {
        return Ok(None);
    }
    match try_resolve_effective_state_db(root, None) {
        Ok(path) => Ok(Some(path)),
        Err(err) if err.code == ErrorCode::WorkflowSchemaInvalid => {
            let root_canon = acdd_core::fs::workspace_paths::canonical_root(root) // allow-discard: fall back to raw root path
                .unwrap_or_else(|_| root.to_path_buf());
            let primary = acdd_core::git::primary_worktree_root(&root_canon)
                .unwrap_or_else(|| root_canon.clone());
            if primary != root_canon {
                Ok(None)
            } else {
                Err(err)
            }
        }
        Err(err) => Err(err),
    }
}

/// Validate all specs, workflows, `acdd.yaml`, and active constraints across a workspace root.
pub fn validate_workspace(
    root: &Path,
    explicit_config: Option<&Path>,
    explicit_profile: Option<&str>,
    providers: &CompositeDomainProvider,
) -> Result<ValidateResp, AcddError> {
    let mut diagnostics = Vec::new();
    let mut warnings = Vec::new();

    let adapter = match load_strict_adapter(root, explicit_config) {
        Ok(adapter) => adapter,
        Err(diag) => {
            diagnostics.push(diag);
            return Ok(build_resp("workspace", diagnostics, warnings, 0));
        }
    };

    let has_config = explicit_config.is_some() || root.join(ACDD_CONFIG_FILE).is_file();
    if has_config {
        let config_path_label = explicit_config
            .and_then(|p| p.strip_prefix(root).ok().or(Some(p)))
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| ACDD_CONFIG_FILE.to_owned());
        diagnostics.push(pass(
            &config_path_label,
            "CONFIG_VALID",
            format!(
                "validated {ACDD_CONFIG_FILE} ({} spec collections, {} linked workspaces)",
                adapter.specs.len(),
                adapter.linked_workspaces.len()
            ),
        ));
    }

    let require_bound = adapter.modules.is_enabled(SubsystemId::State.as_str());
    let workflow_rel = format!("{ACDD_DIR}/workflows/default.yaml");
    let has_workspace_workflow = root.join(&workflow_rel).is_file();
    let profile_diag_path = if let Some(explicit) = explicit_profile {
        explicit.to_owned()
    } else if has_workspace_workflow {
        workflow_rel
    } else {
        "embedded:code".to_owned()
    };

    let effective_specs = acdd_core::spec::effective_spec_collections(&adapter.specs);
    let active_profile = if require_bound || has_workspace_workflow || explicit_profile.is_some() {
        match resolve_optional_workflow_ref_with_dirs(
            explicit_profile,
            Some(root),
            Some(&adapter.modules),
            Some(&adapter.workflows_dirs),
        ) {
            Ok(resolved) => {
                let opts = WorkflowValidationOptions {
                    domain_providers: Some(providers),
                    acdd_modules: Some(&adapter.modules),
                    spec_collections: Some(&effective_specs),
                    require_bound_commands: require_bound,
                };
                match validate_workflow(&resolved, &opts) {
                    Ok(()) => {
                        collect_workflow_glob_warnings(
                            root,
                            &profile_diag_path,
                            &resolved,
                            &effective_specs,
                            &mut warnings,
                        );
                        diagnostics.push(pass(
                            &profile_diag_path,
                            "WORKFLOW_VALID",
                            format!(
                                "validated {} gates and {} commands",
                                resolved.gates.len(),
                                resolved.commands.len()
                            ),
                        ));
                        Some(resolved)
                    }
                    Err(err) => {
                        diagnostics.push(fail_state_err(&profile_diag_path, &err, 1, 1));
                        None
                    }
                }
            }
            Err(err) => {
                diagnostics.push(fail_state_err(&profile_diag_path, &err, 1, 1));
                None
            }
        }
    } else {
        None
    };

    let noop = NoopRuntimeOverlay;
    let state_overlay;
    let overlay: &dyn DepRuntimeLookup = if require_bound {
        let state_db_override = resolve_validation_state_db(root, explicit_config)?;
        state_overlay =
            StateRuntimeOverlay::for_validation(root, &adapter, None, state_db_override.as_deref());
        &state_overlay
    } else {
        &noop
    };
    let (scanned_specs, scan_failed_count) =
        scan_collection_specs(root, &adapter, &mut diagnostics);
    let active_docs: Vec<SpecDocument> = scanned_specs.iter().map(|s| s.doc.clone()).collect();
    let docs_count = scanned_specs.len() + scan_failed_count;

    let ctx = SpecCheckCtx {
        root,
        adapter: &adapter,
        overlay,
        active_docs: &active_docs,
    };
    let mut scope_globs = ScopeGlobs::new();
    for entry in &scanned_specs {
        validate_parsed_spec(
            &ctx,
            providers,
            active_profile.as_ref(),
            entry,
            &mut scope_globs,
            &mut diagnostics,
            &mut warnings,
        );
    }
    warn_unmatched_scope_globs(root, &scope_globs, &mut warnings);

    absorb_config_validation(
        providers
            .validate_config(&ConfigScope::Workspace)
            .unwrap_or_default(),
        &mut diagnostics,
        &mut warnings,
    );
    Ok(build_resp("workspace", diagnostics, warnings, docs_count))
}

/// Validate a single specification Markdown, profile YAML, or `acdd.yaml` document within a workspace root.
pub fn validate_document(
    root: &Path,
    relative: &Path,
    explicit_config: Option<&Path>,
    explicit_profile: Option<&str>,
    providers: &CompositeDomainProvider,
) -> Result<ValidateResp, AcddError> {
    let mut diagnostics = Vec::new();
    let mut warnings = Vec::new();

    let Some(raw_rel) = relative.to_str() else {
        diagnostics.push(fail(
            "VALIDATION_PATH_INVALID",
            "<path>",
            1,
            1,
            "validation path must be valid UTF-8".to_owned(),
        ));
        return Ok(build_resp("document:<invalid>", diagnostics, warnings, 1));
    };
    let rel_norm = raw_rel.replace('\\', "/");
    let rel_display = rel_norm.strip_prefix("./").unwrap_or(&rel_norm).to_owned();
    let scope_label = format!("document:{rel_display}");

    let abs_path = match checked_child(root, Path::new(&rel_display)) {
        Ok(p) => p,
        Err(err) => {
            diagnostics.push(fail(
                "VALIDATION_PATH_INVALID",
                &rel_display,
                1,
                1,
                format!("path confinement check failed: {err}"),
            ));
            return Ok(build_resp(&scope_label, diagnostics, warnings, 1));
        }
    };

    let file_name = abs_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if file_name == ACDD_CONFIG_FILE {
        match load_strict_adapter(root, Some(&abs_path)) {
            Ok(loaded) => diagnostics.push(pass(
                &rel_display,
                "CONFIG_VALID",
                format!(
                    "validated {ACDD_CONFIG_FILE} ({} spec collections, {} linked workspaces)",
                    loaded.specs.len(),
                    loaded.linked_workspaces.len()
                ),
            )),
            Err(diag) => diagnostics.push(diag),
        }
        return Ok(build_resp(&scope_label, diagnostics, warnings, 1));
    }

    let content = match read_confined_utf8(root, &rel_display) {
        Ok(c) => c,
        Err(err) => {
            diagnostics.push(fail(
                "VALIDATION_IO",
                &rel_display,
                1,
                1,
                format!("unable to read validation input: {err}"),
            ));
            return Ok(build_resp(&scope_label, diagnostics, warnings, 1));
        }
    };

    let workflow_rel = format!("{ACDD_DIR}/workflows/default.yaml");
    let is_yaml = matches!(
        abs_path.extension().and_then(|s| s.to_str()),
        Some("yaml" | "yml")
    );
    if is_yaml {
        let owned = providers.validate_config(&ConfigScope::File {
            rel_path: &rel_display,
            content: &content,
        });
        if let Some(owned) = owned {
            absorb_config_validation(owned, &mut diagnostics, &mut warnings);
            return Ok(build_resp(&scope_label, diagnostics, warnings, 1));
        }
    }
    // Provider-owned files are validated before the strict adapter load so their own findings
    // (path, code, text) are never pre-empted by an acdd.yaml-attributed load failure.
    let adapter = match load_strict_adapter(root, explicit_config) {
        Ok(adapter) => adapter,
        Err(diag) => {
            diagnostics.push(diag);
            return Ok(build_resp(&scope_label, diagnostics, warnings, 1));
        }
    };
    if is_yaml && try_validate_spec_yaml(&rel_display, &content, &adapter, &mut diagnostics) {
        return Ok(build_resp(&scope_label, diagnostics, warnings, 1));
    }
    match path_kind(&abs_path) {
        Some(DocumentKind::Profile) => {
            let require_bound = adapter.modules.is_enabled(SubsystemId::State.as_str())
                && (rel_display == workflow_rel || explicit_profile.is_some());
            validate_profile_doc(
                root,
                (&rel_display, &content),
                &adapter,
                providers,
                require_bound,
                &mut diagnostics,
                &mut warnings,
            );
        }
        Some(DocumentKind::Spec) => {
            validate_single_spec_doc(
                root,
                (&rel_display, &content, &workflow_rel),
                (explicit_config, explicit_profile),
                &adapter,
                providers,
                &mut diagnostics,
                &mut warnings,
            )?;
        }
        None => diagnostics.push(fail(
            "VALIDATION_KIND_UNSUPPORTED",
            &rel_display,
            1,
            1,
            "expected a .md, .yaml, .yml, .yaml.example, or .yml.example document".to_owned(),
        )),
    }

    Ok(build_resp(&scope_label, diagnostics, warnings, 1))
}

/// Append provider-owned configuration findings to the validation outputs.
fn absorb_config_validation(
    found: ConfigValidation,
    diagnostics: &mut Vec<ValidateDiagnostic>,
    warnings: &mut Vec<Value>,
) {
    diagnostics.extend(found.diagnostics.into_iter().map(|d| {
        if d.passed {
            pass(&d.path, &d.code, d.message)
        } else {
            fail(&d.code, &d.path, 1, 1, d.message)
        }
    }));
    warnings.extend(found.warnings);
}

fn try_validate_spec_yaml(
    rel_display: &str,
    content: &str,
    adapter: &Adapter,
    diagnostics: &mut Vec<ValidateDiagnostic>,
) -> bool {
    if !is_rel_under_dirs(rel_display, &adapter.specs_dirs) {
        return false;
    }
    diagnostics.push(match validate_external_spec_yaml(rel_display, content) {
        Ok(()) => pass(
            rel_display,
            "SPEC_SCHEMA_VALID",
            format!("validated spec schema in {rel_display}"),
        ),
        Err(err) => fail_state_err(rel_display, &err, 1, 1),
    });
    true
}

fn validate_single_spec_doc(
    root: &Path,
    (rel_display, content, workflow_rel): (&str, &str, &str),
    (explicit_config, explicit_profile): (Option<&Path>, Option<&str>),
    adapter: &Adapter,
    providers: &CompositeDomainProvider,
    diagnostics: &mut Vec<ValidateDiagnostic>,
    warnings: &mut Vec<Value>,
) -> Result<(), AcddError> {
    let owning_col = match_spec_collection(&adapter.specs, rel_display).and_then(|name| {
        adapter
            .specs
            .get_key_value(&name)
            .map(|(k, v)| (k.as_str(), v))
    });
    let doc = match parse_spec_with_collections(content, owning_col, &adapter.specs) {
        Ok(doc) => doc,
        Err(err) => {
            diagnostics.push(fail_state_err(rel_display, &err, 1, 1));
            return Ok(());
        }
    };
    let state_enabled = adapter.modules.is_enabled(SubsystemId::State.as_str());
    let has_workspace_profile = root.join(workflow_rel).is_file();
    let profile_diag_path = explicit_profile.unwrap_or(if has_workspace_profile {
        workflow_rel
    } else {
        "embedded:code"
    });
    let active_profile = if state_enabled || has_workspace_profile || explicit_profile.is_some() {
        resolve_optional_workflow_ref_with_dirs(
            explicit_profile,
            Some(root),
            Some(&adapter.modules),
            Some(&adapter.workflows_dirs),
        )
        .map_err(|err| diagnostics.push(fail_state_err(profile_diag_path, &err, 1, 1)))
        .ok()
    } else {
        None
    };
    let mut sink = Vec::new();
    let (scanned_specs, _) = scan_collection_specs(root, adapter, &mut sink);
    let active_docs = active_docs_with(scanned_specs, rel_display, &doc);
    let noop = NoopRuntimeOverlay;
    let state_overlay;
    let overlay: &dyn DepRuntimeLookup = if state_enabled {
        let state_db_override = resolve_validation_state_db(root, explicit_config)?;
        state_overlay =
            StateRuntimeOverlay::for_validation(root, adapter, None, state_db_override.as_deref());
        &state_overlay
    } else {
        &noop
    };
    let ctx = SpecCheckCtx {
        root,
        adapter,
        overlay,
        active_docs: &active_docs,
    };
    let entry = ScannedSpec {
        rel_path: rel_display.to_owned(),
        col: owning_col.map(|(_, v)| v.clone()),
        doc,
    };
    let mut scope_globs = ScopeGlobs::new();
    validate_parsed_spec(
        &ctx,
        providers,
        active_profile.as_ref(),
        &entry,
        &mut scope_globs,
        diagnostics,
        warnings,
    );
    warn_unmatched_scope_globs(root, &scope_globs, warnings);
    Ok(())
}

/// Fail-closed gate validation invoked by `acdd start` and `acdd sync` before run mutation.
pub fn validate_spec_for_run(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    provider: &CompositeDomainProvider,
    doc: &SpecDocument,
    profile: &ResolvedWorkflow,
) -> Result<(), AcddError> {
    if matches!(doc.status, SpecStatus::Completed | SpecStatus::Cancelled) {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "cannot start or sync spec '{}' with terminal status '{:?}'",
                doc.id, doc.status
            ),
        ));
    }

    validate_profile_fail_closed(config, profile, provider, true)?;

    let source = &config.worktree;
    let adapter = Adapter {
        specs: acdd_core::spec::effective_spec_collections(&config.spec_collections),
        workflows_dirs: config.workflows_dirs.clone(),
        modules: config.modules.clone(),
        linked_workspaces: config
            .linked_workspaces
            .iter()
            .map(|(name, path)| acdd_core::config::LinkedWorkspace {
                name: name.clone(),
                path: path.clone(),
                roots: Vec::new(),
                ignored_names: Default::default(),
                lint: false,
            })
            .collect(),
        ..Adapter::default()
    };

    let mut sink = Vec::new();
    let (scanned_specs, _) = scan_collection_specs(source, &adapter, &mut sink);
    let mut active_docs: Vec<SpecDocument> = scanned_specs.into_iter().map(|s| s.doc).collect();
    if !active_docs.iter().any(|d| d.id == doc.id) {
        active_docs.push(doc.clone());
    }

    let dep_issues = validate_spec_dependencies(
        source,
        &adapter,
        Some(reader),
        Some(&config.resolved_state_db_path().0),
        doc,
        &active_docs,
    );
    if let Some(first) = dep_issues.into_iter().next() {
        return Err(AcddError::new(first.code, first.message).with_diag_code(first.diag_code));
    }

    crate::usecases::deps::verify_run_level_depends_on(config, reader, doc)?;

    validate_tasks_against_profile(doc, profile)?;
    Ok(())
}

#[derive(Clone, Copy)]
enum DocumentKind {
    Spec,
    Profile,
}

/// Active spec documents with `doc` substituted for (or appended to) the scanned entry at `rel_path`.
fn active_docs_with(
    scanned: Vec<ScannedSpec>,
    rel_path: &str,
    doc: &SpecDocument,
) -> Vec<SpecDocument> {
    let replaces = scanned.iter().any(|e| e.rel_path == rel_path);
    let mut docs: Vec<SpecDocument> = scanned
        .into_iter()
        .map(|s| {
            if s.rel_path == rel_path {
                doc.clone()
            } else {
                s.doc
            }
        })
        .collect();
    if !replaces {
        docs.push(doc.clone());
    }
    docs
}

fn path_kind(path: &Path) -> Option<DocumentKind> {
    let name = path.file_name()?.to_str()?;
    if name.ends_with(".yaml.example") || name.ends_with(".yml.example") {
        return Some(DocumentKind::Profile);
    }
    match path.extension()?.to_str()? {
        "md" => Some(DocumentKind::Spec),
        "yaml" | "yml" => Some(DocumentKind::Profile),
        _ => None,
    }
}

fn validate_profile_doc(
    root: &Path,
    (path, content): (&str, &str),
    adapter: &Adapter,
    providers: &CompositeDomainProvider,
    require_bound_commands: bool,
    diagnostics: &mut Vec<ValidateDiagnostic>,
    warnings: &mut Vec<Value>,
) {
    let profile_id = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("workflow");
    let resolved = match resolve_workflow_from_str_with_dirs(
        content,
        profile_id,
        Some(path),
        Some(root),
        Some(&adapter.modules),
        Some(&adapter.workflows_dirs),
    ) {
        Ok(resolved) => resolved,
        Err(err) => {
            diagnostics.push(fail_state_err(path, &err, 1, 1));
            return;
        }
    };
    let effective_specs = acdd_core::spec::effective_spec_collections(&adapter.specs);
    let opts = WorkflowValidationOptions {
        domain_providers: Some(providers),
        acdd_modules: Some(&adapter.modules),
        spec_collections: Some(&effective_specs),
        require_bound_commands,
    };
    match validate_workflow(&resolved, &opts) {
        Ok(()) => {
            collect_workflow_glob_warnings(root, path, &resolved, &effective_specs, warnings);
            diagnostics.push(pass(
                path,
                "WORKFLOW_VALID",
                format!(
                    "validated {} gates and {} registered commands",
                    resolved.gates.len(),
                    resolved.commands.len()
                ),
            ));
        }
        Err(err) => diagnostics.push(fail_state_err(path, &err, 1, 1)),
    }
}

fn validate_parsed_spec(
    ctx: &SpecCheckCtx<'_>,
    providers: &CompositeDomainProvider,
    workspace_profile: Option<&ResolvedWorkflow>,
    entry: &ScannedSpec,
    scope_globs: &mut ScopeGlobs,
    diagnostics: &mut Vec<ValidateDiagnostic>,
    warnings: &mut Vec<Value>,
) {
    let (spec, rel_path) = (&entry.doc, entry.rel_path.as_str());
    let effective_profile_ref = spec
        .workflow
        .as_deref()
        .or_else(|| entry.col.as_ref().and_then(|c| c.workflow.as_deref()));

    let mut doc_failed = false;
    let resolved_owned;
    let effective_profile = if let Some(pref) = effective_profile_ref {
        match resolve_workflow_ref_with_dirs(
            pref,
            Some(ctx.root),
            Some(&ctx.adapter.modules),
            Some(&ctx.adapter.workflows_dirs),
        ) {
            Ok(p) => {
                let effective_mods =
                    effective_modules_for_profile(&ctx.adapter.modules, &p.modules);
                let effective_specs =
                    acdd_core::spec::effective_spec_collections(&ctx.adapter.specs);
                let opts = WorkflowValidationOptions {
                    domain_providers: Some(providers),
                    acdd_modules: Some(&effective_mods),
                    spec_collections: Some(&effective_specs),
                    require_bound_commands: effective_mods.is_enabled(SubsystemId::State.as_str()),
                };
                if let Err(err) = validate_workflow(&p, &opts) {
                    diagnostics.push(fail_state_err(rel_path, &err, 1, 1));
                    doc_failed = true;
                }
                resolved_owned = p;
                Some(&resolved_owned)
            }
            Err(err) => {
                diagnostics.push(fail_state_err(rel_path, &err, 1, 1));
                doc_failed = true;
                workspace_profile
            }
        }
    } else {
        workspace_profile
    };

    doc_failed |= validate_spec_static_checks(
        ctx,
        entry.col.as_ref(),
        rel_path,
        spec,
        effective_profile.is_none(),
        diagnostics,
        warnings,
    );

    if let Some(profile) = effective_profile {
        if let Err(err) = validate_tasks_against_profile(spec, profile) {
            diagnostics.push(fail_state_err(rel_path, &err, 1, 1));
            doc_failed = true;
        }
    }

    collect_task_scope_warnings(ctx.root, rel_path, spec, scope_globs, warnings);

    if !doc_failed {
        diagnostics.push(pass(
            rel_path,
            "SPEC_VALID",
            format!("validated spec '{}' ({} tasks)", spec.id, spec.tasks.len()),
        ));
    }
}

/// Task scope globs with an existing literal prefix, mapped to their `(spec path, task)` users so
/// one workspace walk answers them all.
type ScopeGlobs = BTreeMap<String, Vec<(String, String)>>;

/// Warn for every collected scope glob that matches no workspace file, reusing the workflow
/// `paths.<name>` empty-glob walk.
fn warn_unmatched_scope_globs(root: &Path, globs: &ScopeGlobs, warnings: &mut Vec<Value>) {
    if globs.is_empty() {
        return;
    }
    let probe = ResolvedWorkflow {
        paths: globs
            .keys()
            .map(|pat| (pat.clone(), vec![pat.clone()]))
            .collect(),
        ..ResolvedWorkflow::default()
    };
    let mut unmatched = Vec::new();
    collect_workflow_glob_warnings(root, "", &probe, &BTreeMap::new(), &mut unmatched);
    for pat in unmatched
        .iter()
        .filter_map(|w| w["lens"].as_str()?.strip_prefix("paths."))
    {
        for (rel_path, task_ref) in globs.get(pat).into_iter().flatten() {
            warnings.push(ScopeValidationIssue::UnmatchedGlob.warning(
                rel_path,
                task_ref,
                pat,
                "glob matches no files",
            ));
        }
    }
}

/// Warn about task scope entries whose literal directory prefix is absent or that leave the spec
/// `owners`, and queue the remaining globs for [`warn_unmatched_scope_globs`].
fn collect_task_scope_warnings(
    root: &Path,
    rel_path: &str,
    spec: &SpecDocument,
    globs: &mut ScopeGlobs,
    warnings: &mut Vec<Value>,
) {
    let policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    let is_glob = |s: &str| s.contains(['*', '?', '[', '{']);
    for task in &spec.tasks {
        let scopes = task
            .scope
            .iter()
            .chain(task.extended_scope.iter().map(|e| &e.path));
        for pat in scopes.filter(|p| is_valid_scope_glob(p)) {
            let prefix = pat
                .split('/')
                .take_while(|s| !is_glob(s))
                .collect::<Vec<_>>();
            let missing = !prefix.is_empty()
                && checked_child(root, Path::new(&prefix.join("/"))).is_ok_and(|p| !p.exists());
            let outside = !spec.owners.is_empty()
                && !crate::machine::gate::membrane::within_owners(&policy, pat, &spec.owners);
            let task_ref = task.task_ref.as_str();
            if missing {
                warnings.push(ScopeValidationIssue::NonexistentPath.warning(
                    rel_path,
                    task_ref,
                    pat,
                    "path does not exist",
                ));
            } else if is_glob(pat) {
                globs
                    .entry(pat.clone())
                    .or_default()
                    .push((rel_path.to_owned(), task_ref.to_owned()));
            }
            if outside {
                warnings.push(ScopeValidationIssue::OutsideOwners.warning(
                    rel_path,
                    task_ref,
                    pat,
                    &format!("outside spec owners {:?}", spec.owners),
                ));
            }
        }
    }
}
