//! `acdd hook pre-tool`: read-only PreToolUse transport over the pure protocol, matcher, shell, and decision modules.
//!
//! Hot path: no SQLite writes, no rebuilds, no blocking locks, no subprocess of its own (linked worktrees resolve
//! their primary root from `.git`/`commondir` files), and every failure (malformed envelope, unknown tool, missing
//! index) allows silently.

mod decision;
mod install;
mod matchers;
mod protocol;
mod shell;

use acdd_core::config::hooks::{HookMode, ToolMatcherKind as Kind};
use acdd_core::config::{Adapter, ACDD_CONFIG_FILE};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::path_policy::resolve_relative_path;
use acdd_index::db::LockedCodeMapSession;
use acdd_index::lint_config::LintConfig;
use acdd_index::scanner::{is_rel_path_ignored, IgnoreCache};
use clap::{Args, Subcommand};
use decision::Surface;
pub use install::HooksTarget;
pub(super) use install::{render as render_install, run as install_hooks};
pub(super) use protocol::encode_post;
pub use protocol::HarnessKind;
use protocol::{HookDecision, HookPhase, ToolCall};
use std::io::{self, Write};
use std::path::Path;

/// Arguments of `acdd hook`.
#[derive(Args, Debug)]
pub struct HookArgs {
    /// Hook event to evaluate.
    #[command(subcommand)]
    pub command: HookCommand,
}

/// Hook events (`acdd hook pre-tool`).
#[derive(Subcommand, Debug)]
pub enum HookCommand {
    /// Evaluate a harness PreToolUse envelope from stdin and print the verdict (nothing to allow).
    PreTool {
        /// Override `hooks.mode` (`block` or `advisory`).
        #[arg(long, value_parser = |raw: &str| serde_json::from_value::<HookMode>(raw.into()).map_err(|err| err.to_string()))]
        mode: Option<HookMode>,
        /// Phrase suggested ACDD commands for MCP tools or the CLI.
        #[arg(long, value_enum, default_value = "cli")]
        surface: Surface,
        /// Speak one harness's native event and verdict format (every harness's verdict keys when omitted).
        #[arg(long, value_enum)]
        harness: Option<HarnessKind>,
    },
}

/// Workspace facts the hook reads (borrowed from the resolved CLI run).
pub(super) struct HookEnv<'a> {
    pub root: &'a Path,
    pub target_root: &'a Path,
    pub db: &'a Path,
    pub state_db: Option<&'a Path>,
    pub adapter: &'a Adapter,
    pub lint: &'a LintConfig,
}

/// `false` before any I/O when hooks are switched off by `ACDD_HOOKS=off` or the workspace has no `acdd.yaml`.
pub(super) fn is_active(root: &Path) -> bool {
    acdd_core::config::AcddEnv::from_process()
        .hooks
        .as_deref()
        .is_none_or(|v| !v.trim().eq_ignore_ascii_case("off"))
        && root.join(ACDD_CONFIG_FILE).is_file()
}

/// Reads the envelope from stdin and prints the verdict; any failure allows silently.
pub(super) fn run(
    env: &HookEnv<'_>,
    args: &HookArgs,
    output: &mut dyn Write,
) -> anyhow::Result<()> {
    let HookCommand::PreTool {
        mode,
        surface,
        harness,
    } = &args.command;
    if !env.adapter.hooks.enabled {
        return Ok(());
    }
    let decision = io::read_to_string(io::stdin())
        .ok()
        .and_then(|raw| protocol::decode(&raw, *harness))
        .filter(|call| call.phase != Some(HookPhase::Post))
        .and_then(|call| evaluate(env, &call, mode.unwrap_or(env.adapter.hooks.mode), *surface))
        .unwrap_or(HookDecision::Allow);
    if let Some(verdict) = protocol::encode(&decision, *harness) {
        writeln!(output, "{verdict}")?;
    }
    Ok(())
}

/// Workspace-relative path (`""` is the root) of `raw` resolved against the envelope `cwd` (the checkout root
/// when absent); `None` when it leaves the checkout or crosses a symlink.
fn resolve_target(
    target_root: &Path,
    canonical: &Path,
    cwd: Option<&str>,
    raw: &str,
) -> Option<String> {
    let inside = |path: &Path| {
        let owned;
        let rel = match path
            .strip_prefix(target_root)
            .or_else(|_| path.strip_prefix(canonical))
        {
            Ok(rel) => rel,
            Err(_) => {
                // allow-discard: best-effort hook target resolution falls back to parent canonicalization
                owned = acdd_core::fs::canonicalize_path(path).ok().or_else(|| {
                    // allow-discard: non-resolvable parent yields None for hook skip
                    let parent = acdd_core::fs::canonicalize_path(path.parent()?).ok()?;
                    Some(parent.join(path.file_name()?))
                })?;
                owned.strip_prefix(canonical).ok()?
            }
        };
        Some(rel.to_string_lossy().replace('\\', "/"))
    };
    let base = match cwd.map(Path::new).filter(|c| c.is_absolute()) {
        Some(cwd) => inside(cwd)?,
        None => String::new(),
    };
    let raw_path = Path::new(raw);
    let rel = if raw_path.is_absolute() {
        resolve_relative_path("", &inside(raw_path)?)?
    } else {
        resolve_relative_path(&base, raw)?
    };
    (rel.is_empty() || checked_child(target_root, Path::new(&rel)).is_ok()).then_some(rel)
}

fn evaluate(
    env: &HookEnv<'_>,
    call: &ToolCall,
    mode: HookMode,
    surface: Surface,
) -> Option<HookDecision> {
    let hooks = &env.adapter.hooks;
    let kind = matchers::classify(&call.tool, &hooks.matchers)?;
    // allow-discard: hook evaluation returns None if target root cannot be canonicalized
    let canonical = acdd_core::fs::canonicalize_path(env.target_root).ok()?;
    let cache = std::cell::RefCell::new(IgnoreCache::default());
    let ignored = |rel: &str| {
        is_rel_path_ignored(&canonical, rel, Some(env.adapter), &mut cache.borrow_mut())
    };
    let resolve = |raw: &str| resolve_target(env.target_root, &canonical, call.cwd.as_deref(), raw);
    if kind == Kind::Write {
        return hooks
            .scope_guard
            .then(|| evaluate_write(env, call, mode, surface, &resolve, &ignored))?;
    }
    let admitted = |raw: &str| resolve(raw).filter(|rel| !ignored(rel));
    let intents = decision::intents(call, kind, &admitted);
    if intents.is_empty() {
        return None;
    }
    let (paths, searches) = decision::plan(&intents);
    let snapshot = open_snapshot(env)?;
    let facts = snapshot.reader().hook_facts(&paths, &searches).ok()?; // allow-discard: hook fails open on unreadable index
    Some(decision::decide(&intents, &facts, surface, mode))
}

fn open_snapshot(env: &HookEnv<'_>) -> Option<LockedCodeMapSession> {
    crate::state_bridge::open_strict_readonly_code_snapshot(env.root, env.target_root, Some(env.db))
}

/// Scope verdict for the call's write targets under the claim active in the target checkout; without a readable
/// index the hook allows (missing-index fail-open precedes the claim lookup).
fn evaluate_write(
    env: &HookEnv<'_>,
    call: &ToolCall,
    mode: HookMode,
    surface: Surface,
    resolve: &dyn Fn(&str) -> Option<String>,
    ignored: &dyn Fn(&str) -> bool,
) -> Option<HookDecision> {
    let targets: Vec<String> = call
        .path
        .iter()
        .chain(&call.patch_paths)
        .filter_map(|raw| resolve(raw))
        .collect();
    if targets.is_empty() {
        return None;
    }
    let snapshot = open_snapshot(env)?;
    // allow-discard: hook fails open when claim context unavailable
    let claim = crate::state_bridge::active_node_context(
        env.target_root,
        env.adapter,
        env.state_db,
        Some(env.db),
    )
    .ok()??;
    let (policy, node, protected) = (
        &claim.path_policy,
        &claim.node_cursor,
        &claim.protected_paths,
    );
    // Ignored targets (scratch, build output) are guarded only when protected.
    let admitted: Vec<(String, bool)> = targets
        .into_iter()
        .filter(|path| !ignored(path) || policy.is_protected_path(path, protected))
        .map(|path| {
            let writable = policy.is_agent_writable(&path, &claim.admitted_scope, protected);
            (path, writable)
        })
        .collect();
    let writable: Vec<String> = admitted
        .iter()
        .filter(|t| t.1)
        .map(|t| t.0.clone())
        .collect();
    let shields = acdd_index::reader::shields::outline_pre_edit_shields(
        snapshot.reader(),
        env.lint,
        &writable,
        protected,
    );
    admitted
        .iter()
        .map(|(path, writable)| {
            let shield = shields.get(path).cloned();
            decision::decide_write(path, &node.to_string(), *writable, shield, surface, mode)
        })
        .reduce(|a, b| match (a, b) {
            (HookDecision::Advisory(a), HookDecision::Advisory(b)) => {
                HookDecision::Advisory(a + "\n" + &b)
            }
            (a, b) => a.max(b),
        })
        .filter(|d| *d != HookDecision::Allow)
}

/// Workspace-relative edit targets and tool result text of the PostToolUse envelope on stdin (`acdd lint
/// --live-edit` without paths); no targets for hooks switched off, empty or malformed input, non-edit tools, and
/// targets outside the checkout.
pub(super) fn live_edit_input(root: &Path, adapter: &Adapter) -> (Vec<String>, Option<String>) {
    let call = (adapter.hooks.enabled && is_active(root))
        .then(|| io::read_to_string(io::stdin()).ok())
        .flatten()
        .and_then(|raw| protocol::decode(&raw, None))
        .filter(|call| call.phase != Some(HookPhase::Pre))
        .filter(|call| {
            matchers::classify(&call.tool, &adapter.hooks.matchers) == Some(Kind::Write)
        });
    let (Some(call), Ok(canonical)) = (call, acdd_core::fs::canonicalize_path(root)) else {
        return (Vec::new(), None);
    };
    let paths = call
        .path
        .iter()
        .chain(&call.patch_paths)
        .filter_map(|raw| resolve_target(root, &canonical, call.cwd.as_deref(), raw))
        .filter(|rel| !rel.is_empty())
        .collect();
    (paths, call.result)
}
