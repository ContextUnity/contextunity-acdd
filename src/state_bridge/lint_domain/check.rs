use super::super::common::{code_provider_for, resolve_worktree_adapter};
use super::super::diff_paths::{collect_active_diff_paths, collect_staged_diff_paths};
use super::common::LintDomainProvider;
use acdd_code::scanner::ScanReport;
use acdd_core::config::Adapter;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::code_client::{
    CodeProviderClient, CodeRequest, CodeResponse, DomainCheckSpecWire, EffectiveAdapterWire,
    LintCheckParamsWire,
};
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};
use anyhow::Result;
use serde_json::Value;
use std::path::Path;

fn parse_lint_check_params(params: &Value) -> Result<LintCheckParamsWire> {
    if params.is_null() {
        return Ok(LintCheckParamsWire::default());
    }
    serde_json::from_value(params.clone()).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid lint.lint parameters: {err}"),
        )
        .into()
    })
}

/// Forwards index refresh to `acdd-code` over [`CodeRequest::RefreshWorktreeIndex`].
pub(crate) fn ensure_fresh_worktree_index(
    worktree: &Path,
    db: &Path,
    adapter: &Adapter,
    _adapter_path: Option<&Path>,
    _pre_scan: Option<&ScanReport>,
    explicit_db: bool,
) -> Result<()> {
    let client =
        super::super::common::SubprocessCodeProvider::new(worktree.to_path_buf(), db.to_path_buf());
    match client.call(&CodeRequest::RefreshWorktreeIndex {
        adapter: EffectiveAdapterWire::from_adapter(adapter),
        explicit_db,
    })? {
        CodeResponse::RefreshWorktreeIndex { .. } => Ok(()),
        other => anyhow::bail!("unexpected refresh_worktree_index response: {other:?}"),
    }
}

impl LintDomainProvider {
    fn call_lint_rpc(
        &self,
        params: &Value,
        req: &DomainCheckReq,
        freshness: bool,
    ) -> Result<CodeResponse> {
        let wire_params = parse_lint_check_params(params)?;
        let adapter = EffectiveAdapterWire::from_adapter(&resolve_worktree_adapter(
            &self.root,
            &req.worktree,
            &self.config,
        )?);
        let client = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        let rpc = if freshness {
            CodeRequest::ObserveFreshness {
                spec: DomainCheckSpecWire::LintLint(wire_params),
                adapter,
                req: req.clone(),
            }
        } else {
            CodeRequest::RunDomainCheck {
                spec: DomainCheckSpecWire::LintLint(wire_params),
                adapter,
                req: req.clone(),
            }
        };
        Ok(client.call(&rpc)?)
    }

    pub(super) fn observe_lint_freshness(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<FreshnessObservation> {
        match self.call_lint_rpc(params, req, true)? {
            CodeResponse::FreshnessObservation(obs) => Ok(obs),
            other => anyhow::bail!("unexpected lint.lint freshness response: {other:?}"),
        }
    }

    pub(super) fn run_lint_check(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        match self.call_lint_rpc(params, req, false)? {
            CodeResponse::DomainCheckOutcome(outcome) => Ok(outcome),
            other => anyhow::bail!("unexpected lint.lint response: {other:?}"),
        }
    }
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
    allow_obj: &acdd_code::lint_contract::LintAllowFile,
) -> Result<()> {
    acdd_core::fs::atomic::atomic_write(
        &root.join(rel_path),
        allow_obj.to_yaml()?.as_bytes(),
        false,
    )?;
    Ok(())
}
