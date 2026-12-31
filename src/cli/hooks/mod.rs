//! `acdd hook pre-tool`: read-only PreToolUse transport over the pure protocol, matcher, shell, and decision modules.
//!
//! Hot path: no SQLite writes, no rebuilds, no blocking locks, no subprocess of its own (linked worktrees resolve
//! their primary root from `.git`/`commondir` files), and every failure (malformed envelope, unknown tool, missing
//! index) allows silently.

mod context;
mod decision;
mod guard;
mod install;
mod matchers;
mod protocol;
mod security;
mod shell;

use acdd_core::config::hooks::{HookMode, ToolMatcherKind as Kind};
use acdd_core::config::{Adapter, ACDD_CONFIG_FILE};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::path_policy::resolve_relative_path;
use acdd_core::ports::code_client::{CodeProviderClient, CodeRequest, CodeResponse};
use clap::{Args, Subcommand};
use decision::Surface;
use guard::{GuardPolicyKind, GuardedVerdict, RuleClass};
pub use install::HooksTarget;
pub(super) use install::{render as render_install, run as install_hooks};
pub(super) use protocol::encode_post;
pub use protocol::HarnessKind;
use protocol::{HookDecision, HookPhase, ToolCall};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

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

fn append_ignore_lines(path: &Path, lines: &mut Vec<String>) {
    // allow-discard: absent or unreadable ignore files are skipped in hook evaluation
    if let Ok(content) = std::fs::read_to_string(path) {
        lines.extend(content.lines().map(str::to_owned));
    }
}

fn build_checkout_gitignore(root: &Path) -> Option<acdd_core::fs::walk::PathPatterns> {
    let mut lines = Vec::new();
    append_ignore_lines(&root.join(".gitignore"), &mut lines);
    append_ignore_lines(&root.join(".git").join("info").join("exclude"), &mut lines);
    if lines.is_empty() {
        return None;
    }
    // allow-discard: malformed gitignore lines fail open in read-only hook
    acdd_core::fs::walk::PathPatterns::gitignore(&lines, false).ok()
}
fn evaluate(
    env: &HookEnv<'_>,
    call: &ToolCall,
    mode: HookMode,
    surface: Surface,
) -> Option<HookDecision> {
    let hooks = &env.adapter.hooks;
    let kind = matchers::classify(&call.tool, &hooks.matchers)?;
    if let Some(verdict) = security::evaluate(call, kind) {
        return Some(guard::apply(
            env.root,
            call.session_id.as_deref(),
            &hooks.debounce,
            guard::now_epoch_secs(),
            verdict,
        ));
    }
    // allow-discard: hook evaluation returns None if target root cannot be canonicalized
    let canonical = acdd_core::fs::canonicalize_path(env.target_root).ok()?;
    let walk_ignore =
        acdd_core::fs::walk::CompiledWalkIgnore::new(env.adapter.ignored_names.clone());
    let gitignore_cache: std::cell::RefCell<
        std::collections::HashMap<PathBuf, Option<acdd_core::fs::walk::PathPatterns>>,
    > = std::cell::RefCell::new(std::collections::HashMap::new());
    let ignored_in = |checkout_canonical: &Path, rel: &str| {
        if walk_ignore.skips_rel_path(rel) {
            return true;
        }
        let mut cache = gitignore_cache.borrow_mut();
        let gitignore = cache
            .entry(checkout_canonical.to_path_buf())
            .or_insert_with(|| build_checkout_gitignore(checkout_canonical));
        gitignore.as_ref().is_some_and(|gi| {
            gi.matches_path_or_parents(rel)
                || (checkout_canonical.join(rel).is_dir()
                    && gi.matches_path_or_parents(&format!("{rel}/_")))
        })
    };
    let resolve =
        |raw: &str| context::resolve_within(env.target_root, &canonical, call.cwd.as_deref(), raw);
    let ignored = |rel: &str| ignored_in(&canonical, rel);
    if kind == Kind::Write {
        let verdict = hooks
            .scope_guard
            .then(|| evaluate_write(env, call, mode, surface, &resolve, &ignored))??;
        return Some(guard::apply(
            env.root,
            call.session_id.as_deref(),
            &hooks.debounce,
            guard::now_epoch_secs(),
            verdict,
        ));
    }

    // Stage 1 (ContextResolver): resolve targets with linked `.worktrees/<name>` re-rooting.
    let checkout_slot: std::cell::RefCell<Option<(PathBuf, Option<String>)>> =
        std::cell::RefCell::new(None);
    let admitted = |raw: &str| {
        let resolved = context::resolve_target(
            env.root,
            env.target_root,
            &canonical,
            call.cwd.as_deref(),
            raw,
        )?;
        let target_canonical = if resolved.worktree_label.is_some() {
            // allow-discard: skip target if linked worktree cannot be canonicalized
            acdd_core::fs::canonicalize_path(&resolved.checkout_root).ok()?
        } else {
            canonical.clone()
        };
        if ignored_in(&target_canonical, &resolved.rel_path) {
            return None;
        }
        let mut slot = checkout_slot.borrow_mut();
        if slot.is_none() || resolved.worktree_label.is_some() {
            *slot = Some((resolved.checkout_root, resolved.worktree_label));
        }
        Some(resolved.rel_path)
    };

    let intents = decision::intents(call, kind, &admitted);
    if intents.is_empty() {
        return None;
    }
    let (resolved_checkout, worktree_label) = checkout_slot
        .into_inner()
        .unwrap_or_else(|| (env.target_root.to_path_buf(), None));
    let scope_key = worktree_label.as_deref().unwrap_or("primary").to_owned();

    // Stage 2 (Detectors): query live index snapshot, or degrade gracefully to `acdd.yaml` facts when a primary
    // index exists but the linked worktree overlay is stale/unreadable; unindexed repos stay fail-open.
    let (paths, searches) = decision::plan(&intents);
    let provider =
        crate::state_bridge::code_provider_for(env.root, &resolved_checkout, Some(env.db));
    // allow-discard: hook degrades to acdd.yaml facts if acdd-code or overlay query fails
    let snapshot_facts = match provider.call(&CodeRequest::HookProbe {
        paths: paths.clone(),
        searches,
    }) {
        Ok(CodeResponse::HookProbe { paths, symbols }) => Some(decision::HookFacts {
            paths,
            symbols: symbols.into_iter().collect(),
        }),
        _ => None,
    };
    let (facts, index_degraded) = match snapshot_facts {
        Some(facts) => (facts, false),
        None if env.db.is_file() => (
            context::fallback_facts(&resolved_checkout, env.adapter, &paths),
            true,
        ),
        None => return None,
    };

    let verdict = decision::decide_guarded(&intents, &facts, surface, mode, &scope_key)?;
    let now = guard::now_epoch_secs();

    // Stage 3 (DebounceGuard): apply shared anti-spam/escalation layer, plus at most one low-frequency index note.
    let final_decision = guard::apply(
        env.root,
        call.session_id.as_deref(),
        &hooks.debounce,
        now,
        verdict,
    );
    if !index_degraded || final_decision == HookDecision::Allow {
        return Some(final_decision);
    }
    let note = guard::apply(
        env.root,
        call.session_id.as_deref(),
        &hooks.debounce,
        now,
        GuardedVerdict {
            rule_id: "index.degraded",
            rule_class: RuleClass::Guidance,
            scope_key,
            policy: GuardPolicyKind::Diagnostic { cooldown_secs: 300 },
            decision: HookDecision::Advisory(
                "Index overlay is stale; run `acdd reload` when convenient.".into(),
            ),
        },
    );
    Some(match (final_decision, note) {
        (HookDecision::Advisory(msg), HookDecision::Advisory(hint)) => {
            HookDecision::Advisory(format!("{msg} ({hint})"))
        }
        (HookDecision::Block(msg), HookDecision::Advisory(hint)) => {
            HookDecision::Block(format!("{msg} ({hint})"))
        }
        (d, _) => d,
    })
}

/// Scope verdict for the call's write targets under the active state claim in the target checkout.
///
/// State-claim scope enforcement runs independently of any disposable code-map snapshot; optional
/// `PreEditShields` are requested from `acdd-code` only when a readable snapshot exists.
fn evaluate_write(
    env: &HookEnv<'_>,
    call: &ToolCall,
    mode: HookMode,
    surface: Surface,
    resolve: &dyn Fn(&str) -> Option<String>,
    ignored: &dyn Fn(&str) -> bool,
) -> Option<GuardedVerdict> {
    let targets: Vec<String> = call
        .path
        .iter()
        .chain(&call.patch_paths)
        .filter_map(|raw| resolve(raw))
        .collect();
    if targets.is_empty() {
        return None;
    }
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
    let (wt_db, primary_db) = crate::state_bridge::worktree_db::worktree_code_db_candidate(
        env.root,
        env.target_root,
        Some(env.db),
    );
    let has_code_snapshot = wt_db.is_file() || primary_db.is_file();
    let shields = if writable.is_empty() || !has_code_snapshot {
        std::collections::BTreeMap::new()
    } else {
        let provider =
            crate::state_bridge::code_provider_for(env.root, env.target_root, Some(env.db));
        match provider.call(&CodeRequest::PreEditShields {
            paths: writable,
            protected: protected.to_vec(),
        }) {
            Ok(CodeResponse::PreEditShields { shields }) => shields,
            _ => std::collections::BTreeMap::new(),
        }
    };
    let decision = admitted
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
        .filter(|d| *d != HookDecision::Allow)?;
    let (rule_id, guard_policy) = match decision {
        HookDecision::Block(_) => ("state.scope_guard", GuardPolicyKind::Bypass),
        HookDecision::Advisory(_) => ("state.pre_edit_shield", GuardPolicyKind::Debounce),
        HookDecision::Allow => return None,
    };
    Some(GuardedVerdict {
        rule_id,
        rule_class: RuleClass::Guidance,
        scope_key: node.to_string(),
        policy: guard_policy,
        decision,
    })
}

/// Decoded `PostToolUse` envelope for `acdd lint --live-edit`.
pub(super) struct LiveEditInput {
    pub checkout_root: PathBuf,
    pub paths: Vec<String>,
    pub result: Option<String>,
    pub session_id: Option<String>,
    pub scope_key: String,
}

/// Workspace-relative edit targets, owning checkout root (with `.worktrees/<name>` re-rooting), session ID, and
/// tool result text of the PostToolUse envelope on stdin (`acdd lint --live-edit` without paths).
pub(super) fn live_edit_input(root: &Path, adapter: &Adapter) -> LiveEditInput {
    let empty = || LiveEditInput {
        checkout_root: root.to_path_buf(),
        paths: Vec::new(),
        result: None,
        session_id: None,
        scope_key: "primary".to_owned(),
    };
    let call = (adapter.hooks.enabled && is_active(root))
        .then(|| io::read_to_string(io::stdin()).ok())
        .flatten()
        .and_then(|raw| protocol::decode(&raw, None))
        .filter(|call| call.phase != Some(HookPhase::Pre))
        .filter(|call| {
            matchers::classify(&call.tool, &adapter.hooks.matchers) == Some(Kind::Write)
        });
    let (Some(call), Ok(canonical)) = (call, acdd_core::fs::canonicalize_path(root)) else {
        return empty();
    };
    let mut checkout_root = root.to_path_buf();
    let mut scope_key = "primary".to_owned();
    let mut paths = Vec::new();
    for raw in call.path.iter().chain(&call.patch_paths) {
        if let Some(resolved) =
            context::resolve_target(root, root, &canonical, call.cwd.as_deref(), raw)
        {
            if !resolved.rel_path.is_empty() {
                if let Some(label) = resolved.worktree_label {
                    checkout_root = resolved.checkout_root;
                    scope_key = label;
                }
                paths.push(resolved.rel_path);
            }
        }
    }
    LiveEditInput {
        checkout_root,
        paths,
        result: call.result,
        session_id: call.session_id,
        scope_key,
    }
}

/// Applies the shared `DebounceGuard` to a `PostToolUse` live-edit advisory before harness encoding.
pub(super) fn guard_post_edit(
    state_root: &Path,
    adapter: &Adapter,
    session_id: Option<&str>,
    scope_key: &str,
    advisory: String,
) -> Option<String> {
    let verdict = GuardedVerdict {
        rule_id: "lint.live_edit",
        rule_class: RuleClass::Guidance,
        scope_key: scope_key.to_owned(),
        policy: GuardPolicyKind::Debounce,
        decision: HookDecision::Advisory(advisory),
    };
    match guard::apply(
        state_root,
        session_id,
        &adapter.hooks.debounce,
        guard::now_epoch_secs(),
        verdict,
    ) {
        HookDecision::Advisory(msg) | HookDecision::Block(msg) => Some(msg),
        HookDecision::Allow => None,
    }
}
