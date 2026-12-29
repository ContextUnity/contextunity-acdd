use super::*;
use acdd_core::spec::{Subtask, SubtaskStatus};

fn push_inline(req: &mut ClaimContextRequest, inline: String) {
    req.gate
        .guidance
        .push(GateGuidanceRef::Inline(InlineGuidance { inline }));
}

fn bb_rec(
    id: i64,
    node_id: Option<&str>,
    recipient: Option<&str>,
    topic: BlackboardTopic,
    author: &str,
    created_at: &str,
    payload: String,
) -> BlackboardRecord {
    BlackboardRecord {
        id: Some(id),
        run_id: RunId::new("run-1").unwrap(),
        node_id: node_id.map(|s| acdd_core::contracts::ids::NodeId::new(s).unwrap()),
        recipient_node_id: recipient.map(|s| acdd_core::contracts::ids::NodeId::new(s).unwrap()),
        subtask_ref: None,
        gate: Some("build".to_owned()),
        author: author.to_owned(),
        topic,
        status: BlackboardStatus::Open,
        payload,
        created_at: created_at.to_owned(),
        mentions: Vec::new(),
        thread_id: None,
        seq: id,
    }
}

fn subtask(
    subtask_ref: &str,
    title: String,
    status: SubtaskStatus,
    evidence: Option<String>,
) -> Subtask {
    Subtask {
        subtask_ref: acdd_core::contracts::ids::SubtaskRef::new(subtask_ref).unwrap(),
        title,
        status,
        evidence,
    }
}

fn attached_spec(
    spec_id: &str,
    spec_type: &str,
    collection: &str,
    title: &str,
    digest: char,
) -> crate::types::AttachedSpecRecord {
    crate::types::AttachedSpecRecord {
        spec_id: acdd_core::contracts::ids::SpecId::new(spec_id).unwrap(),
        spec_type: spec_type.to_owned(),
        collection: Some(collection.to_owned()),
        path: format!("docs/{collection}/{spec_id}.md"),
        title: title.to_owned(),
        digest: digest.to_string().repeat(64),
        fields: BTreeMap::new(),
        items: BTreeMap::new(),
    }
}

/// Response size of `req` with every optional Tier 2-5 payload stripped.
fn tier1_only_bytes(req: &ClaimContextRequest, provider: &CompositeDomainProvider) -> usize {
    build_claim_context(
        &ClaimContextRequest {
            unresolved_findings: None,
            failed_trace_log_tail: None,
            pre_task_slice: None,
            dependency_receipts: Vec::new(),
            blackboard_items: Vec::new(),
            ..req.clone()
        },
        provider,
    )
    .unwrap()
    .total_bytes
}

/// Request carrying every optional tier plus three code lenses, with its mock provider.
fn tiered_fixture() -> (ClaimContextRequest, CompositeDomainProvider) {
    let mut req = base_request();
    req.unresolved_findings = Some(RejectionFindings {
        kind: RejectionKind::defect(),
        summary: "Fix defect".to_owned(),
        blackboard_message_id: Some(7),
        items: vec![FindingItem {
            severity: FindingSeverity::High,
            path: Some("src/lib.rs".to_owned()),
            message: "Missing guard".to_owned(),
            remediation: "Add guard".to_owned(),
        }],
    });
    req.failed_trace_log_tail = Some("stderr line\n".repeat(10));
    req.pre_task_slice = Some(json!({ "layer": "core", "summary": "slice" }));
    req.dependency_receipts = vec![Receipt {
        run_id: RunId::new("run-1").unwrap(),
        node_cursor: NodeCursor::task(
            TaskRef::new("t0").unwrap(),
            vec![GateId::new("deliver").unwrap()],
        ),
        gate_id: GateId::new("deliver").unwrap(),
        worker_id: WorkerId::new("w0").unwrap(),
        claim_revision: 1,
        contract_revision: 1,
        candidate_tree: TreeOid::new("4".repeat(40)).unwrap(),
        committed_oid: None,
        accepted_at: "2026-11-17T10:00:00.000Z".to_owned(),
        need_proofs: BTreeMap::new(),
        rollup: None,
    }];
    req.blackboard_items = (1..=20)
        .map(|i| {
            bb_rec(
                i,
                Some("task:t1"),
                None,
                BlackboardTopic::Notes,
                "w1",
                "2026-11-17T10:00:00.000Z",
                format!("note-{i}:{}", "z".repeat(700)),
            )
        })
        .collect();

    let mut lenses = BTreeMap::new();
    lenses.insert("zebra".to_owned(), json!({ "items": ["fn_z"] }));
    lenses.insert("symbols".to_owned(), json!({ "items": ["fn_a", "fn_b"] }));
    lenses.insert("tests".to_owned(), json!({ "blob": "t".repeat(1500) }));
    let code_provider = Arc::new(LensMockProvider {
        domain: "code".to_owned(),
        lenses,
    });
    let provider =
        CompositeDomainProvider::with_module_flags(vec![code_provider], BTreeMap::new()).unwrap();
    req.gate.context = vec![
        "code.zebra".into(),
        "code.symbols".into(),
        "code.tests".into(),
    ];
    (req, provider)
}

/// `tiered_fixture` request squeezed 500 bytes below its full size, plus the trimmed response.
fn trimmed_fixture() -> (ClaimContextRequest, CompositeDomainProvider, ClaimResp) {
    let (mut req, provider) = tiered_fixture();
    let full = build_claim_context(&req, &provider).unwrap();
    req.response_max_bytes = full.total_bytes - 500;
    let trimmed = build_claim_context(&req, &provider).unwrap();
    (req, provider, trimmed)
}

#[test]
fn context_guidance_overflow_fails_closed() {
    let empty_provider = CompositeDomainProvider::default();
    // Guidance overflow fails closed with GuidanceBudgetExceeded (never silently truncated).
    let mut overflow_req = base_request();
    overflow_req.profile.limits.max_guidance_bytes = 128;
    push_inline(&mut overflow_req, "x".repeat(512));
    let err = build_claim_context(&overflow_req, &empty_provider).expect_err("must fail closed");
    assert_eq!(err.code, ErrorCode::GuidanceBudgetExceeded);
}

#[test]
fn context_tier_priority_drops_lower_lenses_first_and_caps_blackboard() {
    // Tier priority ordering drops lower-priority context lenses first, keeps higher tiers,
    // caps blackboard at 8 x 1200 chars, and preserves YAML lens declaration order.
    let (mut tiered_req, provider) = tiered_fixture();
    let full = build_claim_context(&tiered_req, &provider).unwrap();
    assert_eq!(full.blackboard.len(), MAX_BLACKBOARD_ITEMS);
    for item in &full.blackboard {
        assert!(item["payload"].as_str().unwrap().chars().count() <= MAX_BLACKBOARD_CHARS);
    }
    assert!(
        full.omitted_sections
            .contains(&"blackboard (12 of 20 omitted)".to_owned()),
        "{:?}",
        full.omitted_sections
    );
    let full_md = render_claim_prompt_markdown(&full, None);
    assert!(
        full_md.contains("acdd blackboard --action read --limit 20 --run run-1"),
        "{full_md}"
    );
    assert!(full_md.contains("acdd_blackboard"), "{full_md}");
    let lens_keys: Vec<&str> = full.context_lenses.keys().map(String::as_str).collect();
    assert_eq!(lens_keys, vec!["code.zebra", "code.symbols", "code.tests"]);

    // Tight budget: fits Tier 1..5, `code.zebra`, `code.symbols`, omits `code.tests` without overflow.
    tiered_req.response_max_bytes = full.total_bytes - 500;
    let trimmed = build_claim_context(&tiered_req, &provider).unwrap();
    assert!(trimmed.total_bytes <= tiered_req.response_max_bytes);
    assert!(trimmed.unresolved_findings.is_some());
    assert!(trimmed.pre_task_slice.is_some());
    assert_eq!(trimmed.dependency_receipts.len(), 1);
    assert!(!trimmed.blackboard.is_empty());
    assert!(trimmed.context_lenses.contains_key("code.symbols"));
    assert!(!trimmed.context_lenses.contains_key("code.tests"));
    assert!(trimmed
        .omitted_sections
        .contains(&"context:code.tests".to_owned()));
}

#[test]
fn context_optional_reclaim_and_hard_cap_enforcement() {
    let empty_provider = CompositeDomainProvider::default();
    // 1) Reclaims earlier optional `pre_task_slice` so later `blackboard` omission notice fits inside budget.
    let mut tiny_req = base_request();
    tiny_req.pre_task_slice = Some(json!({ "big": "x".repeat(400) }));
    tiny_req.gate.context.clear();
    let bare = build_claim_context(
        &ClaimContextRequest {
            pre_task_slice: None,
            ..tiny_req.clone()
        },
        &empty_provider,
    )
    .unwrap();
    let mut reclaim_req = tiny_req.clone();
    reclaim_req.blackboard_items = vec![bb_rec(
        99,
        Some("task:t1"),
        None,
        BlackboardTopic::Notes,
        "arch",
        "2026-11-17T10:00:00.000Z",
        "y".repeat(120),
    )];
    let with_slice = build_claim_context(
        &ClaimContextRequest {
            blackboard_items: Vec::new(),
            response_max_bytes: CLAIM_FULL_MAX_BYTES,
            ..reclaim_req.clone()
        },
        &empty_provider,
    )
    .unwrap();
    reclaim_req.response_max_bytes = with_slice.total_bytes + 10;
    let reclaimed = build_claim_context(&reclaim_req, &empty_provider).unwrap();
    assert!(reclaimed.total_bytes <= reclaim_req.response_max_bytes);
    assert!(reclaimed.pre_task_slice.is_none());
    assert!(reclaimed
        .omitted_sections
        .contains(&"blackboard (1 of 1 omitted)".to_owned()));
    assert!(reclaimed
        .omitted_sections
        .contains(&"pre_task_slice".to_owned()));

    // 2) Custom small hard cap that cannot fit Tier 1 + required omission notice fails closed with GuidanceBudgetExceeded.
    tiny_req.response_max_bytes = bare.total_bytes + 5;
    let tiny_err = build_claim_context(&tiny_req, &empty_provider).unwrap_err();
    assert_eq!(tiny_err.code, ErrorCode::GuidanceBudgetExceeded);
}

#[test]
fn context_missing_provider_lens_fails_closed() {
    // Disabled/missing provider lens fails closed with DomainCapabilityUnavailable.
    let (tiered_req, _, _) = trimmed_fixture();
    let err_missing =
        build_claim_context(&tiered_req, &CompositeDomainProvider::default()).unwrap_err();
    assert_eq!(err_missing.code, ErrorCode::DomainCapabilityUnavailable);
}

#[test]
fn context_markdown_rendering_default_and_custom_template() {
    let (_, _, trimmed) = trimmed_fixture();

    // Markdown rendering works both with fallback template and custom template.
    let mut grouped_resp = trimmed.clone();
    grouped_resp.guidance = vec![
        json!("### SECTION ONE\n\n- step a"),
        json!("HITL top note"),
        json!("[role:builder] top role"),
    ];
    let md_default = render_claim_prompt_markdown(&grouped_resp, None);
    assert!(md_default.contains("# Gate Claim: `t1.build`"));
    assert!(md_default.contains("## Contract"));
    assert!(md_default.contains("## Guidance"));
    let hitl_pos = md_default.find("- HITL top note").unwrap();
    let role_pos = md_default.find("- [role:builder] top role").unwrap();
    let sec_pos = md_default.find("### SECTION ONE").unwrap();
    assert!(hitl_pos < sec_pos && role_pos < sec_pos, "{md_default}");
    assert!(
        md_default.contains("`t0.deliver`") && !md_default.contains("{\"Task\":"),
        "dependency receipt cursor must render human-readable in markdown: {md_default}"
    );

    let md_custom = render_claim_prompt_markdown(
        &trimmed,
        Some("Run={run_id} Node={node_cursor} Rev={claim_revision}\n{contract}"),
    );
    assert!(md_custom.contains("Run=run-1 Node=t1.build Rev=1"));
    assert!(md_custom.contains("\"gate_id\": \"build\""));

    let mut with_saved = trimmed.clone();
    with_saved.full_claim_path = Some(".acdd/run/run-1/claim-t1.build.md".to_owned());
    let md_saved = render_claim_prompt_markdown(&with_saved, None);
    assert!(
        md_saved.contains("- Full Claim: `.acdd/run/run-1/claim-t1.build.md`"),
        "{md_saved}"
    );
    assert!(
        md_saved.contains("Read full saved claim: `.acdd/run/run-1/claim-t1.build.md`"),
        "{md_saved}"
    );
}

#[test]
fn context_reset_required_and_required_skills_propagate() {
    let empty_provider = CompositeDomainProvider::default();
    // `context_reset_required: true` emits reset warning in markdown and keeps exact total_bytes,
    // and non-empty `spec.required_skills` is propagated into `contract.required_skills`.
    let mut reset_req = base_request();
    reset_req.gate.context.clear();
    reset_req.context_reset_required = true;
    if let Some(spec) = &mut reset_req.spec {
        spec.required_skills = vec!["acdd".to_owned(), "close-review-findings".to_owned()];
    }
    let reset_resp = build_claim_context(&reset_req, &empty_provider).unwrap();
    assert!(reset_resp.context_reset_required);
    assert_eq!(
        reset_resp.contract["required_skills"],
        json!(["acdd", "close-review-findings"])
    );
    assert_eq!(
        reset_resp.total_bytes,
        serde_json::to_vec(&reset_resp).unwrap().len()
    );
    let reset_md = render_claim_prompt_markdown(&reset_resp, None);
    assert!(reset_md.contains("CONTEXT RESET REQUIRED"));
    assert!(reset_md.contains("close-review-findings"));
}

#[test]
fn context_blackboard_filters_sibling_notes_and_keeps_latest_budget_override() {
    let empty_provider = CompositeDomainProvider::default();
    // Tier 5 Blackboard filters unrelated sibling task notes and keeps only latest BUDGET_OVERRIDE per scope.
    let mut bb_req = base_request();
    bb_req.gate.context.clear();
    let make_bb = |id, node_id: Option<&str>, rec: Option<&str>, topic, payload: &str| {
        bb_rec(
            id,
            node_id,
            rec,
            topic,
            "arch",
            "2026-11-20T10:00:00.000Z",
            payload.to_owned(),
        )
    };
    bb_req.blackboard_items = vec![
        make_bb(
            1,
            Some("task:t0:build"),
            None,
            BlackboardTopic::Notes,
            "stale sibling task note",
        ),
        make_bb(
            2,
            Some("task:t0:review"),
            Some("task:t1:build"),
            BlackboardTopic::Notes,
            "directed handoff note",
        ),
        make_bb(
            3,
            Some("root:blueprint_synthesis.synthesize"),
            None,
            BlackboardTopic::Decisions,
            "global arch decision",
        ),
        make_bb(
            4,
            Some("task:t1:build"),
            None,
            BlackboardTopic::Decisions,
            "BUDGET_OVERRIDE: old limit 200",
        ),
        make_bb(
            5,
            Some("task:t1:build"),
            None,
            BlackboardTopic::Decisions,
            "BUDGET_OVERRIDE: latest limit 300",
        ),
        make_bb(
            6,
            Some("task:t1:build"),
            None,
            BlackboardTopic::Notes,
            &format!("long note — café\nline two {}", "é".repeat(160)),
        ),
        make_bb(
            7,
            Some("task:t1:build"),
            None,
            BlackboardTopic::Decisions,
            &format!("exact target decision {}", "d".repeat(160)),
        ),
        make_bb(
            8,
            Some("task:t1:review"),
            None,
            BlackboardTopic::Decisions,
            &format!("sibling gate decision {}", "s".repeat(160)),
        ),
    ];
    let bb_resp = build_claim_context(&bb_req, &empty_provider).unwrap();
    let bb_payloads: Vec<&str> = bb_resp
        .blackboard
        .iter()
        .filter_map(|v| v["payload"].as_str())
        .collect();
    assert!(!bb_payloads.contains(&"stale sibling task note"));
    assert!(!bb_payloads.contains(&"BUDGET_OVERRIDE: old limit 200"));
    assert!(bb_payloads.contains(&"directed handoff note"));
    assert!(bb_payloads.contains(&"global arch decision"));
    assert!(bb_payloads.contains(&"BUDGET_OVERRIDE: latest limit 300"));
    let long_note = bb_resp
        .blackboard
        .iter()
        .find(|v| v["id"] == 6)
        .expect("long note present");
    assert_eq!(long_note["compact"], json!(true));
    let long_note_text = long_note["payload"].as_str().unwrap();
    assert!(long_note_text.ends_with("..."), "{long_note}");
    assert!(
        long_note_text.chars().count() <= 120,
        "compact pointer must fit 120 chars including ellipsis, got {}: {long_note_text}",
        long_note_text.chars().count()
    );
    assert!(
        !long_note_text.contains('\n'),
        "compact summary should collapse newlines: {long_note}"
    );
    let exact_decision = bb_resp
        .blackboard
        .iter()
        .find(|v| v["id"] == 7)
        .expect("exact-target decision present");
    assert!(
        exact_decision.get("compact").is_none(),
        "older exact-target decision must remain full: {exact_decision}"
    );
    assert_eq!(
        exact_decision["payload"].as_str().unwrap(),
        format!("exact target decision {}", "d".repeat(160))
    );
    let sibling_decision = bb_resp
        .blackboard
        .iter()
        .find(|v| v["id"] == 8)
        .expect("sibling decision present");
    assert_eq!(
        sibling_decision["compact"],
        json!(true),
        "newer sibling-gate decision must not evict exact-target decision: {sibling_decision}"
    );
    let bb_md = render_claim_prompt_markdown(&bb_resp, None);
    assert!(bb_md.contains("- #6 [notes] long note "), "{bb_md}");
    assert!(
        bb_resp.omitted_sections.is_empty(),
        "deduped relevant items all shown must not record omission: {:?}",
        bb_resp.omitted_sections
    );

    // Explicit full detail / persisted snapshot keeps full multiline Unicode payloads verbatim.
    let mut full_bb_req = bb_req;
    full_bb_req.full_detail = true;
    full_bb_req.response_max_bytes = CLAIM_FULL_MAX_BYTES;
    full_bb_req.hard_max_bytes = Some(CLAIM_FULL_MAX_BYTES);
    let full_bb_resp = build_claim_context(&full_bb_req, &empty_provider).unwrap();
    let full_long_note = full_bb_resp
        .blackboard
        .iter()
        .find(|v| v["id"] == 6)
        .expect("full long note present");
    assert!(
        full_long_note.get("compact").is_none(),
        "full detail must not compact payload: {full_long_note}"
    );
    assert_eq!(
        full_long_note["payload"].as_str().unwrap(),
        format!("long note — café\nline two {}", "é".repeat(160))
    );

    // Tight budget & caller envelope include `full_claim_path` inside assemble_with_envelope_budget.
    let mut tight_req = base_request();
    tight_req.gate.context.clear();
    tight_req.full_claim_path = Some(".acdd/run/r-test/claim-task-t1-build.md".to_owned());
    let base_bytes = tier1_only_bytes(&tight_req, &empty_provider);
    tight_req.response_max_bytes = base_bytes;
    tight_req.hard_max_bytes = Some(base_bytes);
    let envelope = ClaimEnvelopeBudget {
        max_bytes: base_bytes,
        measure: std::sync::Arc::new(|resp: &ClaimResp| {
            serde_json::to_string(resp)
                .map(|s| s.len())
                .unwrap_or(usize::MAX)
        }),
    };
    let tight_resp = GateContextAssembler::assemble_with_envelope_budget(
        &tight_req,
        &empty_provider,
        None,
        Some(&envelope),
    )
    .expect("tight budget reserving full_claim_path must succeed");
    assert_eq!(
        tight_resp.full_claim_path.as_deref(),
        Some(".acdd/run/r-test/claim-task-t1-build.md")
    );
    assert!(tight_resp.total_bytes <= base_bytes);
    let tight_err_envelope = ClaimEnvelopeBudget {
        max_bytes: base_bytes.saturating_sub(1),
        measure: envelope.measure,
    };
    let err = GateContextAssembler::assemble_with_envelope_budget(
        &tight_req,
        &empty_provider,
        None,
        Some(&tight_err_envelope),
    )
    .expect_err("envelope smaller than mandatory response with full_claim_path must fail closed");
    assert_eq!(err.code, ErrorCode::GuidanceBudgetExceeded);
}

#[test]
fn context_predecessor_proofs_render_blueprint_tasks_in_markdown() {
    let empty_provider = CompositeDomainProvider::default();
    // `predecessor_proofs` inside `pre_task_slice` renders blueprint tasks cleanly in Markdown.
    let mut pred_resp = base_request();
    pred_resp.gate.context.clear();
    pred_resp.pre_task_slice = Some(json!({
        "predecessor_proofs": {
            "synthesize": {
                "blackboard_decision_id": "#1",
                "cited_invariants": ["INV-SINGLE-OWNER"],
                "tasks": {
                    "t1": { "layer": "core", "summary": "Batch reader", "max_net_loc": 50 }
                }
            }
        }
    }));
    let pred_built = build_claim_context(&pred_resp, &empty_provider).unwrap();
    let pred_md = render_claim_prompt_markdown(&pred_built, None);
    assert!(
        pred_md.contains("### Predecessor Proof: `synthesize`"),
        "{pred_md}"
    );
    assert!(pred_md.contains("#### Task Slice: `t1`"), "{pred_md}");
    assert!(pred_md.contains("Batch reader"), "{pred_md}");
}

#[test]
fn context_oversized_findings_drop_trace_tail_first_then_omit_gracefully() {
    let empty_provider = CompositeDomainProvider::default();
    // Tier 2: oversized `unresolved_findings` drops `failed_trace_log_tail` first to stay complete,
    // and omits gracefully into `omitted_sections` (without GuidanceBudgetExceeded) if findings exceed compact budget.
    let mut findings_req = base_request();
    findings_req.gate.context.clear();
    findings_req.unresolved_findings = Some(RejectionFindings {
        kind: RejectionKind::defect(),
        summary: "Preserve all remediation findings".to_owned(),
        blackboard_message_id: Some(584),
        items: (1..=6)
            .map(|i| FindingItem {
                severity: FindingSeverity::High,
                path: Some(format!("src/module_{i}.rs")),
                message: format!("Finding {i}: {}", "defect_detail_".repeat(12)),
                remediation: format!("Fix {i}: {}", "remediation_step_".repeat(12)),
            })
            .collect(),
    });
    findings_req.failed_trace_log_tail = Some("trace_stderr_line\n".repeat(300));

    let without_tail = build_claim_context(
        &ClaimContextRequest {
            failed_trace_log_tail: None,
            response_max_bytes: CLAIM_FULL_MAX_BYTES,
            ..findings_req.clone()
        },
        &empty_provider,
    )
    .unwrap();
    // Budget fits complete Tier 1 + findings, NOT the 4 KiB trace tail -> tail dropped, findings complete.
    findings_req.response_max_bytes = without_tail.total_bytes + 32;
    let kept_findings = build_claim_context(&findings_req, &empty_provider).unwrap();
    assert!(kept_findings.total_bytes <= findings_req.response_max_bytes);
    let kept_payload = kept_findings.unresolved_findings.as_ref().unwrap();
    assert_eq!(
        kept_payload["findings"]["items"].as_array().unwrap().len(),
        6
    );
    assert!(kept_payload.get("failed_trace_log_tail").is_none());

    // Budget smaller than Tier 1 + complete findings -> gracefully omits `unresolved_findings`.
    findings_req.response_max_bytes = kept_findings.total_bytes - 1;
    let omitted_findings = build_claim_context(&findings_req, &empty_provider).unwrap();
    assert!(omitted_findings.total_bytes <= findings_req.response_max_bytes);
    assert!(omitted_findings.unresolved_findings.is_none());
    assert!(omitted_findings
        .omitted_sections
        .contains(&"unresolved_findings".to_owned()));
    let omitted_findings_md = render_claim_prompt_markdown(&omitted_findings, None);
    assert!(
        omitted_findings_md.contains("acdd show t1.build --run run-1")
            && omitted_findings_md
                .contains("acdd blackboard --action read --topic findings --run run-1"),
        "{omitted_findings_md}"
    );

    // Retrying with `CLAIM_FULL_MAX_BYTES` (detail="full") succeeds with both findings and trace tail.
    findings_req.response_max_bytes = CLAIM_FULL_MAX_BYTES;
    let full_findings = build_claim_context(&findings_req, &empty_provider).unwrap();
    assert!(full_findings.total_bytes <= CLAIM_FULL_MAX_BYTES);
    assert!(
        full_findings.unresolved_findings.as_ref().unwrap()["failed_trace_log_tail"].is_string()
    );
}

#[test]
fn context_compact_tier1_over_soft_ceiling_degrades_within_hard_cap() {
    let empty_provider = CompositeDomainProvider::default();
    let (tiered_req, _) = tiered_fixture();
    // Compact Tier 1 exceeding `CLAIM_DEFAULT_MAX_BYTES` (24 KiB) within `hard_max_bytes` degrades gracefully
    // with 0 optional budget and omits Tiers 2-6 into `omitted_sections` with actionable hints.
    let mut soft_over_req = tiered_req.clone();
    soft_over_req.response_max_bytes = CLAIM_DEFAULT_MAX_BYTES;
    soft_over_req.hard_max_bytes = Some(CLAIM_FULL_MAX_BYTES);
    push_inline(
        &mut soft_over_req,
        "g".repeat(CLAIM_DEFAULT_MAX_BYTES + 500),
    );
    let soft_over = build_claim_context(&soft_over_req, &empty_provider).unwrap();
    assert!(soft_over.total_bytes > CLAIM_DEFAULT_MAX_BYTES);
    assert!(soft_over.total_bytes <= CLAIM_FULL_MAX_BYTES);
    assert!(soft_over.unresolved_findings.is_none());
    assert!(soft_over.pre_task_slice.is_none());
    assert!(soft_over.dependency_receipts.is_empty());
    assert!(soft_over.blackboard.is_empty());
    assert!(soft_over.context_lenses.is_empty());
    for expected in [
        "unresolved_findings",
        "pre_task_slice",
        "dependency_receipts",
        "blackboard (20 of 20 omitted)",
        "context:code.zebra",
        "context:code.symbols",
        "context:code.tests",
    ] {
        assert!(
            soft_over.omitted_sections.contains(&expected.to_owned()),
            "missing {expected} in {:?}",
            soft_over.omitted_sections
        );
    }
    let soft_over_md = render_claim_prompt_markdown(&soft_over, None);
    for hint in [
        "acdd blackboard --action read --limit 20 --run run-1",
        "acdd_blackboard",
        "acdd show t1.build --run run-1",
        "acdd blackboard --action read --topic findings --run run-1",
        "acdd claim t1.build --detail full --run run-1",
        "acdd context t1.build --run run-1",
    ] {
        assert!(
            soft_over_md.contains(hint),
            "missing hint {hint} in {soft_over_md}"
        );
    }

    // Tier 1 exceeding hard_max_bytes still fails closed with GuidanceBudgetExceeded.
    soft_over_req.hard_max_bytes = Some(CLAIM_DEFAULT_MAX_BYTES + 200);
    let hard_err = build_claim_context(&soft_over_req, &empty_provider).unwrap_err();
    assert_eq!(hard_err.code, ErrorCode::GuidanceBudgetExceeded);
}

#[test]
fn context_tier1_near_soft_and_hard_caps_record_or_reject_omissions() {
    let empty_provider = CompositeDomainProvider::default();
    let (tiered_req, _) = tiered_fixture();
    // Tier 1 just below soft ceiling (24 KiB) with larger hard_max_bytes still records all omissions cleanly.
    let mut just_below_soft = tiered_req.clone();
    just_below_soft.gate.context.clear();
    just_below_soft.response_max_bytes = CLAIM_DEFAULT_MAX_BYTES;
    just_below_soft.hard_max_bytes = Some(CLAIM_FULL_MAX_BYTES);
    let base_len = tier1_only_bytes(&just_below_soft, &empty_provider);
    let pad = CLAIM_DEFAULT_MAX_BYTES - base_len - 18;
    push_inline(&mut just_below_soft, "p".repeat(pad));
    let below_soft_resp = build_claim_context(&just_below_soft, &empty_provider).unwrap();
    assert!(below_soft_resp.total_bytes <= CLAIM_FULL_MAX_BYTES);
    assert!(below_soft_resp
        .omitted_sections
        .contains(&"unresolved_findings".to_owned()));
    assert!(below_soft_resp
        .omitted_sections
        .contains(&"blackboard (20 of 20 omitted)".to_owned()));

    // Tier 1 near hard cap (insufficient room for required omission notice) fails closed without dropping notice.
    let near_hard_len = tier1_only_bytes(&just_below_soft, &empty_provider);
    just_below_soft.hard_max_bytes = Some(near_hard_len + 8);
    let near_hard_err = build_claim_context(&just_below_soft, &empty_provider).unwrap_err();
    assert_eq!(near_hard_err.code, ErrorCode::GuidanceBudgetExceeded);
}

#[test]
fn context_decimal_digit_transition_does_not_reject_9999_byte_fixpoint() {
    let empty_provider = CompositeDomainProvider::default();
    // Decimal-digit transition (9,999 vs 10,000): placeholder width 10,000 must NOT reject a 9,999-byte fixpoint.
    let mut decimal_req = base_request();
    decimal_req.gate.context.clear();
    decimal_req.response_max_bytes = CLAIM_DEFAULT_MAX_BYTES;
    decimal_req.hard_max_bytes = Some(CLAIM_DEFAULT_MAX_BYTES);
    let base_decimal = build_claim_context(&decimal_req, &empty_provider)
        .unwrap()
        .total_bytes;
    // `base_decimal` has 4 digits; grow inline guidance so settled fixpoint is exactly 9,999 bytes.
    let mut target_pad = 9_999 - base_decimal - 12;
    let mut converged = false;
    let mut trace = Vec::new();
    for _ in 0..8 {
        let mut probe = decimal_req.clone();
        push_inline(&mut probe, "d".repeat(target_pad));
        let len = build_claim_context(&probe, &empty_provider)
            .unwrap()
            .total_bytes;
        trace.push((target_pad, len));
        if len == 9_999 {
            converged = true;
            break;
        }
        target_pad = target_pad + 9_999 - len;
    }
    assert!(
        converged,
        "failed to calibrate 9,999-byte test payload: base={base_decimal}, trace={trace:?}"
    );
    push_inline(&mut decimal_req, "d".repeat(target_pad));
    decimal_req.profile.limits.max_guidance_bytes = 9_999;
    let exact_9999 = build_claim_context(&decimal_req, &empty_provider).unwrap();
    assert_eq!(exact_9999.total_bytes, 9_999);
    push_inline(&mut decimal_req, "x".to_owned());
    let over_9999 = build_claim_context(&decimal_req, &empty_provider).unwrap_err();
    assert_eq!(over_9999.code, ErrorCode::GuidanceBudgetExceeded);
}

#[test]
fn context_tier1_cap_and_hard_cap_are_separate_from_response_cap() {
    let empty_provider = CompositeDomainProvider::default();
    let (tiered_req, _) = tiered_fixture();
    // Tier 1 cap (`max_guidance_bytes < response_max_bytes`) vs response cap separation:
    // Tier 1 is bounded by `tier1_cap = max_guidance_bytes`, while optional Tiers 2-6 legitimately pack up to
    // `optional_target_cap <= response_hard_cap` (including omission notices) without failing at `max_guidance_bytes`.
    let mut sep_req = tiered_req.clone();
    sep_req.gate.context.clear();
    let sep_tier1_only = tier1_only_bytes(&sep_req, &empty_provider);
    let small_tier1_cap = sep_tier1_only + 200;
    assert!(small_tier1_cap < CLAIM_DEFAULT_MAX_BYTES);
    sep_req.profile.limits.max_guidance_bytes = small_tier1_cap;
    sep_req.response_max_bytes = CLAIM_DEFAULT_MAX_BYTES;
    sep_req.hard_max_bytes = Some(CLAIM_FULL_MAX_BYTES);
    let sep_resp = build_claim_context(&sep_req, &empty_provider).unwrap();
    assert!(
        sep_resp.total_bytes > small_tier1_cap && sep_resp.total_bytes <= CLAIM_DEFAULT_MAX_BYTES,
        "optional tiers should pack above max_guidance_bytes ({small_tier1_cap}) up to optional_target_cap: {}",
        sep_resp.total_bytes
    );
    assert!(sep_resp
        .omitted_sections
        .contains(&"blackboard (12 of 20 omitted)".to_owned()));
    assert_eq!(
        sep_resp.total_bytes,
        serde_json::to_vec(&sep_resp).unwrap().len()
    );
    push_inline(&mut sep_req, "t".repeat(250));
    let sep_tier1_err = build_claim_context(&sep_req, &empty_provider).unwrap_err();
    assert_eq!(sep_tier1_err.code, ErrorCode::GuidanceBudgetExceeded);

    // `hard_max_bytes < response_max_bytes`: optional packing, subtask evidence, and omission notices stay <= response_hard_cap.
    let mut hard_lt_soft = tiered_req.clone();
    hard_lt_soft.gate.context.clear();
    hard_lt_soft.live_subtasks = vec![subtask(
        "s1",
        "Subtask with evidence".to_owned(),
        SubtaskStatus::Completed,
        Some("e".repeat(120)),
    )];
    let hard_cap = sep_tier1_only + 700;
    assert!(hard_cap < CLAIM_DEFAULT_MAX_BYTES);
    hard_lt_soft.response_max_bytes = CLAIM_DEFAULT_MAX_BYTES;
    hard_lt_soft.hard_max_bytes = Some(hard_cap);
    hard_lt_soft.profile.limits.max_guidance_bytes = CLAIM_FULL_MAX_BYTES;
    let hard_lt_soft_resp = build_claim_context(&hard_lt_soft, &empty_provider).unwrap();
    assert!(
        hard_lt_soft_resp.total_bytes <= hard_cap,
        "settled response ({}) exceeded response_hard_cap ({hard_cap})",
        hard_lt_soft_resp.total_bytes
    );
    assert_eq!(
        hard_lt_soft_resp.total_bytes,
        serde_json::to_vec(&hard_lt_soft_resp).unwrap().len()
    );
    assert!(!hard_lt_soft_resp.omitted_sections.is_empty());
    hard_lt_soft.hard_max_bytes = Some(sep_tier1_only - 1);
    let hard_lt_soft_err = build_claim_context(&hard_lt_soft, &empty_provider).unwrap_err();
    assert_eq!(hard_lt_soft_err.code, ErrorCode::GuidanceBudgetExceeded);
}

#[test]
fn context_attached_specs_project_before_lenses_and_stay_safe_near_zero_budget() {
    let empty_provider = CompositeDomainProvider::default();
    let (_, provider) = tiered_fixture();
    // `attached_specs` projects before Tier 6 lenses and stays safe when `available` is near zero.
    let mut attached_req = base_request();
    attached_req.unresolved_findings = None;
    attached_req.failed_trace_log_tail = None;
    attached_req.pre_task_slice = None;
    attached_req.dependency_receipts.clear();
    attached_req.blackboard_items.clear();
    attached_req.gate.context = vec!["code.zebra".into(), "code.tests".into()];
    attached_req.run.attached_specs = vec![
        attached_spec("AC-006", "contract", "milestones", "Primary Attached", 'd'),
        attached_spec("RES-001", "research", "research", "Secondary Attached", 'e'),
    ];
    let bare_no_attached = build_claim_context(
        &ClaimContextRequest {
            run: crate::types::RunRecord {
                attached_specs: Vec::new(),
                ..attached_req.run.clone()
            },
            gate: crate::workflow::GateDef {
                context: Vec::new(),
                ..attached_req.gate.clone()
            },
            ..attached_req.clone()
        },
        &empty_provider,
    )
    .unwrap()
    .total_bytes;

    // 1) Tier 6 lenses must not starve `attached_specs` when `optional_target_cap` is tight.
    let mut priority_req = attached_req.clone();
    priority_req.response_max_bytes = bare_no_attached + 700;
    priority_req.hard_max_bytes = Some(priority_req.response_max_bytes);
    let priority_resp = build_claim_context(&priority_req, &provider).unwrap();
    assert!(priority_resp.total_bytes <= priority_req.response_max_bytes);
    assert!(
        priority_resp.contract.get("attached_specs").is_some(),
        "attached_specs must project before Tier 6 lenses: {:?}",
        priority_resp.contract
    );
    assert!(
        priority_resp
            .omitted_sections
            .iter()
            .any(|s| s.starts_with("context:")),
        "lower-priority Tier 6 lens should yield to attached_specs: {:?}",
        priority_resp.omitted_sections
    );

    // 2) Near-zero `available` (< omission metadata size) neither triggers GuidanceBudgetExceeded
    //    nor overshoots `optional_target_cap`.
    let mut zero_avail_req = attached_req;
    zero_avail_req.gate.context.clear();
    zero_avail_req.response_max_bytes = bare_no_attached + 20;
    zero_avail_req.hard_max_bytes = Some(bare_no_attached + 20);
    let zero_avail_resp = build_claim_context(&zero_avail_req, &empty_provider)
        .expect("near-zero available must not trigger GuidanceBudgetExceeded");
    assert!(zero_avail_resp.total_bytes <= zero_avail_req.response_max_bytes);
    assert!(zero_avail_resp.contract.get("attached_specs").is_none());
    assert!(zero_avail_resp
        .contract
        .get("attached_specs_omitted")
        .is_none());

    zero_avail_req.hard_max_bytes = Some(CLAIM_FULL_MAX_BYTES);
    let compact_near_zero = build_claim_context(&zero_avail_req, &empty_provider).unwrap();
    assert!(
        compact_near_zero.total_bytes <= zero_avail_req.response_max_bytes,
        "compact optional_target_cap must not overshoot: {} > {}",
        compact_near_zero.total_bytes,
        zero_avail_req.response_max_bytes
    );
    assert!(compact_near_zero
        .contract
        .get("attached_specs_omitted")
        .is_none());
}

#[test]
fn context_exhausted_oversized_lens_does_not_abort_later_lenses() {
    // Tier 6 lens packing: an oversized early lens returning an exhausted empty-items
    // payload must NOT abort subsequent smaller lenses when remaining budget is available.
    let mut non_abort_lenses = BTreeMap::new();
    non_abort_lenses.insert(
        "oversized".to_owned(),
        json!({ "items": [], "truncated": true, "total": 5 }),
    );
    non_abort_lenses.insert(
        "review_signals".to_owned(),
        json!({ "items": [{ "round": 1, "net_loc": 12 }] }),
    );
    let non_abort_provider = CompositeDomainProvider::with_module_flags(
        vec![Arc::new(LensMockProvider {
            domain: "code".to_owned(),
            lenses: non_abort_lenses,
        })],
        BTreeMap::new(),
    )
    .unwrap();
    let mut non_abort_req = base_request();
    non_abort_req.response_max_bytes = CLAIM_DEFAULT_MAX_BYTES;
    non_abort_req.gate.context = vec!["code.oversized".into(), "code.review_signals".into()];
    let non_abort_resp = build_claim_context(&non_abort_req, &non_abort_provider).unwrap();
    assert!(
        non_abort_resp
            .omitted_sections
            .contains(&"context:code.oversized".to_owned()),
        "oversized exhausted lens must be recorded as omitted: {:?}",
        non_abort_resp.omitted_sections
    );
    assert!(
        non_abort_resp
            .context_lenses
            .contains_key("code.review_signals"),
        "subsequent smaller lens must still be evaluated and included: {:?}",
        non_abort_resp.context_lenses
    );
}

#[test]
fn context_numeric_budget_decisions_dedup_per_task_scope() {
    let empty_provider = CompositeDomainProvider::default();
    // Tier 5 numeric budget decision dedup per task scope (`approved_max_net_loc`, `approved_budget:`,
    // `recipient_node_id` fallback, and non-approval JSON exclusion).
    let mut dedup_req = base_request();
    dedup_req.gate.context.clear();
    dedup_req.response_max_bytes = CLAIM_DEFAULT_MAX_BYTES;
    dedup_req.blackboard_items = [
        (1, Some("task:t1"), None, r#"{"approved_max_net_loc": 500}"#),
        (
            2,
            Some("task:t1:build"),
            None,
            r#"{"approved_max_net_loc": 750}"#,
        ),
        (
            3,
            None,
            Some("task:t1:build"),
            r#"{"approved_max_net_loc": 800}"#,
        ),
        (4, Some("task:t1"), None, "approved_budget: 900"),
        (
            5,
            Some("task:t1"),
            None,
            r#"{"note": "approved_budget: 999"}"#,
        ),
        (6, None, None, r#"{"approved_max_net_loc": 400}"#),
    ]
    .into_iter()
    .map(|(seq, node_id, recipient_node_id, payload)| {
        bb_rec(
            seq,
            node_id,
            recipient_node_id,
            BlackboardTopic::Decisions,
            "architect",
            "2026-11-17T10:00:00.000Z",
            payload.to_owned(),
        )
    })
    .collect();
    let dedup_resp = build_claim_context(&dedup_req, &empty_provider).unwrap();
    assert_eq!(
        dedup_resp.blackboard.len(),
        3,
        "repeated numeric budget raises on task:t1 (including recipient_node_id fallback) must collapse to 1 slot while non-approval JSON and run-wide decision keep their own: {:?}",
        dedup_resp.blackboard
    );
    let payloads: Vec<&str> = dedup_resp
        .blackboard
        .iter()
        .filter_map(|v| v["payload"].as_str())
        .collect();
    assert!(payloads.contains(&"approved_budget: 900"), "{payloads:?}");
    assert!(
        payloads.contains(&r#"{"note": "approved_budget: 999"}"#),
        "{payloads:?}"
    );
    assert!(
        payloads.contains(&r#"{"approved_max_net_loc": 400}"#),
        "{payloads:?}"
    );
}

#[test]
fn context_subtask_projection_and_evidence_ceiling_boundaries() {
    let empty_provider = CompositeDomainProvider::default();
    // Subtask projection (`2,048` B) & evidence (`1,536` B) raised-ceiling boundaries.
    let mut subtask_req = base_request();
    subtask_req.gate.context.clear();
    subtask_req.response_max_bytes = CLAIM_DEFAULT_MAX_BYTES;
    subtask_req.live_subtasks = vec![
        subtask(
            "s1",
            "Completed with mid-sized evidence (>512 B, <=1536 B)".to_owned(),
            SubtaskStatus::Completed,
            Some("e".repeat(900)),
        ),
        subtask(
            "s2",
            format!("Pending slice 2 {}", "p".repeat(250)),
            SubtaskStatus::Pending,
            None,
        ),
        subtask(
            "s3",
            format!("Pending slice 3 {}", "q".repeat(250)),
            SubtaskStatus::Pending,
            None,
        ),
    ];
    let subtask_resp = build_claim_context(&subtask_req, &empty_provider).unwrap();
    let projected = subtask_resp.contract["subtasks"]
        .as_array()
        .expect("live_subtasks > 1,024 B and <= 2,048 B must project cleanly");
    assert_eq!(projected.len(), 3, "{projected:?}");
    assert!(
        subtask_resp.contract.get("subtasks_omitted").is_none(),
        "{:?}",
        subtask_resp.contract
    );
    assert_eq!(
        projected[0]["evidence"].as_str().map(str::len),
        Some(900),
        "900 B evidence (> 512 B, <= 1,536 B) must be preserved intact: {projected:?}"
    );
    subtask_req.live_subtasks[0].evidence = Some("e".repeat(1_800));
    let subtask_capped = build_claim_context(&subtask_req, &empty_provider).unwrap();
    assert!(
        subtask_capped.contract["subtasks"][0]
            .get("evidence")
            .is_none(),
        "evidence > 1,536 B must be omitted cleanly: {:?}",
        subtask_capped.contract["subtasks"][0]
    );
    subtask_req.live_subtasks[0].evidence = None;
    for i in 4..=12 {
        subtask_req.live_subtasks.push(subtask(
            &format!("s{i}"),
            format!("Pending slice {i} {}", "r".repeat(250)),
            SubtaskStatus::Pending,
            None,
        ));
    }
    let subtask_overflow = build_claim_context(&subtask_req, &empty_provider).unwrap();
    assert!(
        subtask_overflow
            .contract
            .get("subtasks_omitted")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            > 0,
        "subtasks exceeding 2,048 B projection cap must record subtasks_omitted: {:?}",
        subtask_overflow.contract
    );
}

#[test]
fn context_code_workflow_orders_review_signals_before_heavy_lenses() {
    // Embedded `code` workflow places `code.review_signals` ahead of heavy code lenses on
    // both `tasks.arch_review` and `tasks.impl_review`.
    let code_wf = resolve_workflow_ref_with_dirs("code", None, None, None).unwrap();
    for (gate_id, heavy_lenses) in [
        ("arch_review", &["code.external_callers"][..]),
        ("impl_review", &["code.symbols", "code.tests"][..]),
    ] {
        let review_ctx: Vec<&str> = code_wf
            .gates
            .iter()
            .filter_map(|g| g.swarm.as_ref())
            .flat_map(|sw| sw.gates.iter())
            .find(|g| g.id == gate_id)
            .unwrap_or_else(|| panic!("code workflow must define tasks.{gate_id} gate"))
            .context
            .iter()
            .map(|entry| entry.as_str())
            .collect();
        let review_signals_idx = review_ctx
            .iter()
            .position(|l| *l == "code.review_signals")
            .unwrap_or_else(|| panic!("tasks.{gate_id} must declare code.review_signals"));
        for heavy in heavy_lenses {
            let heavy_idx = review_ctx
                .iter()
                .position(|l| l == heavy)
                .unwrap_or_else(|| panic!("tasks.{gate_id} must declare {heavy}"));
            assert!(
                review_signals_idx < heavy_idx,
                "code.review_signals ({review_signals_idx}) must precede {heavy} ({heavy_idx}) on tasks.{gate_id}: {review_ctx:?}"
            );
        }
    }
}

#[test]
fn lens_single_pass_template_tail_read_and_exact_json_deltas() {
    use crate::machine::gate::lens::Lens;

    // 1. Single-pass template expansion never recursively expands placeholders inside substituted values.
    let mut req = base_request();
    req.gate.context.clear();
    req.profile.guidance.insert(
        "g1".to_owned(),
        GuidanceEntry::Text("literal {blackboard} and {claim_json}".to_owned()),
    );
    let resp =
        GateContextAssembler::assemble(&req, &CompositeDomainProvider::default(), None).unwrap();
    let md = render_claim_prompt_markdown(&resp, Some("{contract}\n{guidance}\n{blackboard}"));
    assert!(md.contains("literal {blackboard} and {claim_json}"), "{md}");

    // 2. SeekFrom::End tail read handles multibyte UTF-8 boundary cleanly in memory.
    let content = format!("{}étail", "a".repeat(200));
    let len = content.len() as u64;
    let mut cursor = std::io::Cursor::new(content.as_bytes());
    let tail = super::diagnostics::read_tail_utf8(&mut cursor, len, 6).expect("tail");
    assert_eq!(tail, "étail");
    let full = super::diagnostics::read_tail_utf8(&mut cursor, len, 1024).expect("full");
    assert_eq!(full, content);

    // 3. Exact JSON delta helpers match serialized byte growth without magic offsets.
    let payload = json!({ "a": 1 });
    assert_eq!(
        Lens::json_field_delta("unresolved_findings", &payload),
        23 + acdd_core::format::json::estimate_json_bytes(&payload)
    );
    assert_eq!(
        Lens::json_field_delta("pre_task_slice", &payload),
        18 + acdd_core::format::json::estimate_json_bytes(&payload)
    );
    assert_eq!(
        Lens::json_array_item_delta("dependency_receipts", true, &payload),
        25 + acdd_core::format::json::estimate_json_bytes(&payload)
    );
    assert_eq!(
        Lens::json_array_item_delta("blackboard", true, &payload),
        16 + acdd_core::format::json::estimate_json_bytes(&payload)
    );
    assert_eq!(
        Lens::json_array_item_delta("blackboard", false, &payload),
        1 + acdd_core::format::json::estimate_json_bytes(&payload)
    );

    // 4. Full-detail reserve and omitted-section ceiling direction.
    assert_eq!(
        Lens::optional_target_cap(Lens::FULL_MAX_BYTES, Lens::FULL_MAX_BYTES, true),
        Lens::FULL_MAX_BYTES - 4_096
    );
    assert_eq!(
        Lens::optional_target_cap(Lens::COMPACT_MAX_BYTES, Lens::COMPACT_MAX_BYTES, false),
        Lens::COMPACT_MAX_BYTES
    );
    assert_eq!(Lens::omitted_budget_cap(100, 500, 1_000), 500);
    assert_eq!(Lens::omitted_budget_cap(600, 500, 1_000), 1_000);

    // 5. Blackboard pagination fetches beyond 100 entries with generation pinning.
    let total = 230usize;
    let mut seen = Vec::new();
    let all = super::paginate_open_blackboard(|offset, generation| {
        seen.push((offset, generation));
        let end = (offset + 100).min(total);
        let items = (offset..end)
            .map(|i| {
                let n = i64::try_from(i).expect("index fits in i64") + 1;
                BlackboardRecord {
                    id: Some(n),
                    run_id: RunId::new("run-1").unwrap(),
                    node_id: None,
                    recipient_node_id: None,
                    subtask_ref: None,
                    gate: None,
                    author: "w".to_owned(),
                    topic: BlackboardTopic::Notes,
                    status: BlackboardStatus::Open,
                    payload: format!("n-{i}"),
                    created_at: "2026-01-01T00:00:00Z".to_owned(),
                    mentions: Vec::new(),
                    thread_id: None,
                    seq: n,
                }
            })
            .collect();
        Ok(crate::types::BlackboardPage {
            items,
            total,
            generation: 42,
            limit: 100,
            offset,
        })
    })
    .expect("paginate");
    assert_eq!(all.len(), total);
    assert_eq!(seen, vec![(0, None), (100, Some(42)), (200, Some(42))]);
}
