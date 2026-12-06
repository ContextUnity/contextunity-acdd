//! Command slot validation and pattern-based command invocation resolution.

use super::options::ResolvedCommandInvocation;
use crate::workflow::schema::{CommandDef, DetailedCommandDef, ResolvedWorkflow, TestFilterConfig};
use crate::workflow::shell_template::{glob_specificity, validate_shell_template_placeholders};
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeMap;

fn validate_scope_args_map(
    scope_args: &BTreeMap<String, String>,
    ctx: &str,
) -> Result<(), AcddError> {
    for (pat, arg) in scope_args {
        validate_shell_template_placeholders(
            arg,
            &["{file_stem}", "{path}"],
            &format!("{ctx}[{pat}]"),
        )?;
    }
    Ok(())
}

pub(super) fn validate_commands(profile: &ResolvedWorkflow) -> Result<(), AcddError> {
    validate_scope_args_map(&profile.scope_args_by_pattern, "scope_args_by_pattern")?;
    for (name, cmd) in &profile.commands {
        if name.trim().is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "command slot name cannot be empty",
            ));
        }
        match cmd {
            CommandDef::Unbound { unbound, .. } => {
                if !unbound {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("commands.{name}: unbound must be true when no command is set"),
                    ));
                }
            }
            CommandDef::Script(script) => {
                validate_command_string(script, None, &format!("commands.{name}"))?;
            }
            CommandDef::Detailed(d) => {
                validate_detailed_command(d, &format!("commands.{name}"))?;
            }
            CommandDef::Pattern(entries) => {
                if entries.is_empty() {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("commands.{name}: pattern command list cannot be empty"),
                    ));
                }
                for (idx, entry) in entries.iter().enumerate() {
                    let path = format!("commands.{name}[{idx}]");
                    if entry.pattern.trim().is_empty() {
                        return Err(AcddError::new(
                            ErrorCode::WorkflowSchemaInvalid,
                            format!("{path}.pattern cannot be empty"),
                        ));
                    }
                    if entry.timeout_seconds == Some(0) {
                        return Err(AcddError::new(
                            ErrorCode::WorkflowSchemaInvalid,
                            format!("{path}.timeout_seconds must be > 0"),
                        ));
                    }
                    validate_command_string(&entry.command, entry.test_filter.as_ref(), &path)?;
                    validate_scope_args_map(
                        &entry.scope_args_by_pattern,
                        &format!("{path}.scope_args_by_pattern"),
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn validate_detailed_command(d: &DetailedCommandDef, ctx: &str) -> Result<(), AcddError> {
    if d.timeout_seconds == Some(0) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}.timeout_seconds must be > 0"),
        ));
    }
    validate_command_string(&d.command, d.test_filter.as_ref(), ctx)?;
    validate_scope_args_map(
        &d.scope_args_by_pattern,
        &format!("{ctx}.scope_args_by_pattern"),
    )?;
    Ok(())
}

fn validate_command_string(
    command: &str,
    test_filter: Option<&TestFilterConfig>,
    ctx: &str,
) -> Result<(), AcddError> {
    if command.trim().is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{ctx}.command cannot be empty"),
        ));
    }
    validate_shell_template_placeholders(command, &["{scope_target}", "{test_filter}"], ctx)?;
    let placeholder_count = command.matches("{test_filter}").count();
    if placeholder_count > 1 {
        return Err(AcddError::new(
            ErrorCode::CommandTestFilterUnsupported,
            format!("{ctx}: command template may contain at most one '{{test_filter}}' placeholder (found {placeholder_count})"),
        ));
    }
    if let Some(TestFilterConfig::Template(tpl)) = test_filter {
        let count = tpl.matches("{test}").count();
        if tpl.trim().is_empty() || count != 1 {
            return Err(AcddError::new(
                ErrorCode::CommandTestFilterUnsupported,
                format!("{ctx}.test_filter template must contain '{{test}}' exactly once"),
            ));
        }
        validate_shell_template_placeholders(tpl, &["{test}"], &format!("{ctx}.test_filter"))?;
    }
    Ok(())
}

/// Resolve a `CommandDef` into deduplicated invocations for `scope_paths`.
///
/// For `CommandDef::Pattern`, scope paths are sorted lexicographically, each path selects the
/// highest-specificity matching glob (breaking ties by YAML declaration order), and invocations
/// are deduplicated in first-selected order.
pub fn resolve_command_for_scope(
    cmd: &CommandDef,
    scope_paths: &[String],
) -> Result<Vec<ResolvedCommandInvocation>, AcddError> {
    match cmd {
        CommandDef::Unbound { .. } => Err(AcddError::new(
            ErrorCode::CommandUnbound,
            "cannot resolve unbound command slot",
        )
        .with_hint("Override the command slot in .acdd/workflows/default.yaml")),
        CommandDef::Script(script) => Ok(vec![ResolvedCommandInvocation {
            command: script.clone(),
            test_filter: None,
            timeout_seconds: None,
            scope_args_by_pattern: BTreeMap::new(),
            matched_paths: Vec::new(),
            post_always: false,
        }]),
        CommandDef::Detailed(d) => Ok(vec![ResolvedCommandInvocation {
            command: d.command.clone(),
            test_filter: d.test_filter.clone(),
            timeout_seconds: d.timeout_seconds,
            scope_args_by_pattern: d.scope_args_by_pattern.clone(),
            matched_paths: Vec::new(),
            post_always: false,
        }]),
        CommandDef::Pattern(entries) => {
            if entries.is_empty() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "pattern command has zero entries",
                ));
            }
            let mut sorted_scope: Vec<String> = scope_paths.to_vec();
            sorted_scope.sort();
            sorted_scope.dedup();

            let mut selected_order: Vec<usize> = Vec::new();
            let mut matched_by_idx: BTreeMap<usize, Vec<String>> = BTreeMap::new();

            for path in &sorted_scope {
                let mut best: Option<((usize, usize, usize, usize), usize)> = None;
                for (idx, entry) in entries.iter().enumerate() {
                    if entry.post_always {
                        continue;
                    }
                    if acdd_core::path_policy::glob_matches(&entry.pattern, path) {
                        let spec = glob_specificity(&entry.pattern);
                        let better = match best {
                            None => true,
                            Some((best_spec, best_idx)) => {
                                spec > best_spec || (spec == best_spec && idx < best_idx)
                            }
                        };
                        if better {
                            best = Some((spec, idx));
                        }
                    }
                }
                if let Some((_, win_idx)) = best {
                    matched_by_idx
                        .entry(win_idx)
                        .or_insert_with(|| {
                            selected_order.push(win_idx);
                            Vec::new()
                        })
                        .push(path.clone());
                }
            }

            let mut out: Vec<ResolvedCommandInvocation> = selected_order
                .into_iter()
                .map(|idx| {
                    let entry = &entries[idx];
                    ResolvedCommandInvocation {
                        command: entry.command.clone(),
                        test_filter: entry.test_filter.clone(),
                        timeout_seconds: entry.timeout_seconds,
                        scope_args_by_pattern: entry.scope_args_by_pattern.clone(),
                        matched_paths: matched_by_idx.remove(&idx).unwrap_or_default(),
                        post_always: false,
                    }
                })
                .collect();
            if !out.is_empty() {
                for entry in entries.iter().filter(|e| e.post_always) {
                    out.push(ResolvedCommandInvocation {
                        command: entry.command.clone(),
                        test_filter: None,
                        timeout_seconds: entry.timeout_seconds,
                        scope_args_by_pattern: BTreeMap::new(),
                        matched_paths: Vec::new(),
                        post_always: true,
                    });
                }
            }
            Ok(out)
        }
    }
}
