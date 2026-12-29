//! Workflow inheritance (`inherit`), `gates` (replace) vs `gates_patch` (patch) resolution, SHA-256 pin verification, and template expansion.

use super::schema::{
    parse_workflow, tool_belongs_to_domain, PatchField, ResolvedWorkflow, WorkflowDef,
};
use super::when::WhenExpr;
use acdd_core::config::{
    parse_confined_ref, read_confined_ref_bytes, resolve_confined_ref_path,
    verify_confined_sha256_prefix, ACDD_DIR,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_dir::ConfinedDir;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::subsystems::{SubsystemId, SubsystemRegistry};
use std::collections::BTreeSet;
use std::path::Path;

mod working;
use working::{apply_gates_patch, build_gates_replace, expand_gate_list, WorkingGate};

const BASE_YAML: &str = include_str!("embedded/base.yaml");
const CODE_YAML: &str = include_str!("embedded/code.yaml");
const DOCUMENTATION_YAML: &str = include_str!("embedded/documentation.yaml");
const DEBLOAT_YAML: &str = include_str!("embedded/debloat.yaml");

/// Return the raw embedded YAML for a built-in core workflow (`"base"`, `"code"`, `"documentation"`, or `"debloat"`).
pub fn embedded_workflow(name: &str) -> Option<&'static str> {
    match name {
        "base" => Some(BASE_YAML),
        "code" => Some(CODE_YAML),
        "documentation" => Some(DOCUMENTATION_YAML),
        "debloat" => Some(DEBLOAT_YAML),
        _ => None,
    }
}

/// Intermediate resolved state tracking explicit `tools:` presence across `inherit`/`patch` layers.
#[derive(Debug, Clone)]
struct WorkingWorkflow {
    resolved: ResolvedWorkflow,
    gates: Vec<WorkingGate>,
}

/// Resolve a workflow YAML string using an explicit `workflows_dirs` search list for `inherit:`.
pub fn resolve_workflow_from_str_with_dirs(
    yaml: &str,
    workflow_id: &str,
    source_rel_path: Option<&str>,
    workspace_root: Option<&Path>,
    acdd_modules: Option<&SubsystemRegistry>,
    workflows_dirs: Option<&[String]>,
) -> Result<ResolvedWorkflow, AcddError> {
    let mut stack = Vec::new();
    if let Some(rel) = source_rel_path {
        stack.push(path_cycle_identity(workspace_root, rel)?);
    } else {
        stack.push(format!("inline:{workflow_id}"));
    }
    let working = resolve_recursive(
        yaml,
        workflow_id,
        source_rel_path,
        workspace_root,
        acdd_modules,
        workflows_dirs,
        &mut stack,
    )?;
    finalize_working_workflow(working, &BTreeSet::new())
}

fn find_workspace_builtin_overlay(
    root: &Path,
    name: &str,
    workflows_dirs: Option<&[String]>,
) -> Result<Option<(String, String)>, AcddError> {
    let dirs = effective_workflows_dirs(root, workflows_dirs)?;
    for dir in dirs {
        let candidate = format!("{}/{name}.yaml", dir.trim_end_matches('/'));
        let Ok(rel_path) = resolve_workflow_path_in_workspace(root, &candidate, workflows_dirs)
        else {
            continue;
        };
        if !root.join(&rel_path).is_file() {
            continue;
        }
        let bytes = read_confined_ref_bytes(
            root,
            &rel_path,
            ErrorCode::WorkflowSchemaInvalid,
            "workflow",
        )?;
        let yaml = std::str::from_utf8(&bytes).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("workflow '{rel_path}' is not valid UTF-8: {err}"),
            )
        })?;
        let parsed = parse_workflow(yaml)?;
        if parsed.inherit.as_deref() == Some(name) {
            return Ok(Some((rel_path, yaml.to_owned())));
        }
    }
    Ok(None)
}

/// Load and resolve a built-in or workspace workflow reference using an explicit `workflows_dirs` list.
pub fn resolve_workflow_ref_with_dirs(
    workflow_ref: &str,
    workspace_root: Option<&Path>,
    acdd_modules: Option<&SubsystemRegistry>,
    workflows_dirs: Option<&[String]>,
) -> Result<ResolvedWorkflow, AcddError> {
    if let Some(yaml) = embedded_workflow(workflow_ref) {
        if let Some(root) = workspace_root {
            if let Some((rel_path, overlay_yaml)) =
                find_workspace_builtin_overlay(root, workflow_ref, workflows_dirs)?
            {
                return resolve_workflow_from_str_with_dirs(
                    &overlay_yaml,
                    &rel_path,
                    Some(&rel_path),
                    Some(root),
                    acdd_modules,
                    workflows_dirs,
                );
            }
        }
        return resolve_builtin(
            workflow_ref,
            yaml,
            workspace_root,
            acdd_modules,
            workflows_dirs,
            false,
        );
    }
    let root = workspace_root.ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("cannot resolve workflow path '{workflow_ref}' without workspace root"),
        )
    })?;
    let (raw_path, expected_pin) = parse_path_and_pin(workflow_ref)?;
    let rel_path = resolve_workflow_path_in_workspace(root, &raw_path, workflows_dirs)?;
    let bytes = read_confined_ref_bytes(
        root,
        &rel_path,
        ErrorCode::WorkflowSchemaInvalid,
        "workflow",
    )?;
    if let Some(pin) = expected_pin {
        verify_sha256_prefix(&bytes, &pin, &rel_path)?;
    }
    let yaml = std::str::from_utf8(&bytes).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("workflow '{rel_path}' is not valid UTF-8: {err}"),
        )
    })?;
    resolve_workflow_from_str_with_dirs(
        yaml,
        &rel_path,
        Some(&rel_path),
        Some(root),
        acdd_modules,
        workflows_dirs,
    )
}

const DEFAULT_WORKFLOW_REL_SUBPATH: &str = "workflows/default.yaml";

fn default_workflow_path() -> String {
    format!("{ACDD_DIR}/{DEFAULT_WORKFLOW_REL_SUBPATH}")
}

/// Resolve an optional explicit workflow reference, defaulting to `.acdd/workflows/default.yaml` when present
/// in `workspace_root`, or embedded `"code"` (stripping disabled domain hooks) otherwise.
pub fn resolve_optional_workflow_ref_with_dirs(
    workflow_ref: Option<&str>,
    workspace_root: Option<&Path>,
    acdd_modules: Option<&SubsystemRegistry>,
    workflows_dirs: Option<&[String]>,
) -> Result<ResolvedWorkflow, AcddError> {
    if let Some(explicit) = workflow_ref {
        return resolve_workflow_ref_with_dirs(
            explicit,
            workspace_root,
            acdd_modules,
            workflows_dirs,
        );
    }
    if let Some(root) = workspace_root {
        let default_rel = default_workflow_path();
        if !matches!(ConfinedDir::open(root).and_then(|dir| dir.open_ro(&default_rel)), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        {
            return resolve_workflow_ref_with_dirs(
                &default_rel,
                Some(root),
                acdd_modules,
                workflows_dirs,
            );
        }
    }
    resolve_builtin(
        "code",
        CODE_YAML,
        workspace_root,
        acdd_modules,
        workflows_dirs,
        true,
    )
}

/// Resolve an active run's workflow identifier during `sync --rebind-workflow`, matching `start`'s
/// disabled-domain stripping behavior when rebinding the default embedded `"code"` workflow.
pub(crate) fn resolve_workflow_for_rebind(
    workflow_id: &str,
    workspace_root: Option<&Path>,
    acdd_modules: Option<&SubsystemRegistry>,
    workflows_dirs: Option<&[String]>,
) -> Result<ResolvedWorkflow, AcddError> {
    if workflow_id == "code" {
        return resolve_builtin(
            "code",
            CODE_YAML,
            workspace_root,
            acdd_modules,
            workflows_dirs,
            true,
        );
    }
    resolve_workflow_ref_with_dirs(workflow_id, workspace_root, acdd_modules, workflows_dirs)
}

fn resolve_builtin(
    name: &str,
    yaml: &str,
    workspace_root: Option<&Path>,
    acdd_modules: Option<&SubsystemRegistry>,
    workflows_dirs: Option<&[String]>,
    strip_self_domain: bool,
) -> Result<ResolvedWorkflow, AcddError> {
    let mut stack = vec![format!("builtin:{name}")];
    let working = resolve_recursive(
        yaml,
        name,
        None,
        workspace_root,
        acdd_modules,
        workflows_dirs,
        &mut stack,
    )?;
    let disabled_domains = if strip_self_domain {
        collect_disabled_domains(name, acdd_modules, true)
    } else {
        BTreeSet::new()
    };
    finalize_working_workflow(working, &disabled_domains)
}

fn finalize_working_workflow(
    mut working: WorkingWorkflow,
    disabled_domains: &BTreeSet<String>,
) -> Result<ResolvedWorkflow, AcddError> {
    let templates = working.resolved.gate_templates.clone();
    expand_gate_list(&mut working.gates, &templates, &mut Vec::new())?;
    strip_disabled_domain_capabilities(&mut working, disabled_domains);
    let default_tools = working.resolved.default_tools.clone();
    Ok(ResolvedWorkflow {
        gates: working
            .gates
            .into_iter()
            .map(|g| g.finalize(&default_tools))
            .collect(),
        ..working.resolved
    })
}

fn path_cycle_identity(workspace_root: Option<&Path>, rel_path: &str) -> Result<String, AcddError> {
    let norm_rel = rel_path.trim().replace('\\', "/");
    let norm_rel = norm_rel.strip_prefix("./").unwrap_or(&norm_rel);
    let Some(root) = workspace_root else {
        return Ok(format!("path:{norm_rel}"));
    };
    let checked = checked_child(root, Path::new(norm_rel)).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("profile path '{norm_rel}' failed confinement check: {err}"),
        )
    })?;
    let resolved = match acdd_core::fs::canonicalize_path(&checked) {
        Ok(canon) => canon,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let canon_root =
                // allow-discard: fall back to raw root when profile path is missing
                acdd_core::fs::canonicalize_path(root).unwrap_or_else(|_| root.to_path_buf());
            canon_root.join(norm_rel)
        }
        Err(err) => {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to canonicalize profile path '{norm_rel}': {err}"),
            ));
        }
    };
    Ok(format!("path:{}", resolved.display()))
}

fn effective_workflows_dirs(
    root: &Path,
    explicit_dirs: Option<&[String]>,
) -> Result<Vec<String>, AcddError> {
    if let Some(dirs) = explicit_dirs {
        return Ok(dirs.to_vec());
    }
    acdd_core::config::load_adapter(root, None).map(|a| a.workflows_dirs)
}

fn resolve_workflow_path_in_workspace(
    root: &Path,
    raw_rel: &str,
    explicit_dirs: Option<&[String]>,
) -> Result<String, AcddError> {
    let workflows_dirs = effective_workflows_dirs(root, explicit_dirs)?;
    resolve_confined_ref_path(
        root,
        raw_rel,
        &workflows_dirs,
        ErrorCode::WorkflowSchemaInvalid,
        "workflow",
    )
}

pub(crate) fn workflow_lineage_paths(
    root: &Path,
    workflow_id: &str,
    workflows_dirs: &[String],
) -> Result<Vec<String>, AcddError> {
    let mut reference = workflow_id.to_owned();
    let mut paths = Vec::new();
    while reference != "none" && embedded_workflow(&reference).is_none() {
        let (raw, pin) = parse_path_and_pin(&reference)?;
        let rel = resolve_workflow_path_in_workspace(root, &raw, Some(workflows_dirs))?;
        if paths.contains(&rel) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "cyclic workflow inheritance",
            ));
        }
        let bytes =
            read_confined_ref_bytes(root, &rel, ErrorCode::WorkflowSchemaInvalid, "workflow")?;
        if let Some(pin) = pin {
            verify_sha256_prefix(&bytes, &pin, &rel)?;
        }
        let yaml = std::str::from_utf8(&bytes)
            .map_err(|err| AcddError::new(ErrorCode::WorkflowSchemaInvalid, err.to_string()))?;
        reference = parse_workflow(yaml)?
            .inherit
            .unwrap_or_else(|| "none".to_owned());
        paths.push(rel);
    }
    Ok(paths)
}

fn resolve_recursive(
    yaml: &str,
    workflow_id: &str,
    source_rel_path: Option<&str>,
    workspace_root: Option<&Path>,
    acdd_modules: Option<&SubsystemRegistry>,
    workflows_dirs: Option<&[String]>,
    stack: &mut Vec<String>,
) -> Result<WorkingWorkflow, AcddError> {
    let parsed = parse_workflow(yaml)?;

    let mut base = match parsed.inherit.as_deref() {
        None | Some("none") => WorkingWorkflow {
            resolved: ResolvedWorkflow {
                workflow_id: acdd_core::contracts::ids::ProfileId::new(workflow_id)?,
                ..ResolvedWorkflow::default()
            },
            gates: Vec::new(),
        },
        Some("") => {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "inherit field cannot be an empty string",
            ));
        }
        Some(builtin) if embedded_workflow(builtin).is_some() => {
            let identity = format!("builtin:{builtin}");
            if stack.contains(&identity) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("cyclic workflow inheritance detected at '{identity}'"),
                ));
            }
            let parent_yaml = embedded_workflow(builtin).ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("unknown built-in workflow '{builtin}'"),
                )
            })?;
            stack.push(identity);
            let res = resolve_recursive(
                parent_yaml,
                builtin,
                None,
                workspace_root,
                acdd_modules,
                workflows_dirs,
                stack,
            )?;
            stack.pop();
            res
        }
        Some(raw_ref) => {
            let (raw_path, expected_pin) = parse_path_and_pin(raw_ref)?;
            let root = workspace_root.ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("cannot inherit workflow path '{raw_path}' without workspace root"),
                )
            })?;
            let rel_path = resolve_workflow_path_in_workspace(root, &raw_path, workflows_dirs)?;
            let identity = path_cycle_identity(Some(root), &rel_path)?;
            if stack.contains(&identity) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("cyclic workflow inheritance detected at '{rel_path}'"),
                ));
            }
            let bytes = read_confined_ref_bytes(
                root,
                &rel_path,
                ErrorCode::WorkflowSchemaInvalid,
                "workflow",
            )?;
            if let Some(pin) = expected_pin {
                verify_sha256_prefix(&bytes, &pin, &rel_path)?;
            }
            let parent_yaml = std::str::from_utf8(&bytes).map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("inherited workflow '{rel_path}' is not valid UTF-8: {err}"),
                )
            })?;
            stack.push(identity);
            let res = resolve_recursive(
                parent_yaml,
                &rel_path,
                Some(&rel_path),
                Some(root),
                acdd_modules,
                workflows_dirs,
                stack,
            )?;
            stack.pop();
            res
        }
    };

    base.resolved.workflow_id = acdd_core::contracts::ids::ProfileId::new(workflow_id)?;
    let parent_declared_tags = base.resolved.tags.clone();
    let parent_when_tags = collect_when_tags(&base.gates);
    let explicit_tags_override = !matches!(parsed.tags, PatchField::Unset);
    apply_parsed_layer(&mut base, parsed)?;
    if explicit_tags_override {
        let surviving_when_tags = collect_when_tags(&base.gates);
        for tag in parent_when_tags
            .intersection(&surviving_when_tags)
            .filter(|t| parent_declared_tags.contains(*t))
        {
            base.resolved.tags.insert(tag.clone());
        }
    }
    if source_rel_path.is_none() && embedded_workflow(workflow_id).is_some() {
        let disabled_domains = collect_disabled_domains(workflow_id, acdd_modules, false);
        strip_disabled_domain_capabilities(&mut base, &disabled_domains);
    }
    Ok(base)
}

fn collect_when_tags(gates: &[WorkingGate]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for gate in gates {
        if let Some(ref w) = gate.gate.when {
            // allow-discard: invalid `when` expr is rejected by workflow validation
            if let Ok(expr) = WhenExpr::parse(w) {
                out.extend(expr.referenced_tags());
            }
        }
        out.extend(collect_when_tags(&gate.children));
        if let Some(ref s) = gate.swarm_children {
            out.extend(collect_when_tags(&s.gates));
        }
    }
    out
}

fn collect_disabled_domains(
    profile_id: &str,
    acdd_modules: Option<&SubsystemRegistry>,
    strip_self_domain: bool,
) -> BTreeSet<String> {
    let mut disabled = BTreeSet::new();
    let Some(mods) = acdd_modules else {
        return disabled;
    };
    for builtin_domain in
        [SubsystemId::Code, SubsystemId::Docs, SubsystemId::Lint].map(SubsystemId::as_str)
    {
        if (strip_self_domain || builtin_domain != profile_id) && !mods.is_enabled(builtin_domain) {
            disabled.insert(builtin_domain.to_owned());
        }
    }
    for (domain, &enabled) in &mods.domains {
        if !enabled && (strip_self_domain || domain != profile_id) {
            disabled.insert(domain.clone());
        }
    }
    disabled
}

fn strip_disabled_domain_capabilities(
    working: &mut WorkingWorkflow,
    disabled_domains: &BTreeSet<String>,
) {
    if disabled_domains.is_empty() {
        return;
    }
    let resolved = std::mem::take(&mut working.resolved);
    working.resolved = ResolvedWorkflow {
        default_tools: resolved
            .default_tools
            .into_iter()
            .filter(|tool| {
                !disabled_domains
                    .iter()
                    .any(|d| tool_belongs_to_domain(tool, d))
            })
            .collect(),
        ..resolved
    };
    strip_disabled_domains_from_gates(&mut working.gates, disabled_domains);
}

fn strip_disabled_domains_from_gates(
    gates: &mut [WorkingGate],
    disabled_domains: &BTreeSet<String>,
) {
    let collection_context_domain = Some(SubsystemId::Docs.as_str());
    for gate in gates {
        gate.gate
            .strip_disabled_domains(disabled_domains, collection_context_domain);
        gate.pending_tools_add.retain(|tool| {
            !disabled_domains
                .iter()
                .any(|d| tool_belongs_to_domain(tool, d))
        });
        for nested in gate.nested_gate_lists_mut() {
            strip_disabled_domains_from_gates(nested, disabled_domains);
        }
    }
}

fn parse_path_and_pin(raw: &str) -> Result<(String, Option<String>), AcddError> {
    let base_name = raw.rsplit_once(':').map_or(raw, |(p, _)| p);
    if embedded_workflow(base_name).is_some() || base_name == "none" {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("built-in workflow reference '{base_name}' cannot carry a SHA-256 pin"),
        ));
    }
    parse_confined_ref(raw, ErrorCode::WorkflowSchemaInvalid, "workflow")
}

fn verify_sha256_prefix(
    raw_bytes: &[u8],
    expected_prefix_lower: &str,
    rel_path: &str,
) -> Result<(), AcddError> {
    verify_confined_sha256_prefix(
        raw_bytes,
        expected_prefix_lower,
        rel_path,
        ErrorCode::WorkflowSchemaInvalid,
        "workflow",
    )
}

fn apply_parsed_layer(working: &mut WorkingWorkflow, parsed: WorkflowDef) -> Result<(), AcddError> {
    let (gate_items, patch_items) = working.resolved.apply_layer(parsed);
    if let Some(gate_items) = gate_items {
        working.gates = build_gates_replace(gate_items)?;
    }
    if let Some(patch_items) = patch_items {
        apply_gates_patch(&mut working.gates, patch_items)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn resolve_overlay_in_memory(
    base_yaml: &str,
    patch_yaml: &str,
) -> Result<ResolvedWorkflow, AcddError> {
    let mut w = WorkingWorkflow {
        resolved: ResolvedWorkflow::default(),
        gates: Vec::new(),
    };
    apply_parsed_layer(&mut w, parse_workflow(base_yaml)?)?;
    apply_parsed_layer(&mut w, parse_workflow(patch_yaml)?)?;
    finalize_working_workflow(w, &BTreeSet::new())
}
