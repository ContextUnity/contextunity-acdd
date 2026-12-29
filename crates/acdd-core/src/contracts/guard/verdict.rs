use crate::contracts::guard::effect::{guard_enum, GuardEffect, GuardRuleId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

guard_enum!(
    /// Monotonic taint lattice ordered from least to most untrusted (`Ord::max` joins taint).
    #[derive(Default)]
    TaintClass,
    "taint class",
    {
        #[default]
        Trusted => "trusted",
        UntrustedWorkspace => "untrusted_workspace",
        UntrustedExternal => "untrusted_external",
    }
);

guard_enum!(
    /// Guard PDP outcome ordered strictly by restrictiveness (`Allow < Ask < Deny`).
    GuardVerdict,
    "guard verdict",
    {
        Allow => "allow",
        Ask => "ask",
        Deny => "deny",
    }
);

guard_enum!(
    /// Discriminator distinguishing immutable floor rules from permissive allow rules.
    GuardRuleKind,
    "guard rule kind",
    {
        Floor => "floor",
        Allow => "allow",
    }
);

/// Single deterministic guard policy rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "GuardRuleWire")]
pub struct GuardRule {
    pub id: GuardRuleId,
    pub kind: GuardRuleKind,
    /// `Floor` triggers when `taint >= threshold`; `Allow` permits when `taint <= threshold`.
    pub taint_threshold: TaintClass,
    pub effects: BTreeSet<GuardEffect>,
    pub verdict: GuardVerdict,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GuardRuleWire {
    id: GuardRuleId,
    kind: GuardRuleKind,
    taint_threshold: TaintClass,
    effects: BTreeSet<GuardEffect>,
    verdict: GuardVerdict,
}

impl TryFrom<GuardRuleWire> for GuardRule {
    type Error = crate::errors::AcddError;
    fn try_from(w: GuardRuleWire) -> Result<Self, Self::Error> {
        if (w.kind == GuardRuleKind::Allow) != (w.verdict == GuardVerdict::Allow) {
            return Err(crate::errors::AcddError::new(
                crate::errors::ErrorCode::WorkflowSchemaInvalid,
                "allow rules require verdict 'allow'; floor rules require 'ask' or 'deny'",
            ));
        }
        Ok(Self {
            id: w.id,
            kind: w.kind,
            taint_threshold: w.taint_threshold,
            effects: w.effects,
            verdict: w.verdict,
        })
    }
}

/// Deterministic collection of guard rules (`Default` returns the built-in security floor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardPolicy {
    pub rules: Vec<GuardRule>,
}

impl Default for GuardPolicy {
    fn default() -> Self {
        Self {
            rules: default_floor_rules(),
        }
    }
}

fn default_floor_rules() -> Vec<GuardRule> {
    use GuardEffect::{
        ControlPlaneMutation as C, NetworkEgress as N, PackageInstall as P, ProcessExec as X,
        SkillHookMutation as S, VcsPush as V, WorkspaceRead as R, WorkspaceWrite as Wr,
    };
    use GuardRuleKind::{Allow as A, Floor as F};
    use GuardVerdict::{Allow as Ok, Ask, Deny};
    use TaintClass::{Trusted as T, UntrustedExternal as E, UntrustedWorkspace as W};
    let r = |id: &str, kind, taint_threshold, effs: &[GuardEffect], verdict| GuardRule {
        id: GuardRuleId::from_str(id).expect("built-in guard rule id must be valid"),
        kind,
        taint_threshold,
        effects: effs.iter().copied().collect(),
        verdict,
    };
    vec![
        r("floor-untrusted-external-exec", F, E, &[X, P, V, N], Deny),
        r(
            "floor-untrusted-workspace-control-plane",
            F,
            W,
            &[C, S],
            Deny,
        ),
        r("floor-untrusted-workspace-network", F, W, &[N, P, V], Deny),
        r("floor-trusted-control-plane", F, T, &[C, S], Ask),
        r("floor-trusted-egress", F, T, &[N, P, V], Ask),
        r("allow-trusted-workspace", A, T, &[R, Wr, X], Ok),
        r("allow-untrusted-workspace-read", A, W, &[R], Ok),
    ]
}

/// Input evaluated by [`evaluate_guard`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardRequest {
    pub taint: TaintClass,
    pub effects: BTreeSet<GuardEffect>,
}

/// Deterministic evaluation outcome emitted by [`evaluate_guard`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuardDecision {
    pub verdict: GuardVerdict,
    pub taint: TaintClass,
    pub triggering_effects: BTreeSet<GuardEffect>,
    pub matched_rules: BTreeSet<GuardRuleId>,
}

fn rule_matches(rule: &GuardRule, effect: GuardEffect, taint: TaintClass) -> bool {
    rule.effects.contains(&effect)
        && match rule.kind {
            GuardRuleKind::Floor => taint >= rule.taint_threshold,
            GuardRuleKind::Allow => taint <= rule.taint_threshold,
        }
}

fn restrictive_verdict(rule: &GuardRule) -> Option<GuardVerdict> {
    match (rule.kind, rule.verdict) {
        (GuardRuleKind::Allow, GuardVerdict::Allow) => None,
        (GuardRuleKind::Floor, GuardVerdict::Allow) => Some(GuardVerdict::Deny),
        (_, v) => Some(v),
    }
}

/// Evaluate `request` against `policy` with order-independent floor-over-allow dominance.
///
/// Unmatched requests, empty effect sets, and contradictory in-memory rules fail closed.
pub fn evaluate_guard(policy: &GuardPolicy, request: &GuardRequest) -> GuardDecision {
    let mut composite = if request.effects.is_empty() {
        GuardVerdict::Deny
    } else {
        GuardVerdict::Allow
    };
    let (mut triggering_effects, mut floor_rules, mut allow_rules) =
        (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for &effect in &request.effects {
        let (mut floor_verdict, mut allowed) = (None::<GuardVerdict>, false);
        for rule in policy
            .rules
            .iter()
            .filter(|r| rule_matches(r, effect, request.taint))
        {
            if let Some(v) = restrictive_verdict(rule) {
                floor_verdict = Some(floor_verdict.map_or(v, |cur| cur.max(v)));
                floor_rules.insert(rule.id.clone());
            } else {
                allowed = true;
                allow_rules.insert(rule.id.clone());
            }
        }
        let verdict = floor_verdict.unwrap_or(if allowed {
            GuardVerdict::Allow
        } else {
            GuardVerdict::Deny
        });
        if verdict >= GuardVerdict::Ask {
            triggering_effects.insert(effect);
        }
        composite = composite.max(verdict);
    }
    GuardDecision {
        verdict: composite,
        taint: request.taint,
        triggering_effects,
        matched_rules: if composite == GuardVerdict::Allow {
            allow_rules
        } else {
            floor_rules
        },
    }
}
