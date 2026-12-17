//! Scope, context lens, report path, glob warning, and tool/domain capability validation.

use super::options::WorkflowValidationOptions;
use crate::workflow::schema::{ContextEntry, GateDef, ResolvedWorkflow};
use acdd_core::config::SpecConfig;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::{
    is_valid_scope_glob, normalize_rel_path, should_skip_walk_dir, WorkspacePathPolicy,
};
use acdd_core::ports::{is_builtin_mcp_tool, CompositeDomainProvider, ContextRef};
use acdd_core::subsystems::{SubsystemId, SubsystemRegistry};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Legacy 0.5 tool names explicitly rejected during v2 profile validation.
const LEGACY_TOOL_NAMES: &[&str] = &[
    "task_list",
    "task_claim",
    "task_submit",
    "task_manage",
    "task_blackboard",
    "milestone_init",
    "milestone_verify",
    "milestone_handoff",
    "session_checkpoint",
    "forge_guide",
    "check-write",
];

/// Removed check, lens, and scope names with their migration hint (no aliases are accepted).
const REMOVED_REFS: &[(&str, &str)] = &[
    (
        "docs.instructions",
        "Replace 'docs.instructions' with 'paths.instructions' and declare 'paths.instructions' (or inherit 'base')",
    ),
    (
        "docs.adrs",
        "Replace 'docs.adrs' with 'paths.adrs' and declare 'paths.adrs' (or inherit 'base')",
    ),
    (
        "code.lint",
        "Replace check 'code.lint' with 'lint.lint' (the lint subsystem owns lint checks)",
    ),
    (
        "code.edit_pulse",
        "Replace lens 'code.edit_pulse' with 'lint.edit_pulse' (the lint subsystem owns the edit-pulse lens)",
    ),
];

pub(super) fn reject_legacy_lens_or_scope(
    raw: &str,
    ctx: &str,
    field: &str,
) -> Result<(), AcddError> {
    match REMOVED_REFS.iter().find(|(name, _)| *name == raw) {
        Some((_, hint)) => Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: legacy '{raw}' in {field} is no longer supported"),
        )
        .with_hint(*hint)),
        None => Ok(()),
    }
}

fn validate_named_spec_ref<'a>(
    raw: &str,
    effective_specs: &'a BTreeMap<String, SpecConfig>,
    ctx: &str,
    field: &str,
) -> Result<Vec<(&'a String, &'a SpecConfig)>, AcddError> {
    let name = raw.strip_prefix("specs.").unwrap_or("");
    if name.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{ctx}: {field} entry '{raw}' must name a registered spec (e.g. 'specs.memories')"
            ),
        ));
    }
    let matched = acdd_spec::matching_spec_collections(effective_specs, name);
    if matched.is_empty() {
        let available: Vec<&str> = effective_specs.keys().map(String::as_str).collect();
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: unknown spec reference '{raw}' in {field}"),
        )
        .with_hint(format!(
            "Register 'specs.{name}' in acdd.yaml (registered specs: {available:?})"
        )));
    }
    Ok(matched)
}

fn validate_named_path_ref<'a>(
    raw: &str,
    profile: &'a ResolvedWorkflow,
    ctx: &str,
    field: &str,
) -> Result<&'a [String], AcddError> {
    let name = raw.strip_prefix("paths.").unwrap_or("");
    if name.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{ctx}: {field} entry '{raw}' must name a declared path group (e.g. 'paths.docs')"
            ),
        ));
    }
    profile.paths.get(name).map(Vec::as_slice).ok_or_else(|| {
        let available: Vec<&str> = profile.paths.keys().map(String::as_str).collect();
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: unknown path reference '{raw}' in {field}"),
        )
        .with_hint(format!(
            "Declare 'paths.{name}: [...]' in the workflow (declared paths: {available:?})"
        ))
    })
}

pub(super) fn validate_gate_context_entry(
    entry: &ContextEntry,
    profile: &ResolvedWorkflow,
    opts: &WorkflowValidationOptions<'_>,
    ctx: &str,
) -> Result<(), AcddError> {
    let lens = entry.as_str();
    reject_legacy_lens_or_scope(lens, ctx, "context:")?;
    let empty_providers = CompositeDomainProvider::default();
    let providers = opts.domain_providers.unwrap_or(&empty_providers);
    let empty_specs = BTreeMap::new();
    let effective_specs =
        acdd_spec::effective_spec_collections(opts.spec_collections.unwrap_or(&empty_specs));

    let ctx_ref = ContextRef::parse(lens)?;
    match &ctx_ref {
        ContextRef::Paths(_) => {
            validate_named_path_ref(lens, profile, ctx, "context:")?;
            if let Some(col_domain) = providers.collection_context_domain() {
                ensure_domain_enabled(col_domain, &profile.modules, opts.acdd_modules, ctx)?;
            }
            providers.validate_context_ref(&ctx_ref, &entry.with)
        }
        ContextRef::Specs(_) => {
            validate_named_spec_ref(lens, &effective_specs, ctx, "context:")?;
            if let Some(col_domain) = providers.collection_context_domain() {
                ensure_domain_enabled(col_domain, &profile.modules, opts.acdd_modules, ctx)?;
            }
            providers.validate_context_ref(&ctx_ref, &entry.with)
        }
        ContextRef::Domain { domain, .. } => {
            ensure_domain_enabled(domain, &profile.modules, opts.acdd_modules, ctx)?;
            providers.validate_context_ref(&ctx_ref, &entry.with)
        }
    }
}

pub(super) fn validate_gate_scope(
    gate: &GateDef,
    profile: &ResolvedWorkflow,
    opts: &WorkflowValidationOptions<'_>,
    ctx: &str,
) -> Result<(), AcddError> {
    if gate.scope.is_empty() {
        return Ok(());
    }
    let empty_specs = BTreeMap::new();
    let effective_specs =
        acdd_spec::effective_spec_collections(opts.spec_collections.unwrap_or(&empty_specs));
    for pat in &gate.scope {
        reject_legacy_lens_or_scope(pat, ctx, "scope:")?;
        if pat.starts_with("specs.") {
            let cols = validate_named_spec_ref(pat, &effective_specs, ctx, "scope:")?;
            let patterns: Vec<&str> = cols
                .into_iter()
                .flat_map(|(_, col)| col.patterns())
                .collect();
            if patterns.is_empty() || patterns.iter().any(|p| !is_valid_scope_glob(p)) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: spec reference '{pat}' in scope: resolves to empty or invalid globs {patterns:?}"),
                ));
            }
        } else if pat.starts_with("paths.") {
            let globs = validate_named_path_ref(pat, profile, ctx, "scope:")?;
            if globs.is_empty() || globs.iter().any(|g| !is_valid_scope_glob(g)) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: path reference '{pat}' in scope: resolves to empty or invalid globs {globs:?}"),
                ));
            }
        } else if !is_valid_scope_glob(pat) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: scope contains invalid or non-normalized scope glob '{pat}'"),
            ));
        }
    }
    Ok(())
}

fn collect_referenced_spec_lenses(
    gates: &[GateDef],
    spec_collections: &BTreeMap<String, SpecConfig>,
    out: &mut BTreeMap<String, Vec<String>>,
) {
    for gate in gates {
        for entry in gate
            .scope
            .iter()
            .map(String::as_str)
            .chain(gate.context.iter().map(ContextEntry::as_str))
        {
            if let Some(name) = entry.strip_prefix("specs.") {
                let cols = acdd_spec::matching_spec_collections(spec_collections, name);
                if !cols.is_empty() {
                    out.entry(entry.to_owned()).or_insert_with(|| {
                        cols.into_iter()
                            .flat_map(|(_, col)| col.patterns().into_iter().map(str::to_owned))
                            .collect()
                    });
                }
            }
        }
        if !gate.gates.is_empty() {
            collect_referenced_spec_lenses(&gate.gates, spec_collections, out);
        }
        if let Some(ref sw) = gate.swarm {
            collect_referenced_spec_lenses(&sw.gates, spec_collections, out);
        }
    }
}

fn scan_dir_for_pending_globs(
    root: &Path,
    dir: &Path,
    policy: &WorkspacePathPolicy,
    (ignored_names, gitignored): (&BTreeSet<String>, &BTreeSet<String>),
    pending: &mut BTreeMap<String, Vec<String>>,
    stack: &mut Vec<PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<_> = entries.flatten().collect();
    children.sort_by_key(|e| e.file_name());
    for entry in children {
        let Some(ft) = entry.file_type().ok().filter(|ft| !ft.is_symlink()) else {
            continue;
        };
        let path = entry.path();
        let Some(rel) = path
            .strip_prefix(root)
            .ok()
            .and_then(|rel| normalize_rel_path(&rel.to_string_lossy()))
            .filter(|rel| !gitignored.contains(rel))
        else {
            continue;
        };
        if ft.is_dir() {
            let name = entry.file_name();
            let parent = dir.file_name().and_then(|p| p.to_str());
            if !should_skip_walk_dir(parent, name.to_string_lossy().as_ref(), ignored_names) {
                stack.push(path);
            }
        } else if ft.is_file() {
            pending.retain(|_, globs| !policy.is_scope_admitted(&rel, globs));
            if pending.is_empty() {
                break;
            }
        }
    }
}

/// Emit structured validation warnings for any declared `paths.<name>` or referenced `specs.<name>`
/// whose globs are empty or match zero non-symlink regular files under `root`.
pub fn collect_workflow_glob_warnings(
    root: &Path,
    profile_path: &str,
    profile: &ResolvedWorkflow,
    spec_collections: &BTreeMap<String, SpecConfig>,
    warnings: &mut Vec<Value>,
) {
    let mut checked: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, globs) in &profile.paths {
        checked.insert(format!("paths.{name}"), globs.clone());
    }
    collect_referenced_spec_lenses(&profile.gates, spec_collections, &mut checked);
    if checked.is_empty() {
        return;
    }

    let mut pending: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (lens, globs) in checked {
        if globs.is_empty() {
            warnings.push(json!({
                "code": "EMPTY_GLOB_MATCH",
                "path": profile_path,
                "lens": lens,
                "globs": globs,
                "message": format!("workflow lens '{lens}' has an empty glob list and matches 0 files"),
            }));
        } else {
            pending.insert(lens, globs);
        }
    }
    if pending.is_empty() {
        return;
    }

    let policy = WorkspacePathPolicy::default();
    let ignored_names = acdd_core::config::load_checkout_adapter(root)
        .map(|adapter| adapter.ignored_names)
        .unwrap_or_default();
    let gitignored = acdd_core::git::collect_gitignored_paths(root);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if pending.is_empty() {
            break;
        }
        scan_dir_for_pending_globs(
            root,
            &dir,
            &policy,
            (&ignored_names, &gitignored),
            &mut pending,
            &mut stack,
        );
    }

    for (lens, globs) in pending {
        warnings.push(json!({
            "code": "EMPTY_GLOB_MATCH",
            "path": profile_path,
            "lens": lens,
            "globs": globs,
            "message": format!("workflow lens '{lens}' globs {globs:?} matched 0 files"),
        }));
    }
}

fn consume_report_placeholder(
    chars: &mut std::str::Chars<'_>,
    ctx: &str,
    raw: &str,
) -> Result<(), AcddError> {
    let mut token = String::new();
    let mut closed = false;
    for next in chars.by_ref() {
        if next == '}' {
            closed = true;
            break;
        }
        if next == '{' {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}: malformed placeholder in 'save.report' ('{raw}')"),
            ));
        }
        token.push(next);
    }
    if !closed
        || !matches!(
            token.as_str(),
            "run_id" | "run_name" | "gate_id" | "spec_id"
        )
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{ctx}: unsupported placeholder '{{{token}}}' in 'save.report'; expected {{run_id}}, {{run_name}}, {{gate_id}}, or {{spec_id}}"
            ),
        ));
    }
    Ok(())
}

pub(super) fn validate_report_path_template(
    ctx: &str,
    raw: &str,
    protected_paths: &[String],
) -> Result<(), AcddError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed != raw {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: 'save.report' must be a non-empty normalized workspace-relative path"),
        ));
    }
    let mut substituted = String::with_capacity(trimmed.len());
    let mut chars = trimmed.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '{' => {
                consume_report_placeholder(&mut chars, ctx, raw)?;
                substituted.push('x');
            }
            '}' => {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}: unmatched '}}' in 'save.report' ('{raw}')"),
                ));
            }
            _ => substituted.push(ch),
        }
    }
    if substituted.contains('\\')
        || !acdd_core::fs::is_normalized_relative(std::path::Path::new(&substituted))
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{ctx}: 'save.report' must be a normalized workspace-relative path, got '{raw}'"
            ),
        ));
    }
    let default_policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    if !default_policy.is_valid_report_path(&substituted, protected_paths) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "{ctx}: 'save.report' path '{raw}' must resolve under .acdd/reports/*.{{md,json}} without violating protected_paths"
            ),
        ));
    }
    Ok(())
}

pub(super) fn validate_tool_name(
    tool: &str,
    profile_modules: &SubsystemRegistry,
    acdd_modules: Option<&SubsystemRegistry>,
    providers: &CompositeDomainProvider,
    ctx: &str,
) -> Result<(), AcddError> {
    if LEGACY_TOOL_NAMES.contains(&tool)
        || tool.starts_with("task_")
        || tool.starts_with("milestone_")
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: legacy 0.5 tool '{tool}' is not permitted in v2 profiles"),
        ));
    }
    if is_builtin_mcp_tool(tool) {
        if let Some(subsystem) = SubsystemRegistry::subsystem_for_tool(tool) {
            ensure_compiled(subsystem, ctx)?;
            if !is_subsystem_effectively_enabled(subsystem, profile_modules, acdd_modules) {
                return Err(AcddError::new(
                    ErrorCode::DomainCapabilityUnavailable,
                    format!(
                        "{ctx}: built-in tool '{tool}' is unavailable because subsystem '{subsystem}' is disabled"
                    ),
                ));
            }
        }
        return Ok(());
    }
    if !tool.contains('_') {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}: unknown tool '{tool}'"),
        ));
    }
    let domain = tool.split('_').next().unwrap_or("");
    ensure_domain_enabled(domain, profile_modules, acdd_modules, ctx)?;
    providers.validate_plugin_tool_name(tool)
}

pub(super) fn is_subsystem_effectively_enabled(
    subsystem: &str,
    profile_modules: &SubsystemRegistry,
    acdd_modules: Option<&SubsystemRegistry>,
) -> bool {
    let profile_ok = profile_modules.is_enabled(subsystem);
    let acdd_ok = acdd_modules.is_none_or(|m| m.is_enabled(subsystem));
    profile_ok && acdd_ok
}

pub(super) fn ensure_domain_enabled(
    domain: &str,
    profile_modules: &SubsystemRegistry,
    acdd_modules: Option<&SubsystemRegistry>,
    ctx: &str,
) -> Result<(), AcddError> {
    if SubsystemId::for_provider_domain(domain).is_some() {
        ensure_compiled(domain, ctx)?;
        if !is_subsystem_effectively_enabled(domain, profile_modules, acdd_modules) {
            return Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("{ctx}: domain '{domain}' is disabled in modules configuration"),
            ));
        }
        return Ok(());
    }
    if profile_modules.domains.get(domain) == Some(&false)
        || acdd_modules.is_some_and(|m| m.domains.get(domain) == Some(&false))
    {
        return Err(AcddError::new(
            ErrorCode::DomainCapabilityUnavailable,
            format!("{ctx}: external domain '{domain}' is disabled in modules configuration"),
        ));
    }
    Ok(())
}

/// Fails `FEATURE_NOT_COMPILED` when `subsystem` is not compiled into the running binary.
pub(super) fn ensure_compiled(subsystem: &str, ctx: &str) -> Result<(), AcddError> {
    acdd_core::subsystems::not_compiled_error(subsystem).map_or(Ok(()), |msg| {
        Err(AcddError::new(
            ErrorCode::FeatureNotCompiled,
            format!("{ctx}: {msg}"),
        ))
    })
}
