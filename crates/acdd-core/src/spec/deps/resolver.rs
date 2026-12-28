//! Workspace-cached external dependency resolver and validation diagnostics.

use super::resolution::{
    check_dep_target, dep_syntax_err, parse_dep_syntax, resolve_dep_target, DepScope,
    ParsedDepSyntax,
};
use crate::config::{load_checkout_adapter, Adapter, SpecConfig};
use crate::contracts::ids::TaskRef;
use crate::errors::{AcddError, ErrorCode, DIAG_ITEM_DEPENDENCY_UNKNOWN};
use crate::fs::workspace_paths::canonical_root;
use crate::spec::discovery::archive::collect_archived_specs;
use crate::spec::discovery::repos::{resolve_linked_workspace_root, resolve_spec_repositories};
use crate::spec::discovery::workspace::collect_workspace_specs;
use crate::spec::document::SpecDocument;
use crate::spec::overlay::DepRuntimeLookup;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Diagnostic emitted by [`super::validate_spec_dependencies`].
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
    pub(super) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            diag_code: code.as_str(),
            message: message.into(),
        }
    }

    pub(super) fn from_err(err: &AcddError, message: impl Into<String>) -> Self {
        Self {
            code: err.code,
            diag_code: static_dep_diag_code(err),
            message: message.into(),
        }
    }

    pub(super) fn with_diag_code(mut self, diag_code: &'static str) -> Self {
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
pub(super) struct ExternalDepResolver<'a> {
    adapter: &'a Adapter,
    overlay: &'a dyn DepRuntimeLookup,
    doc: &'a SpecDocument,
    active_specs: &'a [SpecDocument],
    pub(super) linked_workspaces: BTreeMap<String, PathBuf>,
    spec_repos: BTreeMap<String, PathBuf>,
    local_checkout: PathBuf,
    local_primary: PathBuf,
    workspaces: BTreeMap<String, ValidationWorkspace>,
}

impl<'a> ExternalDepResolver<'a> {
    pub(super) fn new(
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
    pub(super) fn validate(&mut self, trimmed: &str, require_task: bool) -> Result<(), AcddError> {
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
    pub(super) fn check_item_dep(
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
