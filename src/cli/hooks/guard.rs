//! Shared DebounceGuard layer: domain-agnostic anti-spam, hit counting, and escalation over hook verdicts.
//!
//! Every hook verdict passes through [`apply`] before harness encoding. Security/scope verdicts opt out via
//! [`GuardPolicyKind::Bypass`]. State persists per session under `.acdd/run/hook-guard/<session>.json` using
//! [`ConfinedDir`] atomic writes; absent `session_id` or I/O failure is strictly fail-open without touching disk.

use super::protocol::HookDecision;
use acdd_core::config::hooks::HookDebounceConfig;
use acdd_core::fs::confined_dir::ConfinedDir;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const GUARD_STATE_DIR: &str = ".acdd/run/hook-guard";
const GUARD_FILE_MODE: u32 = 0o600;
const MAX_BUCKETS: usize = 128;

/// Governance class of one hook rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RuleClass {
    /// Workflow guidance: respects `hooks.mode` (`advisory` | `block`) and passes through `DebounceGuard`.
    Guidance,
    /// Hard security fence: always blocks (`GuardPolicyKind::Bypass`), ignoring `hooks.mode`, workspace
    /// confinement, and index presence.
    SecurityFence,
}

/// Debounce behavior class of one hook verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GuardPolicyKind {
    /// Security / scope / fail-closed rules: never debounced, never touches disk.
    Bypass,
    /// Standard advisory/reminder debounce driven by `hooks.debounce`.
    Debounce,
    /// Low-frequency diagnostic (e.g. `index.degraded`) with an explicit cooldown override.
    Diagnostic { cooldown_secs: u64 },
}

/// Typed verdict produced by a detector before passing through the shared debounce guard.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct GuardedVerdict {
    pub rule_id: &'static str,
    pub rule_class: RuleClass,
    pub scope_key: String,
    pub policy: GuardPolicyKind,
    pub decision: HookDecision,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct GuardState {
    #[serde(default)]
    buckets: BTreeMap<String, RuleBucket>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct RuleBucket {
    hits: u32,
    last_emitted_epoch: u64,
}

/// Current UNIX timestamp in seconds (monotonic fallback `0` if system clock precedes epoch).
pub(super) fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Sanitizes an arbitrary harness `session_id` into a confined filename stem.
fn sanitize_session_id(session_id: &str) -> Option<String> {
    let cleaned: String = session_id
        .trim()
        .chars()
        .take(96)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Pure debounce state transition for one `(rule_id, scope_key)` hit.
fn evaluate_bucket(
    bucket: &mut RuleBucket,
    policy: GuardPolicyKind,
    config: &HookDebounceConfig,
    now_epoch: u64,
    decision: HookDecision,
) -> HookDecision {
    bucket.hits = bucket.hits.saturating_add(1);
    let effective_cooldown = match policy {
        GuardPolicyKind::Bypass => return decision,
        GuardPolicyKind::Debounce => config.cooldown_secs,
        GuardPolicyKind::Diagnostic { cooldown_secs } => cooldown_secs,
    };

    let escalated = match decision {
        HookDecision::Advisory(msg)
            if matches!(policy, GuardPolicyKind::Debounce)
                && config.escalate_after > 0
                && bucket.hits >= config.escalate_after =>
        {
            HookDecision::Block(msg)
        }
        other => other,
    };

    let first_hit = bucket.hits == 1;
    let cooldown_elapsed =
        now_epoch.saturating_sub(bucket.last_emitted_epoch) >= effective_cooldown;
    let hit_cadence = matches!(policy, GuardPolicyKind::Debounce)
        && config.every_n_hits > 0
        && (bucket.hits - 1).is_multiple_of(config.every_n_hits);
    let escalated_to_block = matches!(escalated, HookDecision::Block(_));

    if first_hit || cooldown_elapsed || hit_cadence || escalated_to_block {
        bucket.last_emitted_epoch = now_epoch;
        escalated
    } else {
        HookDecision::Allow
    }
}

/// Applies the shared debounce guard to `verdict`.
///
/// No disk I/O happens when `policy == Bypass`, `decision == Allow`, `config.enabled == false`, or
/// `session_id` is absent. On any filesystem error, returns `verdict.decision` fail-open.
pub(super) fn apply(
    state_root: &Path,
    session_id: Option<&str>,
    config: &HookDebounceConfig,
    now_epoch: u64,
    verdict: GuardedVerdict,
) -> HookDecision {
    if verdict.rule_class == RuleClass::SecurityFence {
        return match verdict.decision {
            HookDecision::Advisory(msg) | HookDecision::Block(msg) => HookDecision::Block(msg),
            HookDecision::Allow => HookDecision::Allow,
        };
    }
    if verdict.policy == GuardPolicyKind::Bypass
        || verdict.decision == HookDecision::Allow
        || !config.enabled
    {
        return verdict.decision;
    }
    let Some(stem) = session_id.and_then(sanitize_session_id) else {
        return verdict.decision;
    };
    let Ok(dir) = ConfinedDir::open(state_root) else {
        return verdict.decision;
    };
    let rel_file = format!("{GUARD_STATE_DIR}/{stem}.json");
    let mut state = dir
        .read_utf8(&rel_file)
        .ok()
        .and_then(|raw| serde_json::from_str::<GuardState>(&raw).ok())
        .unwrap_or_default();

    let key = format!("{}::{}", verdict.rule_id, verdict.scope_key);
    let bucket = state.buckets.entry(key).or_default();
    let final_decision =
        evaluate_bucket(bucket, verdict.policy, config, now_epoch, verdict.decision);

    if state.buckets.len() > MAX_BUCKETS {
        if let Some(oldest_key) = state
            .buckets
            .iter()
            .min_by_key(|(_, b)| b.last_emitted_epoch)
            .map(|(k, _)| k.clone())
        {
            state.buckets.remove(&oldest_key);
        }
    }

    if dir.ensure_dir(GUARD_STATE_DIR).is_ok() {
        if let Ok(bytes) = serde_json::to_vec(&state) {
            // Best-effort debounce persistence: hook fails open if state file cannot be written.
            if dir
                .atomic_write(&rel_file, &bytes, GUARD_FILE_MODE)
                .is_err()
            {
                return final_decision;
            }
        }
    }
    final_decision
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounce_cooldown_cadence_escalation_and_bypass_matrix() {
        let cfg = HookDebounceConfig {
            enabled: true,
            cooldown_secs: 60,
            every_n_hits: 3,
            escalate_after: 0,
        };
        let mut bucket = RuleBucket::default();
        let adv = || HookDecision::Advisory("hint".into());

        // Hit 1 emits; hits 2-3 within cooldown suppress; hit 4 emits via every_n_hits=3; after cooldown emits.
        assert_eq!(
            evaluate_bucket(&mut bucket, GuardPolicyKind::Debounce, &cfg, 1000, adv()),
            adv()
        );
        assert_eq!(
            evaluate_bucket(&mut bucket, GuardPolicyKind::Debounce, &cfg, 1010, adv()),
            HookDecision::Allow
        );
        assert_eq!(
            evaluate_bucket(&mut bucket, GuardPolicyKind::Debounce, &cfg, 1020, adv()),
            HookDecision::Allow
        );
        assert_eq!(
            evaluate_bucket(&mut bucket, GuardPolicyKind::Debounce, &cfg, 1030, adv()),
            adv()
        );
        assert_eq!(
            evaluate_bucket(&mut bucket, GuardPolicyKind::Debounce, &cfg, 1095, adv()),
            adv()
        );

        // Escalation turns advisory into Block on threshold.
        let esc_cfg = HookDebounceConfig {
            enabled: true,
            cooldown_secs: 600,
            every_n_hits: 0,
            escalate_after: 2,
        };
        let mut esc_bucket = RuleBucket::default();
        assert!(matches!(
            evaluate_bucket(
                &mut esc_bucket,
                GuardPolicyKind::Debounce,
                &esc_cfg,
                2000,
                adv()
            ),
            HookDecision::Advisory(_)
        ));
        assert!(matches!(
            evaluate_bucket(
                &mut esc_bucket,
                GuardPolicyKind::Debounce,
                &esc_cfg,
                2005,
                adv()
            ),
            HookDecision::Block(_)
        ));

        // Bypass always emits immediately.
        let mut bypass_bucket = RuleBucket::default();
        assert_eq!(
            evaluate_bucket(
                &mut bypass_bucket,
                GuardPolicyKind::Bypass,
                &cfg,
                3000,
                adv()
            ),
            adv()
        );

        // SecurityFence always emits Block without touching disk, even if given Advisory + Debounce.
        let fenced = apply(
            Path::new("/nonexistent/state/root"),
            Some("sess-1"),
            &cfg,
            3000,
            GuardedVerdict {
                rule_id: "sec.secret_store_access",
                rule_class: RuleClass::SecurityFence,
                scope_key: "security".into(),
                policy: GuardPolicyKind::Debounce,
                decision: adv(),
            },
        );
        assert_eq!(fenced, HookDecision::Block("hint".into()));
    }
}
