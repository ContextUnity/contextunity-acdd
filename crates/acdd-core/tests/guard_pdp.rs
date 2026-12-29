use acdd_core::contracts::guard::{
    evaluate_guard, GuardDecision, GuardEffect, GuardPolicy, GuardRequest, GuardRule, GuardRuleId,
    GuardRuleKind, GuardVerdict, TaintClass,
};
use acdd_core::errors::ErrorCode;
use std::collections::BTreeSet;
use std::str::FromStr;

fn effects(items: &[GuardEffect]) -> BTreeSet<GuardEffect> {
    items.iter().copied().collect()
}

fn rule(
    id: &str,
    kind: GuardRuleKind,
    taint_threshold: TaintClass,
    effs: &[GuardEffect],
    verdict: GuardVerdict,
) -> GuardRule {
    GuardRule {
        id: GuardRuleId::from_str(id).expect("valid rule id"),
        kind,
        taint_threshold,
        effects: effects(effs),
        verdict,
    }
}

#[test]
fn default_policy_taint_and_effect_matrix() {
    use GuardEffect::*;
    use GuardVerdict::*;
    use TaintClass::*;

    type MatrixCase<'a> = (
        TaintClass,
        &'a [GuardEffect],
        GuardVerdict,
        &'a [GuardEffect],
        &'a [&'a str],
    );
    let policy = GuardPolicy::default();
    let cases: &[MatrixCase<'_>] = &[
        // Trusted (all 8 effects)
        (
            Trusted,
            &[WorkspaceRead],
            Allow,
            &[],
            &["allow-trusted-workspace", "allow-untrusted-workspace-read"],
        ),
        (
            Trusted,
            &[WorkspaceWrite],
            Allow,
            &[],
            &["allow-trusted-workspace"],
        ),
        (
            Trusted,
            &[ProcessExec],
            Allow,
            &[],
            &["allow-trusted-workspace"],
        ),
        (
            Trusted,
            &[ControlPlaneMutation],
            Ask,
            &[ControlPlaneMutation],
            &["floor-trusted-control-plane"],
        ),
        (
            Trusted,
            &[SkillHookMutation],
            Ask,
            &[SkillHookMutation],
            &["floor-trusted-control-plane"],
        ),
        (
            Trusted,
            &[NetworkEgress],
            Ask,
            &[NetworkEgress],
            &["floor-trusted-egress"],
        ),
        (
            Trusted,
            &[PackageInstall],
            Ask,
            &[PackageInstall],
            &["floor-trusted-egress"],
        ),
        (
            Trusted,
            &[VcsPush],
            Ask,
            &[VcsPush],
            &["floor-trusted-egress"],
        ),
        // UntrustedWorkspace (all 8 effects)
        (
            UntrustedWorkspace,
            &[WorkspaceRead],
            Allow,
            &[],
            &["allow-untrusted-workspace-read"],
        ),
        (
            UntrustedWorkspace,
            &[WorkspaceWrite],
            Deny,
            &[WorkspaceWrite],
            &[],
        ),
        (
            UntrustedWorkspace,
            &[ProcessExec],
            Deny,
            &[ProcessExec],
            &[],
        ),
        (
            UntrustedWorkspace,
            &[ControlPlaneMutation],
            Deny,
            &[ControlPlaneMutation],
            &[
                "floor-trusted-control-plane",
                "floor-untrusted-workspace-control-plane",
            ],
        ),
        (
            UntrustedWorkspace,
            &[SkillHookMutation],
            Deny,
            &[SkillHookMutation],
            &[
                "floor-trusted-control-plane",
                "floor-untrusted-workspace-control-plane",
            ],
        ),
        (
            UntrustedWorkspace,
            &[NetworkEgress],
            Deny,
            &[NetworkEgress],
            &["floor-trusted-egress", "floor-untrusted-workspace-network"],
        ),
        (
            UntrustedWorkspace,
            &[PackageInstall],
            Deny,
            &[PackageInstall],
            &["floor-trusted-egress", "floor-untrusted-workspace-network"],
        ),
        (
            UntrustedWorkspace,
            &[VcsPush],
            Deny,
            &[VcsPush],
            &["floor-trusted-egress", "floor-untrusted-workspace-network"],
        ),
        // UntrustedExternal (all 8 effects)
        (
            UntrustedExternal,
            &[WorkspaceRead],
            Deny,
            &[WorkspaceRead],
            &[],
        ),
        (
            UntrustedExternal,
            &[WorkspaceWrite],
            Deny,
            &[WorkspaceWrite],
            &[],
        ),
        (
            UntrustedExternal,
            &[ProcessExec],
            Deny,
            &[ProcessExec],
            &["floor-untrusted-external-exec"],
        ),
        (
            UntrustedExternal,
            &[ControlPlaneMutation],
            Deny,
            &[ControlPlaneMutation],
            &[
                "floor-trusted-control-plane",
                "floor-untrusted-workspace-control-plane",
            ],
        ),
        (
            UntrustedExternal,
            &[SkillHookMutation],
            Deny,
            &[SkillHookMutation],
            &[
                "floor-trusted-control-plane",
                "floor-untrusted-workspace-control-plane",
            ],
        ),
        (
            UntrustedExternal,
            &[NetworkEgress],
            Deny,
            &[NetworkEgress],
            &[
                "floor-trusted-egress",
                "floor-untrusted-external-exec",
                "floor-untrusted-workspace-network",
            ],
        ),
        (
            UntrustedExternal,
            &[PackageInstall],
            Deny,
            &[PackageInstall],
            &[
                "floor-trusted-egress",
                "floor-untrusted-external-exec",
                "floor-untrusted-workspace-network",
            ],
        ),
        (
            UntrustedExternal,
            &[VcsPush],
            Deny,
            &[VcsPush],
            &[
                "floor-trusted-egress",
                "floor-untrusted-external-exec",
                "floor-untrusted-workspace-network",
            ],
        ),
        // Multi-effect combinations
        (
            UntrustedExternal,
            &[WorkspaceRead, NetworkEgress],
            Deny,
            &[WorkspaceRead, NetworkEgress],
            &[
                "floor-trusted-egress",
                "floor-untrusted-external-exec",
                "floor-untrusted-workspace-network",
            ],
        ),
        (
            Trusted,
            &[WorkspaceRead, ControlPlaneMutation],
            Ask,
            &[ControlPlaneMutation],
            &["floor-trusted-control-plane"],
        ),
    ];

    for &(taint, req_effs, expected_verdict, expected_trigger, expected_rules) in cases {
        let req = GuardRequest {
            taint,
            effects: effects(req_effs),
        };
        let decision = evaluate_guard(&policy, &req);
        assert_eq!(
            decision.verdict, expected_verdict,
            "taint={taint:?} effs={req_effs:?}"
        );
        assert_eq!(decision.taint, taint);
        assert_eq!(
            decision.triggering_effects,
            effects(expected_trigger),
            "taint={taint:?} effs={req_effs:?}"
        );
        let expected_ids: BTreeSet<GuardRuleId> = expected_rules
            .iter()
            .map(|id| GuardRuleId::from_str(id).unwrap())
            .collect();
        assert_eq!(
            decision.matched_rules, expected_ids,
            "taint={taint:?} effs={req_effs:?}"
        );
    }
}

#[test]
fn floor_precedence_is_order_independent_and_dominates_allow() {
    use GuardEffect::*;
    use TaintClass::*;

    let allow_exec = rule(
        "allow-exec",
        GuardRuleKind::Allow,
        UntrustedExternal,
        &[ProcessExec],
        GuardVerdict::Allow,
    );
    let ask_exec = rule(
        "ask-exec",
        GuardRuleKind::Floor,
        Trusted,
        &[ProcessExec],
        GuardVerdict::Ask,
    );
    let deny_exec = rule(
        "deny-exec",
        GuardRuleKind::Floor,
        UntrustedWorkspace,
        &[ProcessExec],
        GuardVerdict::Deny,
    );

    let forward = GuardPolicy {
        rules: vec![allow_exec.clone(), ask_exec.clone(), deny_exec.clone()],
    };
    let reversed = GuardPolicy {
        rules: vec![deny_exec, ask_exec, allow_exec],
    };

    let req = GuardRequest {
        taint: UntrustedExternal,
        effects: effects(&[ProcessExec]),
    };

    let d_fwd = evaluate_guard(&forward, &req);
    let d_rev = evaluate_guard(&reversed, &req);
    assert_eq!(d_fwd, d_rev);
    assert_eq!(d_fwd.verdict, GuardVerdict::Deny);
    assert_eq!(d_fwd.triggering_effects, effects(&[ProcessExec]));
    assert!(d_fwd
        .matched_rules
        .contains(&GuardRuleId::from_str("ask-exec").unwrap()));
    assert!(d_fwd
        .matched_rules
        .contains(&GuardRuleId::from_str("deny-exec").unwrap()));
    assert!(!d_fwd
        .matched_rules
        .contains(&GuardRuleId::from_str("allow-exec").unwrap()));

    // Contradictory in-memory rules fail closed and stay attributed.
    for (id, kind, verdict, expected) in [
        (
            "bad-allow-deny",
            GuardRuleKind::Allow,
            GuardVerdict::Deny,
            GuardVerdict::Deny,
        ),
        (
            "bad-allow-ask",
            GuardRuleKind::Allow,
            GuardVerdict::Ask,
            GuardVerdict::Ask,
        ),
        (
            "bad-floor-allow",
            GuardRuleKind::Floor,
            GuardVerdict::Allow,
            GuardVerdict::Deny,
        ),
    ] {
        let p = GuardPolicy {
            rules: vec![rule(id, kind, UntrustedExternal, &[ProcessExec], verdict)],
        };
        let d = evaluate_guard(&p, &req);
        assert_eq!(d.verdict, expected, "id={id}");
        assert_eq!(
            d.matched_rules,
            [GuardRuleId::from_str(id).unwrap()].into_iter().collect()
        );
    }
}

#[test]
fn empty_policy_and_empty_effects_fail_closed() {
    let empty_policy = GuardPolicy { rules: Vec::new() };
    let req = GuardRequest {
        taint: TaintClass::Trusted,
        effects: effects(&[GuardEffect::WorkspaceRead]),
    };
    let d1 = evaluate_guard(&empty_policy, &req);
    assert_eq!(d1.verdict, GuardVerdict::Deny);
    assert_eq!(
        d1.triggering_effects,
        effects(&[GuardEffect::WorkspaceRead])
    );
    assert!(d1.matched_rules.is_empty());

    let empty_req = GuardRequest {
        taint: TaintClass::default(),
        effects: BTreeSet::new(),
    };
    let d2 = evaluate_guard(&GuardPolicy::default(), &empty_req);
    assert_eq!(d2.verdict, GuardVerdict::Deny);
    assert!(d2.triggering_effects.is_empty());
    assert!(d2.matched_rules.is_empty());
}

#[test]
fn multi_effect_attribution_isolates_triggering_effects() {
    use GuardEffect::*;
    use TaintClass::*;

    let policy = GuardPolicy {
        rules: vec![
            rule(
                "allow-rw",
                GuardRuleKind::Allow,
                Trusted,
                &[WorkspaceRead, WorkspaceWrite],
                GuardVerdict::Allow,
            ),
            rule(
                "deny-push",
                GuardRuleKind::Floor,
                Trusted,
                &[VcsPush],
                GuardVerdict::Deny,
            ),
        ],
    };
    let req = GuardRequest {
        taint: Trusted,
        effects: effects(&[WorkspaceRead, VcsPush]),
    };
    let decision = evaluate_guard(&policy, &req);
    assert_eq!(decision.verdict, GuardVerdict::Deny);
    assert_eq!(decision.triggering_effects, effects(&[VcsPush]));
    assert_eq!(
        decision.matched_rules,
        [GuardRuleId::from_str("deny-push").unwrap()]
            .into_iter()
            .collect()
    );
}

#[test]
fn taint_lattice_and_verdict_ordering() {
    assert_eq!(TaintClass::default(), TaintClass::Trusted);
    assert_eq!(
        TaintClass::Trusted.max(TaintClass::UntrustedWorkspace),
        TaintClass::UntrustedWorkspace
    );
    assert_eq!(
        TaintClass::UntrustedWorkspace.max(TaintClass::UntrustedExternal),
        TaintClass::UntrustedExternal
    );
    assert_eq!(
        GuardVerdict::Allow
            .max(GuardVerdict::Ask)
            .max(GuardVerdict::Deny),
        GuardVerdict::Deny
    );

    assert_eq!(
        TaintClass::from_str(&TaintClass::UntrustedExternal.to_string()).unwrap(),
        TaintClass::UntrustedExternal
    );
    assert_eq!(
        GuardVerdict::from_str(&GuardVerdict::Ask.to_string()).unwrap(),
        GuardVerdict::Ask
    );
    assert_eq!(
        GuardEffect::from_str(&GuardEffect::SkillHookMutation.to_string()).unwrap(),
        GuardEffect::SkillHookMutation
    );
    assert_eq!(
        GuardRuleKind::from_str(&GuardRuleKind::Floor.to_string()).unwrap(),
        GuardRuleKind::Floor
    );
    assert!(TaintClass::from_str("invalid").is_err());
    assert!(GuardVerdict::from_str("invalid").is_err());
    assert!(GuardEffect::from_str("invalid").is_err());
    assert!(GuardRuleKind::from_str("invalid").is_err());
}

#[test]
fn rule_id_validation_wire_roundtrip_and_isolation_error_code() {
    let valid = GuardRuleId::try_from("floor-net_1".to_owned()).unwrap();
    assert_eq!(valid.as_ref(), "floor-net_1");
    assert_eq!(valid.to_string(), "floor-net_1");

    for bad in ["", " ", "leading space", "bad.dot", "bad/slash"] {
        let err = GuardRuleId::from_str(bad).unwrap_err();
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "bad={bad:?}");
        assert!(serde_json::from_str::<GuardRuleId>(&format!("\"{bad}\"")).is_err());
    }

    let policy = GuardPolicy::default();
    let policy_json = serde_json::to_string(&policy).unwrap();
    let decoded_policy: GuardPolicy = serde_json::from_str(&policy_json).unwrap();
    assert_eq!(decoded_policy, policy);

    let req = GuardRequest {
        taint: TaintClass::Trusted,
        effects: effects(&[GuardEffect::WorkspaceRead]),
    };
    let decision = evaluate_guard(&policy, &req);
    let dec_json = serde_json::to_string(&decision).unwrap();
    let decoded_dec: GuardDecision = serde_json::from_str(&dec_json).unwrap();
    assert_eq!(decoded_dec, decision);

    assert!(serde_json::from_str::<GuardPolicy>(r#"{"rules":[],"extra":1}"#).is_err());
    assert!(serde_json::from_str::<GuardRule>(
        r#"{"id":"r1","kind":"allow","taint_threshold":"trusted","effects":[],"verdict":"allow","extra":1}"#
    )
    .is_err());
    for bad_rule in [
        r#"{"id":"r1","kind":"allow","taint_threshold":"trusted","effects":["process_exec"],"verdict":"deny"}"#,
        r#"{"id":"r1","kind":"allow","taint_threshold":"trusted","effects":["process_exec"],"verdict":"ask"}"#,
        r#"{"id":"r1","kind":"floor","taint_threshold":"trusted","effects":["process_exec"],"verdict":"allow"}"#,
    ] {
        assert!(
            serde_json::from_str::<GuardRule>(bad_rule).is_err(),
            "accepted {bad_rule}"
        );
    }
    assert!(
        serde_json::from_str::<GuardRequest>(r#"{"taint":"trusted","effects":[],"extra":1}"#)
            .is_err()
    );
    assert!(serde_json::from_str::<GuardDecision>(
        r#"{"verdict":"allow","taint":"trusted","triggering_effects":[],"matched_rules":[],"extra":1}"#
    )
    .is_err());

    let code = ErrorCode::GuardIsolationUnavailable;
    assert_eq!(code.as_str(), "GUARD_ISOLATION_UNAVAILABLE");
    assert_eq!(code.exit_code(), 2);
    let code_json = serde_json::to_string(&code).unwrap();
    assert_eq!(code_json, r#""GUARD_ISOLATION_UNAVAILABLE""#);
    assert_eq!(
        serde_json::from_str::<ErrorCode>(&code_json).unwrap(),
        ErrorCode::GuardIsolationUnavailable
    );
}
