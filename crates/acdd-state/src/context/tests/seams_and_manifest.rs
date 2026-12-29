use super::*;

#[test]
fn profile_gates_claim_context_window_budget_matrix() {
    let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let workflow_dirs = vec![".acdd/workflows".to_owned()];
    let provider = CompositeDomainProvider::with_module_flags(
        vec![Arc::new(LensMockProvider {
            domain: "docs".to_owned(),
            lenses: BTreeMap::from([
                (
                    "paths.instructions".to_owned(),
                    json!({
                        "directive": "MANDATORY: read repository rules for respective scope.",
                        "items": [{"path": "AGENTS.md", "headings": ["Instruction Authority", "Routes"]}]
                    }),
                ),
                (
                    "workspace_config".to_owned(),
                    json!({
                        "specs": {
                            "milestones": {
                                "patterns": ["docs/milestones"],
                                "default_draft_dir": "docs/milestones",
                                "prefixes": ["AC"],
                                "digits": 3,
                                "workflow": "code",
                                "next_ids": {"AC": "AC-010"}
                            }
                        },
                        "docs_roots": ["docs"],
                        "workflows_dirs": [".acdd/workflows"],
                        "available_workflows": ["code", "documentation", "hotfix"],
                        "architecture_zones": {"core": ["crates/core/**"]},
                        "limits": {"max_metadata_bytes": 2048},
                        "modules": {"preset": null, "enabled": [], "disabled": [], "domains": {}}
                    }),
                ),
                (
                    "paths.adrs".to_owned(),
                    json!({"items": [{"title": "ADR-0001", "path": "docs/adr/0001.md"}]}),
                ),
                (
                    "specs.memories".to_owned(),
                    json!({"items": [{"spec_id": "MEM-001", "ref": "single-owner", "summary": "Reuse canonical owners.", "path": "docs/memories/arch.md", "status": "active"}]}),
                ),
                (
                    "specs.audits".to_owned(),
                    json!({"items": [{"spec_id": "AUD-001", "ref": "sample-finding", "summary": "Sample audit finding.", "path": "docs/specs/audit/AUD-001.md", "status": "active"}]}),
                ),
                (
                    "invariants".to_owned(),
                    json!({
                        "items": [
                            {"id": "INV-SINGLE-OWNER", "path": "src/AGENTS.md", "rule": "Keep one canonical owner per subsystem."},
                            {"id": "INV-ENFORCED-RULE", "path": "docs/adr/0001.md", "line": 12, "rule": "Core stays leaf.", "enforced": true}
                        ]
                    }),
                ),
            ]),
        }),
        Arc::new(LensMockProvider {
            domain: "code".to_owned(),
            lenses: BTreeMap::from([
                (
                    "symbols".to_owned(),
                    json!({"items": [{"qualname": "crate::foo", "line": 10, "end_line": 20, "signature": "pub fn foo()"}]}),
                ),
                (
                    "tests".to_owned(),
                    json!({"items": [{"qualname": "crate::tests::foo_works", "path": "src/lib.rs", "line": 42}]}),
                ),
                (
                    "external_callers".to_owned(),
                    json!({"items": [{"symbol": "crate::foo", "path": "src/lib.rs", "caller_files": ["src/main.rs"]}]}),
                ),
                (
                    "review_signals".to_owned(),
                    json!({"round_deltas": [{"round": 1, "net_loc": 5}]}),
                ),
            ]),
        })],
        BTreeMap::new(),
    )
    .unwrap();

    for (label, workflow_ref) in [
        ("default", ".acdd/workflows/default.yaml"),
        ("hotfix", "hotfix"),
        ("documentation", "documentation"),
        ("code", "code"),
    ] {
        let profile = resolve_workflow_ref_with_dirs(
            workflow_ref,
            Some(&workspace_root),
            None,
            Some(&workflow_dirs),
        )
        .unwrap_or_else(|e| panic!("failed to resolve {label} workflow: {e}"));

        let mut leaf_gates: Vec<(String, GateDef, bool)> = Vec::new();
        for g in &profile.gates {
            if let Some(sw) = &g.swarm {
                for sub in &sw.gates {
                    leaf_gates.push((format!("{}.{}", g.id, sub.id), sub.clone(), true));
                }
            } else if g.gates.is_empty() {
                leaf_gates.push((g.id.clone(), g.clone(), false));
            } else {
                for sub in &g.gates {
                    leaf_gates.push((format!("{}.{}", g.id, sub.id), sub.clone(), false));
                }
            }
        }
        assert!(
            !leaf_gates.is_empty(),
            "{label} profile must declare leaf gates"
        );

        for (gate_label, gate, is_task) in leaf_gates {
            let mut req = base_request();
            req.profile = profile.clone();
            req.gate = gate;
            req.node.kind = NodeKind::Gate;
            req.node.task_ref = is_task.then(|| TaskRef::new("t1").unwrap());
            req.node.node_id = acdd_core::contracts::ids::NodeId::new(if is_task {
                format!("task:t1:{}", req.gate.id)
            } else {
                format!("root:{gate_label}")
            })
            .unwrap();
            req.response_max_bytes = CLAIM_DEFAULT_MAX_BYTES;
            let resp = build_claim_context(&req, &provider)
                .unwrap_or_else(|e| panic!("{label}/{gate_label} failed: {e}"));
            let md = render_claim_prompt_markdown(&resp, None);
            assert!(
                resp.total_bytes <= CLAIM_DEFAULT_MAX_BYTES,
                "{label}/{gate_label} JSON {} > {}",
                resp.total_bytes,
                CLAIM_DEFAULT_MAX_BYTES
            );
            assert!(
                md.len() <= CLAIM_DEFAULT_MAX_BYTES,
                "{label}/{gate_label} MD {} > {}",
                md.len(),
                CLAIM_DEFAULT_MAX_BYTES
            );
            assert!(
                resp.omitted_sections.is_empty(),
                "{label}/{gate_label} omitted sections: {:?}",
                resp.omitted_sections
            );
            assert!(
                !md.contains("```json"),
                "{label}/{gate_label} must not embed pretty JSON blocks"
            );
            if md.contains("## Workspace Configuration") {
                assert!(
                    md.contains("- spec `milestones`: `docs/milestones` (prefixes: [AC], digits: 3, workflow: `code`, next: AC=AC-010)"),
                    "{label}/{gate_label}: unexpected spec rendering:\n{md}"
                );
                assert!(
                    md.contains("- zone `core`: [crates/core/**]"),
                    "{label}/{gate_label}: missing zone rendering:\n{md}"
                );
                assert!(
                    !md.contains("``"),
                    "{label}/{gate_label}: empty backticks:\n{md}"
                );
            }
            if md.contains("## Governing Invariants") {
                assert!(
                    md.contains("- `INV-SINGLE-OWNER` (`src/AGENTS.md`): Keep one canonical owner per subsystem."),
                    "{label}/{gate_label}: missing plain invariant rendering:\n{md}"
                );
                assert!(
                    md.contains("- `INV-ENFORCED-RULE` [ENFORCED] (`docs/adr/0001.md:12`): Core stays leaf."),
                    "{label}/{gate_label}: missing [ENFORCED] invariant rendering:\n{md}"
                );
            }
            if let Some(guidance_md) = md.split("\n## Guidance\n").nth(1) {
                let guidance_section = guidance_md.split("\n## ").next().unwrap_or(guidance_md);
                if let (Some(hitl_pos), Some(sub_pos)) = (
                    guidance_section.find("- HITL"),
                    guidance_section.find("\n### "),
                ) {
                    assert!(
                        hitl_pos < sub_pos,
                        "{label}/{gate_label}: ungrouped HITL must precede ### subsections"
                    );
                }
            }
        }
    }
}

#[test]
fn context_proof_schema_pointer_manifest_and_non_circular_hints_matrix() {
    use crate::workflow::schema::ProofCatalogDef;
    use crate::workflow::ProofDef;
    use acdd_core::contracts::schema::SchemaDef;

    let mut req = base_request();
    req.gate.context.clear();
    let mut bp_schema = SchemaDef::object();
    bp_schema.required = vec!["blackboard_decision_id".to_owned(), "tasks".to_owned()];
    bp_schema.properties.insert(
        "blackboard_decision_id".to_owned(),
        SchemaDef {
            min_length: Some(1),
            ..SchemaDef::string()
        },
    );
    bp_schema.properties.insert(
        "tasks".to_owned(),
        SchemaDef {
            min_properties: Some(1),
            ..SchemaDef::object()
        },
    );
    req.profile.proofs.insert(
        "blueprint".to_owned(),
        ProofCatalogDef {
            description: Some("bp".to_owned()),
            schema: bp_schema.clone(),
            rejection_kinds: Vec::new(),
        },
    );
    req.gate.proof = ProofDef::ResolvedNamed {
        name: "blueprint".to_owned(),
        schema: Box::new(bp_schema),
    };
    let with_schema =
        GateContextAssembler::assemble(&req, &CompositeDomainProvider::default(), None).unwrap();
    assert_eq!(
        with_schema.contract["proof_schema"]["required"],
        json!(["blackboard_decision_id", "tasks"])
    );
    let schema_md = render_claim_prompt_markdown(&with_schema, None);
    assert!(schema_md.contains("### Proof Schema"), "{schema_md}");
    assert!(schema_md.contains("minLength=1"), "{schema_md}");

    // Omitted pre_task_slice populates pointer manifest and avoids circular `--detail full` hint when full_detail=true.
    let big_slice = json!({
        "summary": "x".repeat(4000),
        "predecessor_proofs": { "synthesize": { "cited_symbols": ["a"] } }
    });
    for is_full in [false, true] {
        let mut ptr_req = base_request();
        ptr_req.gate.context.clear();
        ptr_req.pre_task_slice = Some(big_slice.clone());
        ptr_req.proof_pointers = vec![
            "acdd show blueprint_synthesis.synthesize --artifact proof --run run-1".to_owned(),
        ];
        ptr_req.full_detail = is_full;
        ptr_req.response_max_bytes = 2200;
        ptr_req.hard_max_bytes = Some(4096);
        let resp =
            GateContextAssembler::assemble(&ptr_req, &CompositeDomainProvider::default(), None)
                .unwrap();
        assert!(resp.pre_task_slice.is_none());
        assert!(resp.omitted_sections.contains(&"pre_task_slice".to_owned()));
        assert_eq!(resp.omitted_proof_pointers, ptr_req.proof_pointers);
        let md = render_claim_prompt_markdown(&resp, None);
        assert!(
            md.contains("acdd show blueprint_synthesis.synthesize --artifact proof --run run-1"),
            "{md}"
        );
        // Check non-circular hint when `context_lenses` is also omitted.
        let mut lens_req = ptr_req.clone();
        lens_req.gate.context = vec!["code.symbols".into()];
        lens_req.pre_task_slice = None;
        lens_req.proof_pointers.clear();
        let mut lenses = BTreeMap::new();
        lenses.insert(
            "symbols".to_owned(),
            json!({"items": [], "truncated": true}),
        );
        let lens_provider = CompositeDomainProvider::with_module_flags(
            vec![Arc::new(LensMockProvider {
                domain: "code".to_owned(),
                lenses,
            })],
            BTreeMap::new(),
        )
        .unwrap();
        let lens_resp = GateContextAssembler::assemble(&lens_req, &lens_provider, None).unwrap();
        let lens_md = render_claim_prompt_markdown(&lens_resp, None);
        if is_full {
            assert!(
                lens_md.contains("Already at `--detail full` budget"),
                "{lens_md}"
            );
            assert!(
                lens_md.contains("acdd show --artifact proof --run run-1"),
                "full_detail hint must point at run-level show, got: {lens_md}"
            );
        } else {
            assert!(lens_md.contains("acdd context "), "{lens_md}");
        }
    }

    // ADR-0006 tier priority: Tier 3 omitted_proof_pointers must evict before Tier 2 unresolved_findings.
    let mut tier_req = base_request();
    tier_req.gate.context.clear();
    tier_req.unresolved_findings = Some(RejectionFindings {
        kind: RejectionKind::defect(),
        summary: "fix canonical owner".to_owned(),
        blackboard_message_id: Some(42),
        items: vec![FindingItem {
            severity: FindingSeverity::High,
            path: Some("src/lib.rs".to_owned()),
            message: "missing active-only check".to_owned(),
            remediation: "use resolve_active_run".to_owned(),
        }],
    });
    tier_req.pre_task_slice = Some(big_slice);
    tier_req.proof_pointers = vec![
        format!(
            "acdd show blueprint_synthesis.synthesize --artifact proof --run {}",
            "x".repeat(400)
        ),
        format!(
            "acdd show blueprint_synthesis.review --artifact proof --run {}",
            "y".repeat(400)
        ),
    ];
    let baseline_with_findings = {
        let mut r = tier_req.clone();
        r.pre_task_slice = None;
        r.proof_pointers.clear();
        r.response_max_bytes = 8192;
        r.hard_max_bytes = Some(8192);
        GateContextAssembler::assemble(&r, &CompositeDomainProvider::default(), None)
            .unwrap()
            .total_bytes
    };
    tier_req.response_max_bytes = baseline_with_findings + 120;
    tier_req.hard_max_bytes = Some(baseline_with_findings + 120);
    let tier_resp =
        GateContextAssembler::assemble(&tier_req, &CompositeDomainProvider::default(), None)
            .unwrap();
    assert!(
        tier_resp.unresolved_findings.is_some(),
        "Tier 2 unresolved_findings must not be evicted by Tier 3 omitted_proof_pointers"
    );
    assert!(
        tier_resp.omitted_proof_pointers.len() < tier_req.proof_pointers.len(),
        "expected Tier 3 omitted_proof_pointers to evict under tight cap: {:?}",
        tier_resp.omitted_proof_pointers
    );
}

#[test]
fn domain_context_req_forwards_graph_metadata_and_shard_baseline_fallback() {
    use acdd_core::ports::DomainTaskScope;
    use std::sync::Mutex;

    struct RecordingCodeProvider(Mutex<Vec<(String, DomainContextReq)>>);

    impl DomainProvider for RecordingCodeProvider {
        fn domain_id(&self) -> &str {
            "code"
        }

        fn capabilities(&self) -> DomainCapabilities {
            let mut symbols = ContextCapability::simple("symbols");
            symbols.input_schema.properties.insert(
                REFERENCE_PATTERNS_PARAM.to_owned(),
                acdd_core::contracts::schema::SchemaDef::array(
                    acdd_core::contracts::schema::SchemaDef::string(),
                ),
            );
            DomainCapabilities {
                context: vec![ContextCapability::simple("review_signals"), symbols],
                ..DomainCapabilities::default()
            }
        }

        fn execute_action(
            &self,
            _action: &str,
            _params: &Value,
            _idempotency_key: &str,
            _req: &DomainActionReq,
        ) -> Result<DomainActionResult, AcddError> {
            Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                "unused",
            ))
        }

        fn run_check(
            &self,
            _check: &str,
            _params: &Value,
            _req: &DomainCheckReq,
        ) -> Result<DomainCheckOutcome, AcddError> {
            Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                "unused",
            ))
        }

        fn provide_context(&self, lens: &str, req: &DomainContextReq) -> Result<Value, AcddError> {
            self.0.lock().unwrap().push((lens.to_owned(), req.clone()));
            Ok(json!({
                "round_deltas": [{ "round": 1, "net_loc": 3 }],
                "modified_existing_tests": [
                    { "path": "tests/[probe](target).rs", "added": 2, "removed": 1 },
                    { "path": "tests/`tick`.rs", "added": 1, "removed": 0 }
                ],
                "path": "tests/\r\n`edge`.rs"
            }))
        }
    }

    let recorded = Arc::new(RecordingCodeProvider(Mutex::new(Vec::new())));
    let provider =
        CompositeDomainProvider::with_module_flags(vec![recorded.clone()], BTreeMap::new())
            .unwrap();

    // 1. Undeclared lens never invokes provide_context.
    let mut undeclared_req = base_request();
    undeclared_req.gate.context.clear();
    let undeclared_resp = build_claim_context(&undeclared_req, &provider).unwrap();
    assert!(!undeclared_resp
        .context_lenses
        .contains_key("code.review_signals"));
    assert!(recorded.0.lock().unwrap().is_empty());

    // 2. Declared code.review_signals forwards shard-root baseline_ref fallback, candidate_tree,
    //    chronological non-zero rejected_claim_trees, and reserved_task_scopes.
    let mut req = base_request();
    req.gate.id = "review".to_owned();
    // The undeclared lens keeps its own parameters and never receives the slice's reference patterns.
    let lens_params = json!({"window": 3});
    req.gate.context = vec![crate::workflow::schema::ContextEntry {
        context: "code.review_signals".to_owned(),
        with: lens_params.clone(),
    }];
    req.pre_task_slice = Some(json!({ REFERENCE_PATTERNS_PARAM: ["src/a.rs::f"] }));
    let tree_r1 = TreeOid::new("a".repeat(40)).unwrap();
    let tree_r2 = TreeOid::new("b".repeat(40)).unwrap();
    let shard_base = CommitOid::new("c".repeat(40)).unwrap();
    req.shard_baseline_ref = Some(shard_base.to_string());
    req.rejected_claim_trees = vec![tree_r1.clone()];
    req.candidate_tree = tree_r2.clone();
    req.reserved_task_scopes = vec![DomainTaskScope {
        task_ref: TaskRef::new("t2").unwrap(),
        scope: vec!["src/other.rs".to_owned()],
    }];

    let resp = build_claim_context(&req, &provider).unwrap();
    assert!(resp.context_lenses.contains_key("code.review_signals"));
    let md = render_claim_prompt_markdown(&resp, None);
    assert!(md.contains("code.review_signals"), "{md}");
    assert!(md.contains("`tests/[probe](target).rs`"), "{md}");
    assert!(md.contains("``tests/`tick`.rs``"), "{md}");
    assert!(md.contains("``tests/\\r\\n`edge`.rs``"), "{md}");

    let calls = recorded.0.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "review_signals");
    assert_eq!(
        calls[0].1.baseline_ref.as_deref(),
        Some(shard_base.as_str())
    );
    assert_eq!(calls[0].1.candidate_tree.as_ref(), Some(&tree_r2));
    assert_eq!(calls[0].1.rejected_claim_trees, vec![tree_r1]);
    assert_eq!(calls[0].1.reserved_task_scopes, req.reserved_task_scopes);
    assert_eq!(calls[0].1.params, lens_params);

    // 3. Zero candidate_tree maps cleanly to candidate_tree: None.
    drop(calls);
    req.candidate_tree = TreeOid::new("0".repeat(40)).unwrap();
    let _ = build_claim_context(&req, &provider).unwrap();
    let calls = recorded.0.lock().unwrap();
    assert_eq!(calls[1].1.candidate_tree, None);

    // 4. A lens declaring `reference_patterns` receives the slice's patterns beside its own parameters.
    drop(calls);
    req.gate.context[0].context = "code.symbols".to_owned();
    let _ = build_claim_context(&req, &provider).unwrap();
    let calls = recorded.0.lock().unwrap();
    assert_eq!(
        calls[2].1.params,
        json!({"window": 3, REFERENCE_PATTERNS_PARAM: ["src/a.rs::f"]})
    );
}

#[test]
fn baseline_ref_and_deferred_public_seams_in_memory_matrix() {
    use crate::types::{ArtifactKind, GateArtifactRecord, GateClaimRecord};
    let mut base = base_request();
    base.node.isolation = IsolationMode::InPlace;
    base.node.node_id = acdd_core::contracts::ids::NodeId::new("task:t1:build").unwrap();
    base.node.parent_id = Some(acdd_core::contracts::ids::NodeId::new("task:t1").unwrap());
    let zero = TreeOid::new("0".repeat(40)).unwrap();
    let t1 = TreeOid::new("1".repeat(40)).unwrap();
    let t2 = TreeOid::new("2".repeat(40)).unwrap();
    let t_parent = TreeOid::new("3".repeat(40)).unwrap();
    let commit = CommitOid::new("4".repeat(40)).unwrap();
    base.node.claim_tree = Some(t2.clone());
    base.node.baseline_commit = Some(commit.clone());

    let task_container = GateNodeRecord {
        node_id: acdd_core::contracts::ids::NodeId::new("task:t1").unwrap(),
        parent_id: None,
        kind: NodeKind::Container,
        gate_id: acdd_core::contracts::ids::NodeGateId::task_container(),
        claim_tree: None,
        ..base.node.clone()
    };
    let review_node = GateNodeRecord {
        node_id: acdd_core::contracts::ids::NodeId::new("task:t1:review").unwrap(),
        gate_id: acdd_core::contracts::ids::NodeGateId::new("review").unwrap(),
        ..base.node.clone()
    };
    let t2_open = GateNodeRecord {
        node_id: acdd_core::contracts::ids::NodeId::new("task:t2").unwrap(),
        parent_id: None,
        kind: NodeKind::Container,
        task_ref: Some(TaskRef::new("t2").unwrap()),
        gate_id: acdd_core::contracts::ids::NodeGateId::task_container(),
        status: NodeStatus::Ready,
        ..base.node.clone()
    };
    let t3_done = GateNodeRecord {
        node_id: acdd_core::contracts::ids::NodeId::new("task:t3").unwrap(),
        parent_id: None,
        kind: NodeKind::Container,
        task_ref: Some(TaskRef::new("t3").unwrap()),
        gate_id: acdd_core::contracts::ids::NodeGateId::task_container(),
        status: NodeStatus::Completed,
        ..base.node.clone()
    };
    let pre_gate = GateNodeRecord {
        node_id: acdd_core::contracts::ids::NodeId::new("root:blueprint_synthesis.synthesize")
            .unwrap(),
        parent_id: Some(
            acdd_core::contracts::ids::NodeId::new("root:blueprint_synthesis").unwrap(),
        ),
        task_ref: None,
        gate_id: acdd_core::contracts::ids::NodeGateId::new("synthesize").unwrap(),
        seq_order: 0,
        status: NodeStatus::Completed,
        ..base.node.clone()
    };
    let pre_cont = GateNodeRecord {
        node_id: acdd_core::contracts::ids::NodeId::new("root:blueprint_synthesis").unwrap(),
        parent_id: None,
        kind: NodeKind::Container,
        task_ref: None,
        gate_id: acdd_core::contracts::ids::NodeGateId::new("blueprint_synthesis").unwrap(),
        seq_order: 0,
        status: NodeStatus::Completed,
        ..base.node.clone()
    };
    let tasks_cont = GateNodeRecord {
        node_id: acdd_core::contracts::ids::NodeId::new("tasks#0").unwrap(),
        parent_id: None,
        kind: NodeKind::Container,
        task_ref: None,
        gate_id: acdd_core::contracts::ids::NodeGateId::new("tasks").unwrap(),
        seq_order: 1,
        ..base.node.clone()
    };
    let integration = GateNodeRecord {
        node_id: acdd_core::contracts::ids::NodeId::new("root:integration_review").unwrap(),
        parent_id: None,
        task_ref: None,
        gate_id: acdd_core::contracts::ids::NodeGateId::new("integration_review").unwrap(),
        ..base.node.clone()
    };
    let mk_claim = |id, nid: &str, rev, tree: &TreeOid, at: &str| GateClaimRecord {
        claim_id: Some(id),
        run_id: base.run.run_id.clone(),
        node_id: acdd_core::contracts::ids::NodeId::new(nid).unwrap(),
        claim_revision: rev,
        worker_id: base.worker_id.clone(),
        session_fingerprint: None,
        worktree: "/tmp/ws".to_owned(),
        span_id: "0123456789abcdef".parse().expect("valid span id"),
        claim_tree: tree.clone(),
        claimed_at: at.to_owned(),
        ended_at: None,
        outcome: ClaimOutcome::Active,
    };

    let mut snap = crate::types::RunGraphSnapshot {
        run: base.run.clone(),
        nodes: vec![
            task_container.clone(),
            base.node.clone(),
            review_node.clone(),
            t2_open,
            t3_done,
            pre_gate,
            pre_cont,
            tasks_cont,
            integration.clone(),
        ],
        dependencies: Vec::new(),
        subtasks: Vec::new(),
        claims: vec![
            mk_claim(2, "task:t1:build", 2, &t2, "2026-01-01T00:02:00Z"),
            mk_claim(1, "task:t1:build", 1, &t1, "2026-01-01T00:01:00Z"),
            mk_claim(3, "task:t1:review", 1, &t2, "2026-01-01T00:03:00Z"),
            mk_claim(4, "root:integration_review", 1, &t1, "2026-01-01T00:04:00Z"),
            mk_claim(5, "root:integration_review", 2, &t2, "2026-01-01T00:05:00Z"),
        ],
        traces: Vec::new(),
        artifacts: vec![GateArtifactRecord {
            snapshot_commit: None,
            run_id: base.run.run_id.clone(),
            node_id: acdd_core::contracts::ids::NodeId::new("root:blueprint_synthesis.synthesize")
                .unwrap(),
            claim_revision: 1,
            kind: ArtifactKind::Proof,
            payload_json: json!({
                "tasks": {
                    "t1": {
                        "outgoing_seams": [
                            { "target_task": "t2", "contract_type": "shared_type", "contract_ref": "crate::open_seam", "specification": "ok" },
                            { "target_task": "t3", "contract_type": "shared_type", "contract_ref": "crate::done_seam", "specification": "done" },
                            { "target_task": "t2", "contract_type": "shared_type", "contract_ref": "  ", "specification": "blank" }
                        ]
                    }
                }
            })
            .to_string(),
            created_at: "2026-01-01T00:00:00Z".to_owned(),
        }],
    };
    assert_eq!(
        baseline_ref_for_node(&snap, &base.node).as_deref(),
        Some(t1.as_str())
    );
    assert_eq!(
        baseline_ref_for_node(&snap, &review_node).as_deref(),
        Some(t1.as_str())
    );
    // Root gates prefer the run's immutable target_base_commit over their own claim_tree.
    assert_eq!(
        baseline_ref_for_node(&snap, &integration).as_deref(),
        snap.run.target_base_commit.as_ref().map(|c| c.as_str())
    );
    assert_eq!(
        slices::extract_deferred_public_seams(&snap, &base.node),
        vec!["crate::open_seam".to_owned()]
    );
    assert!(slices::extract_deferred_public_seams(&snap, &integration).is_empty());

    // Zero claim falls back to parent_task.claim_tree; Worktree uses baseline_commit.
    snap.claims = vec![mk_claim(
        1,
        "task:t1:build",
        1,
        &zero,
        "2026-01-01T00:01:00Z",
    )];
    snap.nodes[0].claim_tree = Some(t_parent.clone());
    assert_eq!(
        baseline_ref_for_node(&snap, &base.node).as_deref(),
        Some(t_parent.as_str())
    );
    let mut wt_node = base.node.clone();
    wt_node.isolation = IsolationMode::Worktree;
    assert_eq!(
        baseline_ref_for_node(&snap, &wt_node).as_deref(),
        Some(commit.as_str())
    );
}
