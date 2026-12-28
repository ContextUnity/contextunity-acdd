//! Static dependency syntax parsing, target resolution, and admission checks (`INV-SINGLE-OWNER`).

use crate::config::SpecConfig;
use crate::contracts::ids::{SpecId, TaskRef};
use crate::errors::{AcddError, ErrorCode, DIAG_ITEM_DEPENDENCY_UNKNOWN};
use crate::spec::discovery::archive::is_completed_archive_doc;
use crate::spec::document::{is_safe_path_segment_id, SpecDocument, SpecStatus};
use crate::spec::overlay::{DepRuntimeLookup, RuntimeDepResolution};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Parsed syntactic form of a `depends_on` entry (`INV-SINGLE-OWNER`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedDepSyntax {
    /// Intra-spec item/task dependency (`<item_ref>`).
    LocalTask(String),
    /// Cross-spec dependency within the primary/current workspace (`<spec_id>[:<task_ref>|#<item_ref>]`).
    LocalSpec {
        /// Target spec/run selector.
        spec_id: SpecId,
        /// Optional target task reference (`<spec_id>:<task_ref>`).
        task_ref: Option<String>,
        /// Optional target named item reference (`<spec_id>#<item_ref>`).
        item_ref: Option<String>,
    },
    /// Cross-workspace dependency (`<ws_alias>/<spec_id>[:<task_ref>|#<item_ref>]`).
    LinkedSpec {
        /// Linked workspace or repository alias.
        ws_alias: String,
        /// Target spec/run selector.
        spec_id: SpecId,
        /// Optional target task reference (`<ws_alias>/<spec_id>:<task_ref>`).
        task_ref: Option<String>,
        /// Optional target named item reference (`<ws_alias>/<spec_id>#<item_ref>`).
        item_ref: Option<String>,
    },
}

pub(super) fn dep_syntax_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::SpecSchemaInvalid, msg).with_diag_code(DIAG_ITEM_DEPENDENCY_UNKNOWN)
}

fn parse_dep_spec_id(raw: &str, full: &str) -> Result<SpecId, AcddError> {
    SpecId::new(raw).map_err(|err| {
        dep_syntax_err(format!(
            "invalid spec_id '{raw}' in depends_on entry '{full}': {err}"
        ))
    })
}

fn validate_dep_ref_token(raw: &str, full_entry: &str, label: &str) -> Result<(), AcddError> {
    if raw.is_empty()
        || raw.contains(char::is_whitespace)
        || !is_safe_path_segment_id(raw)
        || raw.contains([':', '#'])
    {
        return Err(dep_syntax_err(format!(
            "invalid {label} '{raw}' in depends_on entry '{full_entry}'"
        )));
    }
    Ok(())
}

/// Parse raw `depends_on` syntax into [`ParsedDepSyntax`].
pub fn parse_dep_syntax(
    raw: &str,
    local_item_refs: &BTreeSet<&str>,
) -> Result<ParsedDepSyntax, AcddError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(dep_syntax_err("depends_on entry cannot be empty"));
    }
    if trimmed.contains(char::is_whitespace) || trimmed.contains('\\') || trimmed.contains("..") {
        return Err(dep_syntax_err(format!(
            "invalid depends_on entry '{trimmed}' (whitespace or path traversal is forbidden)"
        )));
    }

    let (left_part, task_ref, item_ref) = if let Some((left, hash_part)) = trimmed.split_once('#') {
        if left.contains(':') {
            return Err(dep_syntax_err(format!(
                "depends_on entry '{trimmed}' cannot mix ':' and '#'"
            )));
        }
        validate_dep_ref_token(hash_part, trimmed, "item_ref")?;
        TaskRef::new(hash_part).map_err(|err| {
            dep_syntax_err(format!(
                "invalid item_ref '{hash_part}' in depends_on entry '{trimmed}': {err}"
            ))
        })?;
        (left, None, Some(hash_part.to_owned()))
    } else if let Some((left, task_part)) = trimmed.split_once(':') {
        if left.contains('#') {
            return Err(dep_syntax_err(format!(
                "depends_on entry '{trimmed}' cannot mix ':' and '#'"
            )));
        }
        validate_dep_ref_token(task_part, trimmed, "task_ref")?;
        let tref = TaskRef::new(task_part).map_err(|err| {
            dep_syntax_err(format!(
                "invalid task_ref '{task_part}' in depends_on entry '{trimmed}': {err}"
            ))
        })?;
        (left, Some(tref.as_str().to_owned()), None)
    } else {
        (trimmed, None, None)
    };

    if left_part.is_empty() {
        return Err(dep_syntax_err(format!(
            "depends_on entry '{trimmed}' is missing target run or spec ID"
        )));
    }

    if let Some((ws_alias, spec_part)) = left_part.split_once('/') {
        if ws_alias.is_empty() || spec_part.is_empty() || spec_part.contains('/') {
            return Err(dep_syntax_err(format!(
                "invalid linked workspace dependency '{trimmed}'"
            )));
        }
        validate_dep_ref_token(ws_alias, trimmed, "workspace alias")?;
        Ok(ParsedDepSyntax::LinkedSpec {
            ws_alias: ws_alias.to_owned(),
            spec_id: parse_dep_spec_id(spec_part, trimmed)?,
            task_ref,
            item_ref,
        })
    } else if task_ref.is_some() || item_ref.is_some() {
        Ok(ParsedDepSyntax::LocalSpec {
            spec_id: parse_dep_spec_id(left_part, trimmed)?,
            task_ref,
            item_ref,
        })
    } else if local_item_refs.contains(trimmed) {
        Ok(ParsedDepSyntax::LocalTask(trimmed.to_owned()))
    } else {
        Ok(ParsedDepSyntax::LocalSpec {
            spec_id: parse_dep_spec_id(trimmed, trimmed)?,
            task_ref: None,
            item_ref: None,
        })
    }
}

/// Resolution outcome for an external `depends_on` target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepTargetResolution {
    /// Matched an active/planned/cancelled spec file on disk.
    ActiveSpec {
        /// Whether the matched spec has `status: cancelled`.
        cancelled: bool,
        /// Whether the requested `task_ref` exists (always `true` when `task_sel` is `None`).
        task_exists: bool,
    },
    /// Matched an active `Run` supplied by [`DepRuntimeLookup`].
    ActiveRun {
        /// Active run ID.
        run_id: crate::contracts::ids::RunId,
        /// Bound spec ID if present.
        spec_id: Option<crate::contracts::ids::SpecId>,
        /// Whether the requested task exists on the active run.
        task_exists: bool,
        /// Whether the requested task is completed.
        task_completed: bool,
    },
    /// Matched a terminal `RunTombstoneRecord` supplied by [`DepRuntimeLookup`].
    Tombstone {
        /// Whether the tombstone was cleared or superseded by a cleared run.
        cleared: bool,
        /// Task completion outcome when not cleared.
        task_outcome: Result<(), AcddError>,
    },
    /// Matched a committed or disk archive specification document.
    ArchivedSpec {
        /// Archive relative path.
        rel_path: String,
        /// Whether the archive document is `completed`.
        completed_doc: bool,
        /// Whether the requested task exists in the archive.
        task_exists: bool,
        /// Whether the requested task is `completed` in the archive.
        task_completed: bool,
    },
    /// No matching run, spec, tombstone, or archive was found.
    NotFound,
}

fn archived_resolution(
    parsed: &SpecDocument,
    rel_posix: String,
    task_sel: Option<&str>,
) -> DepTargetResolution {
    let completed_doc = is_completed_archive_doc(parsed);
    let (task_exists, task_completed) = match task_sel {
        Some(t_ref) => match parsed.item_status(t_ref) {
            Some(status) => (true, status == SpecStatus::Completed),
            None => (false, false),
        },
        None => (true, true),
    };
    DepTargetResolution::ArchivedSpec {
        rel_path: rel_posix,
        completed_doc,
        task_exists,
        task_completed,
    }
}

/// Workspace slice a dependency target is resolved against.
pub struct DepScope<'a> {
    /// Workspace checkout root.
    pub ws_path: &'a Path,
    /// Spec collections of that workspace.
    pub collections: &'a BTreeMap<String, SpecConfig>,
    /// Preloaded active specs, when available.
    pub active_specs: Option<&'a [SpecDocument]>,
    /// Preloaded archived specs, when available.
    pub archived_specs: Option<&'a BTreeMap<String, (String, SpecDocument)>>,
}

/// Resolve an external `depends_on` target across [`DepRuntimeLookup`], active specs, and archives.
pub fn resolve_dep_target(
    scope: DepScope<'_>,
    overlay: &dyn DepRuntimeLookup,
    run_sel: &str,
    task_sel: Option<&str>,
    dep_label: &str,
    run_checkout: Option<&Path>,
) -> Result<DepTargetResolution, AcddError> {
    if let Some(res) = overlay.resolve_active_run_dep(
        scope.ws_path,
        scope.collections,
        run_sel,
        task_sel,
        run_checkout,
    )? {
        return Ok(match res {
            RuntimeDepResolution::ActiveRun {
                run_id,
                spec_id,
                task_exists,
                task_completed,
            } => DepTargetResolution::ActiveRun {
                run_id,
                spec_id,
                task_exists,
                task_completed,
            },
            RuntimeDepResolution::Tombstone {
                cleared,
                task_outcome,
            } => DepTargetResolution::Tombstone {
                cleared,
                task_outcome,
            },
        });
    }

    if let Some(target_doc) = scope
        .active_specs
        .and_then(|specs| specs.iter().find(|s| s.id == run_sel))
    {
        let cancelled = target_doc.status == SpecStatus::Cancelled;
        let task_exists =
            task_sel.is_none_or(|item_ref| target_doc.item_status(item_ref).is_some());
        return Ok(DepTargetResolution::ActiveSpec {
            cancelled,
            task_exists,
        });
    }

    if let Some(res) = overlay.resolve_tombstone_dep(
        scope.ws_path,
        scope.collections,
        run_sel,
        task_sel,
        dep_label,
    )? {
        return Ok(match res {
            RuntimeDepResolution::ActiveRun {
                run_id,
                spec_id,
                task_exists,
                task_completed,
            } => DepTargetResolution::ActiveRun {
                run_id,
                spec_id,
                task_exists,
                task_completed,
            },
            RuntimeDepResolution::Tombstone {
                cleared,
                task_outcome,
            } => DepTargetResolution::Tombstone {
                cleared,
                task_outcome,
            },
        });
    }

    resolve_archived_dep(&scope, run_sel, task_sel)
}

/// Resolve `run_sel` among `scope`'s archived specs: the preloaded archive map when present, else an archive scan.
fn resolve_archived_dep(
    scope: &DepScope<'_>,
    run_sel: &str,
    task_sel: Option<&str>,
) -> Result<DepTargetResolution, AcddError> {
    if let Some(preloaded) = scope.archived_specs {
        return Ok(preloaded
            .get(run_sel)
            .map_or(DepTargetResolution::NotFound, |(path, doc)| {
                archived_resolution(doc, path.clone(), task_sel)
            }));
    }

    let mut scratch_warnings = Vec::new();
    if let Some(found) = crate::spec::discovery::archive::visit_archived_specs(
        scope.ws_path,
        scope.collections,
        false,
        None,
        &mut scratch_warnings,
        |col_name, rel_posix, _placement, raw| {
            let owning = scope
                .collections
                .get_key_value(col_name)
                .map(|(k, v)| (k.as_str(), v));
            let parsed = match crate::spec::document::parse_spec_with_collections(
                raw,
                owning,
                scope.collections,
            ) {
                Ok(parsed) => parsed,
                Err(_) => return None,
            };
            if parsed.id != run_sel {
                return None;
            }
            Some(archived_resolution(&parsed, rel_posix, task_sel))
        },
    )? {
        return Ok(found);
    }
    if !scratch_warnings.is_empty() {
        let joined = scratch_warnings.join("; ");
        let code = if joined.contains("HEAD") {
            ErrorCode::ExternalGitDrift
        } else {
            ErrorCode::SpecSchemaInvalid
        };
        return Err(AcddError::new(code, joined));
    }

    Ok(DepTargetResolution::NotFound)
}

/// Admits or rejects a resolved external dependency target.
pub(super) fn check_dep_target(
    resolution: DepTargetResolution,
    trimmed: &str,
    run_sel: &str,
    task_sel: Option<&str>,
) -> Result<(), AcddError> {
    let unknown_item = |t_ref: &str, location: String| {
        dep_syntax_err(format!(
            "dependency '{trimmed}' references unknown item '{t_ref}' in {location}"
        ))
    };
    match resolution {
        DepTargetResolution::ActiveSpec {
            cancelled: true, ..
        } => Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("dependency '{trimmed}' targets cancelled spec '{run_sel}'"),
        )),
        DepTargetResolution::ActiveSpec { task_exists, .. } => match task_sel {
            Some(t_ref) if !task_exists => Err(unknown_item(t_ref, format!("spec '{run_sel}'"))),
            _ => Ok(()),
        },
        DepTargetResolution::ActiveRun {
            run_id,
            task_exists,
            ..
        } => match task_sel {
            Some(t_ref) if !task_exists => {
                Err(unknown_item(t_ref, format!("active run '{run_id}'")))
            }
            _ => Ok(()),
        },
        DepTargetResolution::Tombstone { cleared: true, .. } => Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("dependency '{trimmed}' targets cleared run (terminal_status='cleared')"),
        )),
        DepTargetResolution::Tombstone { task_outcome, .. } => task_outcome,
        DepTargetResolution::ArchivedSpec {
            rel_path,
            completed_doc: false,
            ..
        } => Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("dependency '{trimmed}' targets non-completed archive '{rel_path}'"),
        )),
        DepTargetResolution::ArchivedSpec {
            rel_path,
            task_exists,
            task_completed,
            ..
        } => match task_sel {
            Some(t_ref) if !task_exists => {
                Err(unknown_item(t_ref, format!("archive '{rel_path}'")))
            }
            Some(t_ref) if !task_completed => Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!("dependency '{trimmed}' task '{t_ref}' is not completed"),
            )),
            _ => Ok(()),
        },
        DepTargetResolution::NotFound => Err(dep_syntax_err(format!(
            "dependency '{trimmed}' target '{run_sel}' was not found"
        ))),
    }
}
