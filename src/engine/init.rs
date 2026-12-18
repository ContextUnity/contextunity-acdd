//! Workspace initialization (`acdd init`, `acdd guide init`): the only guide-adjacent file writer.

use acdd_core::config::load_adapter;
use acdd_core::git::git_command;
use acdd_core::subsystems::SubsystemId;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

/// Canonical `acdd.yaml` template.
pub(crate) const TEMPLATE: &str = "\
preset: full
roots:
  - .
ignore:
  - target
  - node_modules
  - .venv
  - .git
specs:
  milestones:
    path: docs/milestones
    prefixes: [AC]
    digits: 3
  plans:
    path: docs/plans
    prefixes: [PLAN]
    digits: 3
workflows_dirs:
  - .acdd/workflows
state_db: .acdd/state.sqlite
retain_traces: 20
";

/// Canonical `.gitignore` block ensuring `.acdd/workflows/**`, `.acdd/specs/**`, `.acdd/lint/**`, and `frameworks/**` remain tracked while runtime state/locks/traces stay ignored.
const CANONICAL_GITIGNORE_BLOCK: &str = "\
/.worktrees/
!/.acdd/
!/.acdd/workflows/
!/.acdd/workflows/**
!/.acdd/specs/
!/.acdd/specs/**
!/.acdd/lint/
!/.acdd/lint/**
!/.acdd/frameworks/
!/.acdd/frameworks/**
.acdd/*.sqlite*
.acdd/*.lock
.acdd/*.log
.acdd/*.json
.acdd/*.jsonl
.acdd/reports/
.acdd/run/
.acdd/tmp/";

/// Initialize `acdd.yaml`, `.acdd/workflows/default.yaml` (`inherit: code` or `inherit: base`), and canonical `.gitignore` block.
pub(crate) fn initialize(root: &Path, force: bool) -> Result<Value> {
    let acdd_yaml = root.join(acdd_core::config::ACDD_CONFIG_FILE);
    let workflow_yaml = root.join(".acdd/workflows/default.yaml");

    if acdd_yaml.exists() && workflow_yaml.exists() && !force {
        bail!("acdd.yaml and .acdd/workflows/default.yaml already exist; pass --force to replace");
    }

    let mut wrote_config = false;
    if !acdd_yaml.exists() || force {
        acdd_core::fs::atomic::atomic_write(&acdd_yaml, TEMPLATE.as_bytes(), false)?;
        wrote_config = true;
    }

    let adapter = load_adapter(root, Some(&acdd_yaml))?;
    let code_enabled = adapter.modules.is_subsystem_enabled(SubsystemId::Code);
    let inherit = if code_enabled { "code" } else { "base" };
    let workflow_content = format!(
        "version: 2\ninherit: {inherit}\n\n# Bind abstract command slots (`test`, `build_check`, `verify_all`) for your project:\n# commands:\n#   test: \"cargo test --lib {{test_filter}}\"\n#   build_check: \"cargo clippy --workspace --all-targets -- -D warnings && cargo test --lib\"\n#   verify_all: \"cargo test --workspace\"\n"
    );

    let mut wrote_workflow = false;
    if !workflow_yaml.exists() || force {
        if let Some(parent) = workflow_yaml.parent() {
            fs::create_dir_all(parent)?;
        }
        acdd_core::fs::atomic::atomic_write(&workflow_yaml, workflow_content.as_bytes(), false)?;
        wrote_workflow = true;
    }

    let gitignore_path = root.join(".gitignore");
    let existing_gitignore = if gitignore_path.exists() {
        fs::read_to_string(&gitignore_path)?
    } else {
        String::new()
    };
    let updated_gitignore = upsert_canonical_gitignore(&existing_gitignore);
    if updated_gitignore != existing_gitignore || !gitignore_path.exists() {
        acdd_core::fs::atomic::atomic_write(&gitignore_path, updated_gitignore.as_bytes(), false)?;
    }

    let mut git_check_ignore_verified = false;
    if root.join(".git").exists() {
        let ignored_state = git_command(root, &["check-ignore", "-q", ".acdd/state.sqlite"])?
            .status
            .success();
        let ignored_workflow = git_command(
            root,
            &["check-ignore", "-q", ".acdd/workflows/default.yaml"],
        )?
        .status
        .success();
        if !ignored_state {
            bail!(
                "GITIGNORE_VERIFICATION_FAILED: .gitignore did not ignore .acdd/state.sqlite; check repository ignore rules"
            );
        }
        if ignored_workflow {
            bail!("GITIGNORE_VERIFICATION_FAILED: .gitignore must not ignore .acdd/workflows/default.yaml");
        }
        git_check_ignore_verified = true;
    }

    Ok(json!({
        "root": root,
        "config_path": acdd_yaml,
        "workflow_path": workflow_yaml,
        "inherit": inherit,
        "created_config": wrote_config,
        "created_workflow": wrote_workflow,
        "gitignore_path": gitignore_path,
        "git_check_ignore_verified": git_check_ignore_verified,
    }))
}

/// Insert or replace the canonical `.acdd/` `.gitignore` block idempotently.
fn upsert_canonical_gitignore(existing: &str) -> String {
    let block_lines: Vec<&str> = CANONICAL_GITIGNORE_BLOCK.lines().collect();
    let legacy_or_managed = |line: &str| {
        let trimmed = line.trim();
        matches!(
            trimmed,
            ".acdd" | ".acdd/" | "/.acdd" | "/.acdd/" | "/.worktrees/" | ".worktrees/"
        ) || block_lines.contains(&trimmed)
    };

    let mut kept: Vec<&str> = Vec::new();
    for line in existing.lines() {
        if !legacy_or_managed(line) {
            kept.push(line);
        }
    }
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }

    let mut out = String::new();
    if !kept.is_empty() {
        out.push_str(&kept.join("\n"));
        out.push_str("\n\n");
    }
    out.push_str(CANONICAL_GITIGNORE_BLOCK);
    out.push('\n');
    out
}
