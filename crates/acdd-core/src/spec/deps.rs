//! Static dependency syntax parsing, target resolution, and cycle validation (`INV-SINGLE-OWNER`).

use crate::config::load_checkout_adapter;
use crate::config::{Adapter, SpecConfig};
use crate::contracts::ids::{SpecId, TaskRef};
use crate::errors::{AcddError, ErrorCode, DIAG_ITEM_DEPENDENCY_UNKNOWN};
use crate::fs::workspace_paths::canonical_root;
use crate::spec::discovery::archive::{collect_archived_specs, is_completed_archive_doc};
use crate::spec::discovery::repos::{resolve_linked_workspace_root, resolve_spec_repositories};
use crate::spec::discovery::workspace::collect_workspace_specs;
use crate::spec::document::{is_safe_path_segment_id, SpecDocument, SpecStatus};
use crate::spec::overlay::{DepRuntimeLookup, RuntimeDepResolution};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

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

fn dep_syntax_err(msg: impl Into<String>) -> AcddError {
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
    /// Matched an active `Run` supplied by [`SpecRuntimeOverlay`].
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
    /// Matched a terminal `RunTombstoneRecord` supplied by [`SpecRuntimeOverlay`].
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

/// Resolve an external `depends_on` target across [`SpecRuntimeOverlay`], active specs, and archives.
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
        |col_name, rel_posix, raw| {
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

/// Diagnostic emitted by [`validate_spec_dependencies`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepValidationIssue {
    /// Error code classifying the dependency violation.
    pub code: ErrorCode,
    /// Stable diagnostic code (`ITEM_DEPENDENCY_UNKNOWN` when applicable, else `code.as_str()`).
    pub diag_code: &'static str,
    /// Human-readable description of the violation.
    pub message: String,
}

impl DepValidationIssue {
    fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            diag_code: code.as_str(),
            message: message.into(),
        }
    }

    fn from_err(err: &AcddError, message: impl Into<String>) -> Self {
        Self {
            code: err.code,
            diag_code: static_dep_diag_code(err),
            message: message.into(),
        }
    }

    fn with_diag_code(mut self, diag_code: &'static str) -> Self {
        self.diag_code = diag_code;
        self
    }
}

fn static_dep_diag_code(err: &AcddError) -> &'static str {
    if err.effective_diag_code() == DIAG_ITEM_DEPENDENCY_UNKNOWN {
        DIAG_ITEM_DEPENDENCY_UNKNOWN
    } else {
        err.code.as_str()
    }
}

struct ValidationWorkspace {
    path: PathBuf,
    collections: BTreeMap<String, SpecConfig>,
    active: Vec<SpecDocument>,
    archived: BTreeMap<String, (String, SpecDocument)>,
    checkout_scoped: bool,
}

/// Resolves external `depends_on` references of one spec, loading each target workspace once.
struct ExternalDepResolver<'a> {
    adapter: &'a Adapter,
    overlay: &'a dyn DepRuntimeLookup,
    doc: &'a SpecDocument,
    active_specs: &'a [SpecDocument],
    linked_workspaces: BTreeMap<String, PathBuf>,
    spec_repos: BTreeMap<String, PathBuf>,
    local_checkout: PathBuf,
    local_primary: PathBuf,
    workspaces: BTreeMap<String, ValidationWorkspace>,
}

impl<'a> ExternalDepResolver<'a> {
    fn new(
        root: &Path,
        adapter: &'a Adapter,
        overlay: &'a dyn DepRuntimeLookup,
        doc: &'a SpecDocument,
        active_specs: &'a [SpecDocument],
    ) -> Self {
        let local_checkout = canonical_root(root).unwrap_or_else(|_| root.to_path_buf()); // allow-discard: fall back to raw path if canonicalization fails
        let local_primary = crate::git::primary_worktree_root(&local_checkout)
            .unwrap_or_else(|| local_checkout.clone());
        Self {
            adapter,
            overlay,
            doc,
            active_specs,
            linked_workspaces: adapter
                .linked_workspaces
                .iter()
                .map(|lw| (lw.name.clone(), lw.path.clone()))
                .collect(),
            spec_repos: resolve_spec_repositories(root, doc),
            local_checkout,
            local_primary,
            workspaces: BTreeMap::new(),
        }
    }

    fn load_workspace(&self, alias: &str, trimmed: &str) -> Result<ValidationWorkspace, AcddError> {
        let ws_path = if alias.is_empty() {
            self.local_checkout.clone()
        } else {
            resolve_linked_workspace_root(
                alias,
                trimmed,
                &self.linked_workspaces,
                &self.spec_repos,
            )?
        };
        let is_primary = ws_path == self.local_checkout;
        let collections = if is_primary {
            self.adapter.specs.clone()
        } else {
            load_checkout_adapter(&ws_path)?.specs
        };
        let active = if is_primary {
            self.active_specs.to_vec()
        } else {
            let scan = collect_workspace_specs(&ws_path, &collections);
            if let Some(first_err) = scan.errors.into_iter().next() {
                return Err(AcddError::new(first_err.code, first_err.message));
            }
            scan.specs.into_iter().map(|s| s.doc).collect()
        };
        let (archives, _) = collect_archived_specs(&ws_path, &collections, false, None)?;
        let checkout_scoped = !alias.is_empty()
            && crate::git::primary_worktree_root(&ws_path).as_deref() == Some(&self.local_primary);
        Ok(ValidationWorkspace {
            path: ws_path,
            collections,
            active,
            archived: archives
                .into_iter()
                .map(|(_, path, doc)| (doc.id.clone(), (path, doc)))
                .collect(),
            checkout_scoped,
        })
    }

    /// Validates one external dependency reference against its target workspace.
    fn validate(&mut self, trimmed: &str, require_task: bool) -> Result<(), AcddError> {
        let parsed = parse_dep_syntax(trimmed, &BTreeSet::new())?;
        let (alias, _) = trimmed.split_once('/').unwrap_or(("", trimmed));
        if !self.workspaces.contains_key(alias) {
            let workspace = self.load_workspace(alias, trimmed)?;
            self.workspaces.insert(alias.to_owned(), workspace);
        }
        let workspace = &self.workspaces[alias];
        let ws_path = &workspace.path;

        let (run_sel, task_sel) = match parsed {
            ParsedDepSyntax::LocalSpec {
                spec_id,
                task_ref,
                item_ref,
            }
            | ParsedDepSyntax::LinkedSpec {
                spec_id,
                task_ref,
                item_ref,
                ..
            } => {
                let target_ref = task_ref.or(item_ref);
                if require_task && target_ref.is_none() {
                    return Err(dep_syntax_err(format!(
                        "task dependency '{trimmed}' must specify ':<task_ref>' or '#<item_ref>'"
                    )));
                }
                (spec_id, target_ref)
            }
            ParsedDepSyntax::LocalTask(task_ref) => {
                return Err(dep_syntax_err(format!(
                    "unexpected local task dependency '{task_ref}' in '{trimmed}'"
                )));
            }
        };

        let self_spec_id = self.doc.id.as_str();
        if *ws_path == self.local_checkout && run_sel.as_str() == self_spec_id {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("spec '{self_spec_id}' cannot depend on itself via '{trimmed}'"),
            ));
        }

        let resolution = resolve_dep_target(
            DepScope {
                ws_path,
                collections: &workspace.collections,
                active_specs: Some(&workspace.active),
                archived_specs: Some(&workspace.archived),
            },
            self.overlay,
            run_sel.as_str(),
            task_sel.as_deref(),
            trimmed,
            workspace.checkout_scoped.then_some(ws_path.as_path()),
        )?;
        check_dep_target(resolution, trimmed, run_sel.as_str(), task_sel.as_deref())
    }

    /// Validates one item `depends_on` entry; `Ok(true)` marks an edge to a local item.
    fn check_item_dep(
        &mut self,
        kind: &str,
        item_ref: &str,
        trimmed: &str,
        local_item_refs: &BTreeSet<&str>,
    ) -> Result<bool, DepValidationIssue> {
        let invalid_entry = |message: String| {
            DepValidationIssue::new(ErrorCode::SpecSchemaInvalid, message)
                .with_diag_code(DIAG_ITEM_DEPENDENCY_UNKNOWN)
        };
        if trimmed.is_empty() {
            return Err(invalid_entry(format!(
                "{kind} '{item_ref}' has an empty depends_on entry"
            )));
        }
        if trimmed.contains([':', '#', '/', '\\'])
            || trimmed.contains(char::is_whitespace)
            || trimmed.contains("..")
        {
            let require_item = trimmed.contains([':', '#']);
            return self
                .validate(trimmed, require_item)
                .map(|()| false)
                .map_err(|err| DepValidationIssue::from_err(&err, err.to_string()));
        }
        if let Err(err) = TaskRef::new(trimmed) {
            return Err(invalid_entry(format!(
                "{kind} '{item_ref}' depends_on '{trimmed}' is invalid: {err}"
            )));
        }
        if trimmed == item_ref {
            return Err(DepValidationIssue::new(
                ErrorCode::SpecSchemaInvalid,
                format!("{kind} '{item_ref}' cannot depend on itself"),
            ));
        }
        if local_item_refs.contains(trimmed) {
            return Ok(true);
        }
        self.validate(trimmed, false).map(|()| false).map_err(|err| {
            DepValidationIssue::from_err(
                &err,
                format!(
                    "{kind} '{item_ref}' depends on unknown local item or external spec '{trimmed}': {err}"
                ),
            )
        })
    }
}

/// Admits or rejects a resolved external dependency target.
fn check_dep_target(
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

/// Kahn topological sort over local item edges; `true` when some item is never released.
fn local_dag_has_cycle(adj: &BTreeMap<&str, Vec<&str>>) -> bool {
    let mut indegree: BTreeMap<&str, usize> = adj.keys().map(|&k| (k, 0)).collect();
    for &nxt in adj.values().flatten() {
        *indegree.entry(nxt).or_insert(0) += 1;
    }
    let mut queue: VecDeque<&str> = indegree
        .iter()
        .filter(|(_, &deg)| deg == 0)
        .map(|(&k, _)| k)
        .collect();
    let mut visited = 0usize;
    while let Some(cur) = queue.pop_front() {
        visited += 1;
        for &nxt in adj.get(cur).into_iter().flatten() {
            if let Some(deg) = indegree.get_mut(nxt) {
                *deg -= 1;
                if *deg == 0 {
                    queue.push_back(nxt);
                }
            }
        }
    }
    visited != adj.len()
}

/// Validate intra-spec task DAG (`unknown local task_ref`, self-dependency, and cycles)
/// plus external task and spec-level `depends_on` references using `overlay`.
pub fn validate_spec_dependencies(
    root: &Path,
    adapter: &Adapter,
    overlay: &dyn DepRuntimeLookup,
    doc: &SpecDocument,
    active_specs: &[SpecDocument],
) -> Vec<DepValidationIssue> {
    let mut issues = Vec::new();
    let mut resolver = ExternalDepResolver::new(root, adapter, overlay, doc, active_specs);

    // 1. Validate intra-spec item/task DAG and external item.depends_on entries.
    let all_items: Vec<(&str, &[String], &str)> = doc
        .tasks
        .iter()
        .map(|t| (t.task_ref.as_str(), t.depends_on.as_slice(), "task"))
        .chain(doc.items.values().flatten().map(|item| {
            (
                item.item_ref.as_str(),
                item.depends_on.as_slice(),
                item.item.as_str(),
            )
        }))
        .collect();
    let local_item_refs: BTreeSet<&str> = all_items.iter().map(|&(r, _, _)| r).collect();
    let mut adj: BTreeMap<&str, Vec<&str>> =
        local_item_refs.iter().map(|&r| (r, Vec::new())).collect();
    for &(item_ref, deps, kind) in &all_items {
        for dep_raw in deps {
            let trimmed = dep_raw.trim();
            match resolver.check_item_dep(kind, item_ref, trimmed, &local_item_refs) {
                Ok(true) => adj.entry(trimmed).or_default().push(item_ref),
                Ok(false) => {}
                Err(issue) => issues.push(issue),
            }
        }
    }
    if local_dag_has_cycle(&adj) {
        issues.push(DepValidationIssue::new(
            ErrorCode::SpecSchemaInvalid,
            format!("spec '{}' task dependency graph contains a cycle", doc.id),
        ));
    }

    // 2. Validate spec-level `doc.depends_on` entries and cross-spec cycles.
    for dep_raw in &doc.depends_on {
        let trimmed = dep_raw.trim();
        if trimmed.is_empty() {
            issues.push(
                DepValidationIssue::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!("spec '{}' has an empty depends_on entry", doc.id),
                )
                .with_diag_code(DIAG_ITEM_DEPENDENCY_UNKNOWN),
            );
        } else if let Err(err) = resolver.validate(trimmed, false) {
            issues.push(DepValidationIssue::from_err(&err, err.to_string()));
        }
    }

    if has_cross_spec_cycle(root, &resolver.linked_workspaces, doc, active_specs) {
        issues.push(DepValidationIssue::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "spec '{}' depends_on forms a cross-spec dependency cycle",
                doc.id
            ),
        ));
    }

    issues
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct DepGraphNode {
    ws_root: PathBuf,
    spec_id: crate::contracts::ids::SpecId,
    task_ref: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DfsColor {
    Visiting,
    Visited,
}

struct WsGraphEntry {
    linked_workspaces: BTreeMap<String, PathBuf>,
    specs: BTreeMap<String, SpecDocument>,
}

fn parse_dep_node(
    current_ws: &Path,
    ws_linked: &BTreeMap<String, PathBuf>,
    spec_repos: &BTreeMap<String, PathBuf>,
    default_spec: &SpecDocument,
    raw: &str,
    allow_bare_task: bool,
) -> Option<DepGraphNode> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (target_ws, target_str, allow_bare) =
        if let Some((ws_alias, rest)) = trimmed.split_once('/') {
            let resolved =
                resolve_linked_workspace_root(ws_alias, trimmed, ws_linked, spec_repos).ok()?; // allow-discard: unresolved alias returns None to caller
            let canon = canonical_root(&resolved).unwrap_or(resolved); // allow-discard: fall back to uncanonicalized workspace path
            (canon, rest.trim(), false)
        } else {
            (current_ws.to_path_buf(), trimmed, allow_bare_task)
        };
    if target_str.is_empty() {
        return None;
    }
    if let Some((spec_part, item_part)) = target_str
        .split_once(':')
        .or_else(|| target_str.split_once('#'))
    {
        let s = spec_part.trim();
        let t = item_part.trim();
        if s.is_empty() || t.is_empty() {
            return None;
        }
        Some(DepGraphNode {
            ws_root: target_ws,
            spec_id: crate::contracts::ids::SpecId::new(s).ok()?,
            task_ref: Some(t.to_owned()),
        })
    } else if allow_bare && default_spec.item_status(target_str).is_some() {
        Some(DepGraphNode {
            ws_root: target_ws,
            spec_id: crate::contracts::ids::SpecId::new(&default_spec.id).ok()?,
            task_ref: Some(target_str.to_owned()),
        })
    } else {
        Some(DepGraphNode {
            ws_root: target_ws,
            spec_id: crate::contracts::ids::SpecId::new(target_str).ok()?,
            task_ref: None,
        })
    }
}

fn ensure_ws_graph_entry<'a>(
    ws_cache: &'a mut BTreeMap<PathBuf, WsGraphEntry>,
    ws_root: &Path,
) -> Option<&'a WsGraphEntry> {
    if !ws_cache.contains_key(ws_root) {
        let adapter = load_checkout_adapter(ws_root).ok()?; // allow-discard: unreadable linked checkout skips cycle graph entry
        let linked = adapter
            .linked_workspaces
            .into_iter()
            .map(|lw| (lw.name, lw.path))
            .collect();
        let scan = collect_workspace_specs(ws_root, &adapter.specs);
        let mut specs = BTreeMap::new();
        for s in scan.specs {
            specs.insert(s.doc.id.clone(), s.doc);
        }
        ws_cache.insert(
            ws_root.to_path_buf(),
            WsGraphEntry {
                linked_workspaces: linked,
                specs,
            },
        );
    }
    ws_cache.get(ws_root)
}

fn has_cross_spec_cycle(
    primary_root: &Path,
    linked_workspaces: &BTreeMap<String, PathBuf>,
    doc: &SpecDocument,
    active_specs: &[SpecDocument],
) -> bool {
    let primary_key = canonical_root(primary_root).unwrap_or_else(|_| primary_root.to_path_buf()); // allow-discard: fall back to raw path for cycle key
    let mut primary_specs = BTreeMap::new();
    for s in active_specs {
        primary_specs.insert(s.id.clone(), s.clone());
    }
    primary_specs.insert(doc.id.clone(), doc.clone());

    let mut ws_cache: BTreeMap<PathBuf, WsGraphEntry> = BTreeMap::new();
    ws_cache.insert(
        primary_key.clone(),
        WsGraphEntry {
            linked_workspaces: linked_workspaces.clone(),
            specs: primary_specs,
        },
    );

    let mut color: BTreeMap<DepGraphNode, DfsColor> = BTreeMap::new();
    let mut stack: Vec<DepGraphNode> = Vec::new();

    fn dfs(
        node: DepGraphNode,
        ws_cache: &mut BTreeMap<PathBuf, WsGraphEntry>,
        color: &mut BTreeMap<DepGraphNode, DfsColor>,
        stack: &mut Vec<DepGraphNode>,
    ) -> bool {
        if let Some(&c) = color.get(&node) {
            if c == DfsColor::Visiting {
                if let Some(pos) = stack.iter().position(|n| n == &node) {
                    let cycle_slice = &stack[pos..];
                    let first = &cycle_slice[0];
                    if cycle_slice
                        .iter()
                        .any(|n| (&n.ws_root, &n.spec_id) != (&first.ws_root, &first.spec_id))
                    {
                        return true;
                    }
                }
            }
            return false;
        }
        color.insert(node.clone(), DfsColor::Visiting);
        stack.push(node.clone());

        let loaded = ensure_ws_graph_entry(ws_cache, &node.ws_root).and_then(|entry| {
            entry
                .specs
                .get(node.spec_id.as_str())
                .cloned()
                .map(|spec_doc| (entry.linked_workspaces.clone(), spec_doc))
        });
        if let Some((ws_linked, spec_doc)) = loaded {
            for next in collect_dep_graph_neighbors(&node, &ws_linked, &spec_doc) {
                if dfs(next, ws_cache, color, stack) {
                    return true;
                }
            }
        }

        stack.pop();
        color.insert(node, DfsColor::Visited);
        false
    }

    fn collect_dep_graph_neighbors(
        node: &DepGraphNode,
        ws_linked: &BTreeMap<String, PathBuf>,
        spec_doc: &SpecDocument,
    ) -> Vec<DepGraphNode> {
        let repos = resolve_spec_repositories(&node.ws_root, spec_doc);
        let mut neighbors: Vec<DepGraphNode> = spec_doc
            .depends_on
            .iter()
            .filter_map(|raw| {
                parse_dep_node(&node.ws_root, ws_linked, &repos, spec_doc, raw, false)
            })
            .collect();
        let matching_deps: Vec<&[String]> = match &node.task_ref {
            Some(t_ref) => spec_doc.item_depends_on(t_ref).into_iter().collect(),
            None => spec_doc
                .tasks
                .iter()
                .map(|t| t.depends_on.as_slice())
                .chain(
                    spec_doc
                        .items
                        .values()
                        .flatten()
                        .map(|item| item.depends_on.as_slice()),
                )
                .collect(),
        };
        for raw in matching_deps.into_iter().flatten() {
            if let Some(target) =
                parse_dep_node(&node.ws_root, ws_linked, &repos, spec_doc, raw, true)
            {
                neighbors.push(target);
            }
        }
        neighbors
    }

    let Ok(doc_spec_id) = crate::contracts::ids::SpecId::new(&doc.id) else {
        return false;
    };
    let mut seeds = vec![DepGraphNode {
        ws_root: primary_key.clone(),
        spec_id: doc_spec_id.clone(),
        task_ref: None,
    }];
    for item_ref in doc.all_item_refs() {
        seeds.push(DepGraphNode {
            ws_root: primary_key.clone(),
            spec_id: doc_spec_id.clone(),
            task_ref: Some(item_ref.to_owned()),
        });
    }

    for seed in seeds {
        if dfs(seed, &mut ws_cache, &mut color, &mut stack) {
            return true;
        }
    }
    false
}
