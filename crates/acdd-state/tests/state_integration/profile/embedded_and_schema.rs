use super::*;

fn validation_opts(
    providers: &CompositeDomainProvider,
    require_bound_commands: bool,
) -> WorkflowValidationOptions<'_> {
    WorkflowValidationOptions {
        domain_providers: Some(providers),
        acdd_modules: None,
        require_bound_commands,
        spec_collections: None,
    }
}

fn disabled_module(name: &str) -> SubsystemRegistry {
    SubsystemRegistry {
        disabled: BTreeSet::from([name.to_owned()]),
        ..SubsystemRegistry::default()
    }
}

#[test]
fn embedded_workflows_resolve_and_validate_matrix() {
    let providers = code_and_docs_providers();
    let code_docs_disabled = disabled_code_and_docs_modules();
    let docs_disabled = disabled_module("docs");
    let code_disabled = disabled_module("code");

    // 1. Embedded workflows matrix (`base`, `code`, `documentation`; `"workspace"`, `"in_place"`, `"audit"`, `"spec_planning"` removed from embedded).
    for removed in ["workspace", "in_place", "audit", "spec_planning"] {
        assert!(
            embedded_workflow(removed).is_none(),
            "removed embedded workflow '{removed}' must not exist"
        );
        let err = resolve_workflow_ref_with_dirs(removed, None, None, None).unwrap_err();
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{removed}");
    }

    type EmbeddedCase<'a> = (
        &'a str,
        Option<&'a SubsystemRegistry>,
        bool,
        Result<(), ErrorCode>,
    );
    let cases: &[EmbeddedCase<'_>] = &[
        ("base", Some(&code_docs_disabled), false, Ok(())),
        ("base", None, false, Ok(())),
        ("base", None, true, Ok(())),
        ("code", None, false, Ok(())),
        ("code", None, true, Err(ErrorCode::CommandUnbound)),
        (
            "code",
            Some(&code_docs_disabled),
            false,
            Err(ErrorCode::DomainCapabilityUnavailable),
        ),
        ("documentation", None, false, Ok(())),
        ("documentation", None, true, Ok(())),
        (
            "documentation",
            Some(&docs_disabled),
            false,
            Err(ErrorCode::DomainCapabilityUnavailable),
        ),
        (
            "documentation",
            Some(&code_disabled),
            false,
            Err(ErrorCode::DomainCapabilityUnavailable),
        ),
        (
            "documentation",
            Some(&code_docs_disabled),
            false,
            Err(ErrorCode::DomainCapabilityUnavailable),
        ),
        ("debloat", None, false, Ok(())),
        ("debloat", None, true, Err(ErrorCode::CommandUnbound)),
        (
            "debloat",
            Some(&docs_disabled),
            false,
            Err(ErrorCode::DomainCapabilityUnavailable),
        ),
        (
            "debloat",
            Some(&code_disabled),
            false,
            Err(ErrorCode::DomainCapabilityUnavailable),
        ),
        (
            "debloat",
            Some(&code_docs_disabled),
            false,
            Err(ErrorCode::DomainCapabilityUnavailable),
        ),
    ];

    for &(name, mods, require_bound, expected) in cases {
        let resolved =
            resolve_workflow_ref_with_dirs(name, None, mods, None).expect("embedded resolves");
        let opts = WorkflowValidationOptions {
            domain_providers: Some(&providers),
            acdd_modules: mods,
            require_bound_commands: require_bound,
            spec_collections: None,
        };
        let res = validate_workflow(&resolved, &opts);
        match expected {
            Ok(()) => assert!(
                res.is_ok(),
                "{name} (require_bound={require_bound}): {res:?}"
            ),
            Err(code) => {
                let err = res.expect_err("expected error");
                assert_eq!(err.code, code, "{name}: {err}");
            }
        }
    }

    // 2. Embedded `debloat` parallel audit container + independent triage shape.
    let debloat = resolve_workflow_ref_with_dirs("debloat", None, None, None).unwrap();
    let debloat_audit = debloat.gates.iter().find(|g| g.id == "audit").unwrap();
    assert_eq!(debloat_audit.mode, acdd_core::GateMode::Parallel);
    let debloat_audit_children: Vec<&str> =
        debloat_audit.gates.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(
        debloat_audit_children,
        vec![
            "metrics_hygiene",
            "logic_duplication",
            "security_boundaries",
            "architecture_contracts",
        ]
    );
    let debloat_triage = debloat.gates.iter().find(|g| g.id == "triage").unwrap();
    assert_eq!(
        debloat_triage.agent.as_deref(),
        Some("independent_reviewer")
    );
    assert_eq!(
        debloat_triage
            .independent_from
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        vec![
            "audit.metrics_hygiene",
            "audit.logic_duplication",
            "audit.security_boundaries",
            "audit.architecture_contracts",
        ]
    );

    // 3. Live `skills/acdd/references/acdd-workflow-examples/audit.yaml` parses and validates cleanly.
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let audit_example = resolve_workflow_ref_with_dirs(
        "skills/acdd/references/acdd-workflow-examples/audit.yaml",
        Some(&repo_root),
        None,
        None,
    )
    .expect("live audit.yaml example must resolve");
    validate_workflow(&audit_example, &validation_opts(&providers, true))
        .expect("live audit.yaml example must validate");
    let ex_analyze = audit_example
        .gates
        .iter()
        .find(|g| g.id == "analyze")
        .unwrap();
    assert_eq!(ex_analyze.mode, acdd_core::GateMode::Parallel);
    let ex_children: Vec<&str> = ex_analyze.gates.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(
        ex_children,
        vec![
            "metrics_hygiene",
            "logic_duplication",
            "security_boundaries",
            "architecture_contracts",
        ]
    );
    let ex_triage = audit_example
        .gates
        .iter()
        .find(|g| g.id == "triage")
        .unwrap();
    assert_eq!(
        ex_triage
            .independent_from
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        vec![
            "analyze.metrics_hygiene",
            "analyze.logic_duplication",
            "analyze.security_boundaries",
            "analyze.architecture_contracts",
        ]
    );

    // 4. All three `inherit: audit` example overlays resolve and validate with `audit.yaml` present.
    let ex_dir = repo_root.join("skills/acdd/references/acdd-workflow-examples");
    let tmp = acdd_core::fs::temp::ScopedTempDir::create("contextunity-test-audit-overlays")
        .expect("temp dir");
    let wf_dir = tmp.path().join(".acdd/workflows");
    std::fs::create_dir_all(&wf_dir).unwrap();
    std::fs::copy(ex_dir.join("audit.yaml"), wf_dir.join("audit.yaml")).unwrap();
    for overlay in [
        "security-sast.workflow.yaml",
        "pr-code-review.workflow.yaml",
        "architecture-hygiene.workflow.yaml",
    ] {
        std::fs::copy(ex_dir.join(overlay), wf_dir.join(overlay)).unwrap();
        let resolved = resolve_workflow_ref_with_dirs(
            &format!(".acdd/workflows/{overlay}"),
            Some(tmp.path()),
            None,
            None,
        )
        .unwrap_or_else(|e| panic!("overlay {overlay} failed to resolve: {e}"));
        validate_workflow(&resolved, &validation_opts(&providers, true))
            .unwrap_or_else(|e| panic!("overlay {overlay} failed to validate: {e}"));
        let ov_analyze = resolved.gates.iter().find(|g| g.id == "analyze").unwrap();
        assert_eq!(ov_analyze.mode, acdd_core::GateMode::Parallel, "{overlay}");
        assert_eq!(ov_analyze.gates.len(), 4, "{overlay}");
    }
}

#[test]
fn embedded_code_profile_shape_and_dispatch_plan() {
    let base_p = resolve_workflow_ref_with_dirs("base", None, None, None).unwrap();
    assert_eq!(base_p.default_tools.len(), 7);
    assert!(base_p.gates.is_empty());

    let code_p = resolve_workflow_ref_with_dirs("code", None, None, None).unwrap();
    assert_eq!(
        code_p.agents["independent_reviewer"].reuse.policy,
        acdd_core::AgentReuseMode::Never
    );
    assert_eq!(
        code_p.agents["builder"].reuse.policy,
        acdd_core::AgentReuseMode::OnReject
    );
    assert_eq!(code_p.default_tools.len(), 17);
    assert!(code_p.default_tools.contains(&"code_map_lint".to_owned()));
    assert!(code_p.tags.contains("docs"));
    assert!(code_p.agents["independent_reviewer"]
        .guidance
        .as_deref()
        .is_some_and(|g| g.contains("fresh") && g.contains("distinct")));
    assert!(match &code_p.guidance["task.review"] {
        GuidanceEntry::Structured(s) => s
            .criteria
            .iter()
            .any(|c| c.contains("duplicates") && c.contains("dead_tails")),
        GuidanceEntry::Text(t) => t.contains("duplicates") && t.contains("dead_tails"),
    });
    let code_bp_rev = code_p
        .gates
        .iter()
        .find(|g| g.id == "blueprint_synthesis")
        .and_then(|g| g.gates.iter().find(|c| c.id == "review"))
        .unwrap();
    assert!(matches!(
        &code_bp_rev.proof,
        ProofDef::Named(name) if name == "blueprint_review"
    ));
    assert!(code_p.proofs.contains_key("blueprint_review"));
    for raw in [r#""lint""#, r#"{"check":"lint"}"#] {
        let err = serde_json::from_str::<acdd_state::workflow::schema::CheckRef>(raw)
            .expect_err("unqualified CheckRef must fail");
        let msg = err.to_string();
        assert!(
            msg.contains("lint") && msg.contains("<domain>.<check>"),
            "unexpected CheckRef error: {msg}"
        );
    }
    for key in ["milestone.synthesis", "milestone.blueprint_review"] {
        let rendered = serde_json::to_string(&code_p.guidance[key]).unwrap();
        assert!(
            rendered.len() <= 1_000,
            "{key} guidance must remain concise pointer (got {} bytes): {rendered}",
            rendered.len()
        );
        assert!(
            rendered.contains("contract-planning"),
            "{key} must point to contract-planning: {rendered}"
        );
    }
    let code_tasks = code_p
        .gates
        .iter()
        .find_map(|g| g.swarm.as_ref())
        .expect("tasks swarm block");
    assert!(!code_tasks
        .gates
        .iter()
        .any(|g| g.id == "contract" || g.id == "contract_review"));
    let code_build = code_tasks.gates.iter().find(|g| g.id == "build").unwrap();
    let code_arch_review = code_tasks
        .gates
        .iter()
        .find(|g| g.id == "arch_review")
        .unwrap();
    let code_review = code_tasks
        .gates
        .iter()
        .find(|g| g.id == "impl_review")
        .unwrap();
    assert_eq!(code_build.save.post_action(), SaveAction::Snapshot);
    assert_eq!(
        code_build.pass.as_ref().map(|g| g.as_str()),
        Some("arch_review")
    );
    assert_eq!(
        code_arch_review.pass.as_ref().map(|g| g.as_str()),
        Some("impl_review")
    );
    assert_eq!(
        code_review.pass.as_ref().map(|g| g.as_str()),
        Some("deliver")
    );
    assert_eq!(
        code_review.fail,
        Some(FailRouting::Routes(vec![
            FailRouteEntry {
                kind: RejectionKind::architectural_drift(),
                to: GateId::new("rearchitect").unwrap(),
                reset_context: true,
            },
            FailRouteEntry {
                kind: RejectionKind::defect(),
                to: GateId::new("build").unwrap(),
                reset_context: false,
            },
            FailRouteEntry {
                kind: RejectionKind::new("minor_defect").unwrap(),
                to: GateId::new("quick_fix").unwrap(),
                reset_context: false,
            },
        ]))
    );
    assert_eq!(
        code_review.on_exhausted.as_ref().map(|g| g.as_str()),
        Some("rearchitect")
    );
    assert_eq!(code_p.limits.max_review_cycles, 5);
    assert!(code_p
        .protected_paths
        .iter()
        .any(|p| p == ".acdd/workflows/**"));
    assert!(code_p.protected_paths.iter().any(|p| p == ".acdd/lint/**"));
    for key in ["task.quick_fix", "milestone.reconcile"] {
        let rendered = serde_json::to_string(&code_p.guidance[key]).unwrap();
        assert!(
            rendered.len() <= 1_000,
            "{key} guidance must remain <= 1000 bytes (got {}): {rendered}",
            rendered.len()
        );
    }
    let code_quick_fix = code_tasks
        .gates
        .iter()
        .find(|g| g.id == "quick_fix")
        .unwrap();
    assert_eq!(code_quick_fix.checks[0].check, "code.diff_bounds");
    assert_eq!(
        code_quick_fix.checks[0].with,
        json!({ "against_gate": "build", "max_changed_lines": 200, "allow_new_files": false })
    );
    let code_reconcile = code_p.gates.iter().find(|g| g.id == "reconcile").unwrap();
    assert_eq!(
        code_reconcile.allow_protected_paths,
        vec![".acdd/lint/**".to_owned()]
    );
    assert!(!code_reconcile.scope.iter().any(|s| s == "ROADMAP.md"));
    assert!(!code_reconcile.scope.iter().any(|s| s == "website/**"));
    assert_eq!(code_reconcile.save.post_action(), SaveAction::Commit);
    assert_eq!(code_build.checks.len(), 2);
    assert_eq!(code_build.checks[0].check, "code.seam");
    assert_eq!(code_build.checks[1].check, "lint.lint");
    assert_eq!(
        code_build.checks[1].with,
        json!({ "categories": ["arch", "syntax", "docs", "duplicates", "dead_tails", "cycles"] })
    );
    let code_run_tests = code_p.gates.iter().find(|g| g.id == "run_tests").unwrap();
    assert_eq!(code_run_tests.checks.len(), 1);
    assert_eq!(code_run_tests.checks[0].check, "lint.lint");
    assert_eq!(
        code_run_tests.checks[0].with,
        json!({ "categories": ["arch", "syntax", "docs", "duplicates", "dead_tails", "cycles"] })
    );
    assert!(
        code_build.tools.is_none(),
        "inherited tools must stay deduplicated as None"
    );
    assert_eq!(code_p.effective_tools(code_build).len(), 17);
    assert_eq!(
        code_build.context.first().map(ContextEntry::as_str),
        Some("paths.instructions")
    );
    let code_rearch = code_tasks
        .gates
        .iter()
        .find(|g| g.id == "rearchitect")
        .unwrap();
    assert_eq!(code_rearch.pass.as_ref().map(|g| g.as_str()), Some("build"));
    assert_eq!(code_rearch.max_attempts, 3);
    assert_eq!(
        code_rearch.context,
        vec![
            "paths.instructions",
            "paths.adrs",
            "docs.invariants",
            "code.symbols"
        ]
    );
    let plan = code_p.dispatch_plan();
    let plan_cursors: Vec<&str> = plan.iter().map(|g| g.cursor.as_str()).collect();
    assert_eq!(
        plan_cursors,
        vec![
            "blueprint_synthesis.synthesize",
            "blueprint_synthesis.review",
            "tasks.build",
            "tasks.arch_review",
            "tasks.impl_review",
            "tasks.quick_fix",
            "tasks.deliver",
            "tasks.rearchitect",
            "reconcile",
            "run_tests",
            "polish",
            "quick_polish",
            "integration_review",
            "handoff",
        ]
    );
    assert_eq!(plan[2].agent.as_deref(), Some("builder"));
    assert_eq!(plan[2].mode, Some(RoleExecutionMode::Subagent));
    assert_eq!(
        plan[2].reuse.as_ref().map(|r| r.policy),
        Some(acdd_core::AgentReuseMode::OnReject)
    );
    assert_eq!(plan[9].agent, None);
    assert_eq!(plan[9].command.as_deref(), Some("verify_all"));
    assert!(
        plan.iter().all(|g| g.guidance.is_none()),
        "dispatch_plan at start must omit per-role guidance: {plan:?}"
    );

    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let repo_p = resolve_workflow_ref_with_dirs(
        ".acdd/workflows/default.yaml",
        Some(&repo_root),
        None,
        None,
    )
    .unwrap();
    let repo_plan = repo_p.dispatch_plan();
    let handoff = repo_plan.iter().find(|g| g.cursor == "handoff").unwrap();
    assert_eq!(handoff.agent.as_deref(), Some("coordinator"));
    assert_eq!(handoff.mode, Some(RoleExecutionMode::Subagent));
    assert_eq!(handoff.models, repo_p.agents["coordinator"].models);
    let build = repo_plan
        .iter()
        .find(|g| g.cursor == "tasks.build")
        .unwrap();
    assert_eq!(build.mode, Some(RoleExecutionMode::Subagent));
    assert_eq!(build.models, repo_p.agents["builder"].models);
    let custom_models = resolve_workflow_from_str_with_dirs(
        "version: 2\ninherit: code\nagents:\n  builder:\n    models: ['model-a', 'model-b:high']\n",
        "custom",
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let custom_build = custom_models
        .dispatch_plan()
        .into_iter()
        .find(|g| g.cursor == "tasks.build")
        .unwrap();
    assert_eq!(
        custom_build
            .models
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        vec!["model-a", "model-b:high"]
    );

    let code_deliver = code_tasks.gates.iter().find(|g| g.id == "deliver").unwrap();
    assert!(code_deliver.save.immutable());
    assert_eq!(code_deliver.save.post_action(), SaveAction::Commit);

    let code_handoff = code_p.gates.iter().find(|g| g.id == "handoff").unwrap();
    assert!(code_handoff.save.immutable());
    assert!(code_handoff.save.archive());
    assert!(code_handoff.save.prune());

    let code_polish = code_p.gates.iter().find(|g| g.id == "polish").unwrap();
    assert!(code_polish.scope.iter().any(|s| s == "paths.docs"));
    assert!(code_polish.scope.iter().any(|s| s == "paths.instructions"));
    assert!(!code_polish.scope.iter().any(|s| s == "website/**"));
    assert!(!code_polish.scope.iter().any(|s| s == "ROADMAP.md"));
    let repo_polish = repo_p.gates.iter().find(|g| g.id == "polish").unwrap();
    assert!(repo_polish.scope.iter().any(|s| s == "ROADMAP.md"));
    assert!(repo_polish.scope.iter().any(|s| s == "website/**"));
    let repo_reconcile = repo_p.gates.iter().find(|g| g.id == "reconcile").unwrap();
    assert!(repo_reconcile.scope.iter().any(|s| s == "ROADMAP.md"));
    assert!(repo_reconcile.scope.iter().any(|s| s == "website/**"));
    assert_eq!(
        repo_reconcile.allow_protected_paths,
        vec![".acdd/lint/**".to_owned()]
    );
    let repo_run_tests = repo_p.gates.iter().find(|g| g.id == "run_tests").unwrap();
    assert!(
        repo_run_tests.need.is_empty(),
        "run_tests must not pin need: [reconcile]"
    );
    let hotfix_p =
        resolve_workflow_ref_with_dirs(".acdd/workflows/hotfix.yaml", Some(&repo_root), None, None)
            .unwrap();
    assert!(
        !hotfix_p.gates.iter().any(|g| g.id == "reconcile"),
        "hotfix.yaml must skip reconcile"
    );
}

#[test]
fn inline_audit_workflow_readonly_triage_closes_container() {
    let audit_raw = r#"
version: 2
inherit: base
git: { isolation: in_place, worktrees: manual }
save: none
tags: [default, docs]
default_tools: [code_map_overview, acdd_search, code_map_inspect, code_map_impact, code_map_analyze, code_map_explain, code_map_query, code_map_lint, ast_grep_search, get_doc, acdd_read, acdd_guide, acdd_state, acdd_claim, acdd_verify, acdd_submit, acdd_blackboard]
agents:
  auditor: { mode: subagent, reuse: on_reject }
  independent_reviewer: { mode: subagent, reuse: never }
gates:
  - id: recon
    agent: auditor
    save: none
    pass: analyze
  - id: analyze
    agent: auditor
    need: [recon]
    save: none
    pass: triage
  - id: triage
    agent: independent_reviewer
    need: [recon, analyze]
    save: { readonly: { immutable: true, report: ".acdd/reports/{run_name}.md" } }
"#;
    let audit_p =
        resolve_workflow_from_str_with_dirs(audit_raw, "audit", None, None, None, None).unwrap();
    assert_eq!(audit_p.git.isolation, IsolationMode::InPlace);
    assert_eq!(audit_p.git.worktrees, WorktreeLifecycle::Manual);
    assert_eq!(audit_p.save, SaveAction::None);
    assert_eq!(audit_p.default_tools.len(), 17);
    assert!(audit_p.default_tools.contains(&"code_map_lint".to_owned()));
    let audit_gate_ids: Vec<&str> = audit_p.gates.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(audit_gate_ids, vec!["recon", "analyze", "triage"]);
    let triage = audit_p.gates.iter().find(|g| g.id == "triage").unwrap();
    assert!(!triage.save.produces_receipt());
    assert!(matches!(
        triage.save,
        acdd_state::workflow::SavePolicy::Readonly(ref o) if o.immutable
    ));
    let audit_mprof = acdd_state::usecases::lifecycle::to_machine_profile(&audit_p, None).unwrap();
    let audit_snap = acdd_state::machine::build_initial_run_graph(
        &audit_mprof,
        &acdd_state::machine::BuildGraphInput {
            run_id: acdd_core::contracts::ids::RunId::new("run-audit-ro").unwrap(),
            run_name: acdd_core::contracts::ids::RunName::new("AC-AUDIT").unwrap(),
            collection: None,
            workspace: "/repo".to_owned(),
            spec_path: None,
            is_ephemeral: true,
            target_base: None,
            target_base_commit: None,
            branch: None,
            worktree: None,
            trace_id: "0123456789abcdef0123456789abcdef"
                .parse()
                .expect("valid trace id"),
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            spec: acdd_state::machine::MachineSpecInput {
                tasks: Vec::new(),
                spec_digest: "d".to_owned(),
            },
        },
    )
    .unwrap();
    let triage_node = audit_snap
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "root:triage")
        .unwrap();
    assert!(audit_mprof
        .gate_closes_container(&audit_snap, triage_node, audit_mprof.gates.last().unwrap())
        .expect("gate_closes_container"));
    assert_eq!(triage.save.report(), Some(".acdd/reports/{run_name}.md"));
}

#[test]
fn embedded_documentation_profile_shape_and_inheritance() {
    let providers = code_and_docs_providers();
    let doc_p = resolve_workflow_ref_with_dirs("documentation", None, None, None).unwrap();
    assert!(doc_p.tags.contains("docs"));
    assert_eq!(
        doc_p.modules.required,
        BTreeSet::from(["code".to_owned(), "docs".to_owned()])
    );
    for expected_tool in [
        "code_map_lint",
        "get_doc",
        "acdd_read",
        "acdd_guide",
        "code_map_overview",
        "acdd_search",
        "code_map_inspect",
    ] {
        assert!(
            doc_p.default_tools.contains(&expected_tool.to_owned()),
            "documentation profile missing tool '{expected_tool}'"
        );
    }
    let doc_plan_cursors: Vec<String> = doc_p
        .dispatch_plan()
        .into_iter()
        .map(|g| g.cursor)
        .collect();
    assert_eq!(
        doc_plan_cursors,
        vec![
            "blueprint_synthesis.synthesize",
            "blueprint_synthesis.review",
            "tasks.build",
            "tasks.review",
            "tasks.deliver",
            "tasks.rearchitect",
            "verify_docs",
            "polish",
            "integration_review",
            "handoff",
        ]
    );
    let doc_tasks = doc_p
        .gates
        .iter()
        .find_map(|g| g.swarm.as_ref())
        .expect("documentation tasks swarm block");
    let doc_build = doc_tasks.gates.iter().find(|g| g.id == "build").unwrap();
    assert!(doc_build.command.is_none());
    assert_eq!(
        doc_build.context,
        vec![
            "paths.instructions",
            "paths.adrs",
            "docs.invariants",
            "code.symbols"
        ]
    );
    assert_eq!(doc_build.checks.len(), 2);
    assert_eq!(doc_build.checks[0].check, "docs.links");
    assert_eq!(doc_build.checks[1].check, "lint.lint");
    assert_eq!(
        doc_build.checks[1].with,
        json!({ "categories": ["arch", "docs"] })
    );
    let doc_verify = doc_p.gates.iter().find(|g| g.id == "verify_docs").unwrap();
    assert!(doc_verify.command.is_none());
    assert_eq!(doc_verify.checks.len(), 2);
    assert_eq!(doc_verify.checks[0].check, "docs.links");
    assert_eq!(doc_verify.checks[1].check, "lint.lint");

    let doc_child = resolve_workflow_from_str_with_dirs(
        "version: 2\ninherit: documentation\n",
        "doc-child",
        None,
        None,
        None,
        None,
    )
    .unwrap();
    validate_workflow(&doc_child, &validation_opts(&providers, true)).unwrap();
    assert_eq!(doc_child.modules.required, doc_p.modules.required);
}

#[test]
fn inline_spec_planning_workflow_shape_and_module_gating() {
    let providers = code_and_docs_providers();
    let code_docs_disabled = disabled_code_and_docs_modules();
    let docs_disabled = disabled_module("docs");
    let code_disabled = disabled_module("code");
    let sp_raw = r#"
version: 2
inherit: base
git: { isolation: in_place, worktrees: manual }
save: none
tags: [default, docs, planning]
default_tools: [code_map_overview, acdd_search, code_map_inspect, code_map_impact, code_map_analyze, code_map_explain, code_map_query, code_map_lint, ast_grep_search, get_doc, acdd_read, acdd_guide, acdd_state, acdd_claim, acdd_verify, acdd_submit, acdd_blackboard]
agents:
  architect: { mode: subagent, reuse: on_reject }
  independent_reviewer: { mode: subagent, reuse: never }
gates:
  - id: synthesize
    agent: architect
    checks: [docs.specs, docs.links, lint.lint]
    context: [docs.workspace_config, paths.instructions, paths.adrs, docs.invariants]
    save: none
    pass: review
  - id: review
    agent: independent_reviewer
    need: [synthesize]
    save: { readonly: { immutable: true, report: ".acdd/reports/{run_name}.md" } }
"#;
    let sp_p = resolve_workflow_from_str_with_dirs(sp_raw, "spec_planning", None, None, None, None)
        .unwrap();
    assert!(sp_p.tags.contains("docs"));
    assert!(sp_p.tags.contains("planning"));
    assert_eq!(sp_p.git.isolation, IsolationMode::InPlace);
    assert_eq!(sp_p.save, SaveAction::None);
    assert_eq!(
        sp_p.gates.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(),
        vec!["synthesize", "review"]
    );
    let sp_synth = sp_p.gates.iter().find(|g| g.id == "synthesize").unwrap();
    assert_eq!(
        sp_synth
            .checks
            .iter()
            .map(|c| c.check.as_str())
            .collect::<Vec<_>>(),
        vec!["docs.specs", "docs.links", "lint.lint"]
    );
    assert_eq!(
        sp_synth.context,
        vec![
            "docs.workspace_config",
            "paths.instructions",
            "paths.adrs",
            "docs.invariants",
        ]
    );
    let sp_review = sp_p.gates.iter().find(|g| g.id == "review").unwrap();
    assert!(!sp_review.save.produces_receipt());
    assert!(matches!(
        sp_review.save,
        acdd_state::workflow::SavePolicy::Readonly(ref o) if o.immutable
    ));
    assert_eq!(sp_review.save.report(), Some(".acdd/reports/{run_name}.md"));

    let sp_resolved =
        resolve_workflow_from_str_with_dirs(sp_raw, "spec_planning", None, None, None, None)
            .unwrap();
    validate_workflow(&sp_resolved, &validation_opts(&providers, true)).unwrap();

    for (label, mods) in [
        ("code_disabled", &code_disabled),
        ("docs_disabled", &docs_disabled),
        ("code_docs_disabled", &code_docs_disabled),
    ] {
        let err = validate_workflow(
            &sp_resolved,
            &WorkflowValidationOptions {
                domain_providers: Some(&providers),
                acdd_modules: Some(mods),
                require_bound_commands: false,
                spec_collections: None,
            },
        )
        .unwrap_err();
        assert_eq!(
            err.code,
            ErrorCode::DomainCapabilityUnavailable,
            "{label}: {err}"
        );
    }
}

#[test]
fn profile_schema_and_legacy_rejection_matrix() {
    let providers = code_and_docs_providers();
    let cases: &[(&str, &str, ErrorCode)] = &[
        ("wrong_version", "version: 1\n", ErrorCode::WorkflowSchemaInvalid),
        (
            "legacy_persistence",
            "version: 2\npersistence: commit\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_policies",
            "version: 2\npolicies:\n  review:\n    independent_worker: true\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_roles",
            "version: 2\nroles:\n  builder:\n    mode: subagent\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_git_commit_note_singular",
            "version: 2\ngit_commit_note:\n  format: markdown\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_ast_delta",
            "version: 2\ngit_commit_notes:\n  default:\n    sections: [ast_delta]\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_polish_scope",
            "version: 2\npolish_scope: [docs/**]\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_gate_on_fail",
            "version: 2\ngates:\n  - id: a\n    on_fail: a\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_gate_steps",
            "version: 2\ngates:\n  - id: a\n    steps: [do something]\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_gate_loop",
            "version: 2\ngates:\n  - id: a\n    loop:\n      scope: build\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_output_errors",
            "version: 2\ncommands:\n  t:\n    command: cargo test\n    output:\n      errors: ['^err']\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_proof_seam_test",
            "version: 2\ngates:\n  - id: a\n    proof: seam_test\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_proof_delivery",
            "version: 2\ngates:\n  - id: a\n    proof: delivery\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_tool_task_claim",
            "version: 2\ndefault_tools: [task_claim]\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_tool_session_checkpoint",
            "version: 2\ndefault_tools: [session_checkpoint]\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_tool_forge_guide",
            "version: 2\ndefault_tools: [forge_guide]\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "archive_on_task_gate",
            "version: 2\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          save:\n            handoff: { archive: true }\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_pre_commit",
            "version: 2\ngates:\n  - id: verify\n    save:\n      pre: commit\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "terminal_root_gate_with_pass",
            "version: 2\ngates:\n  - id: a\n    pass: b\n  - id: b\n    pass: a\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "self_loop_pass",
            "version: 2\ngates:\n  - id: a\n    pass: a\n  - id: b\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "pass_equals_fail",
            "version: 2\ngates:\n  - id: a\n    pass: b\n    fail: b\n  - id: b\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_receipt_rejected",
            "version: 2\ngates:\n  - id: handoff\n    receipt: true\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "legacy_proof_contract",
            "version: 2\ncommands:\n  t: cargo test\ngates:\n  - id: c\n    command: t\n    proof: contract\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "removed_expected_failure",
            "version: 2\ncommands:\n  t: cargo test\ngates:\n  - id: b\n    command: t\n    proof: command\n    expected_failure:\n      exit_codes: [1]\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "removed_command_output",
            "version: 2\ncommands:\n  t:\n    command: cargo test\n    output:\n      require_counts: false\ngates:\n  - id: b\n    command: t\n    proof: command\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "undeclared_proof_review_fails_closed",
            "version: 2\ninherit: none\nagents:\n  rev:\n    mode: subagent\ncontours:\n  paths:\n    description: p\n    criteria: [c]\ngates:\n  - id: r\n    agent: rev\n    proof: review\n    contours: [paths]\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "review_with_command",
            "version: 2\ninherit: base\nagents:\n  rev:\n    mode: subagent\ncontours:\n  paths:\n    description: p\n    criteria: [c]\ncommands:\n  t: cargo test\ngates:\n  - id: r\n    agent: rev\n    command: t\n    proof: review\n    contours: [paths]\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "review_without_contours",
            "version: 2\ninherit: base\nagents:\n  rev:\n    mode: subagent\ngates:\n  - id: r\n    agent: rev\n    proof: review\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "unknown_guidance_slot",
            "version: 2\ngates:\n  - id: a\n    guidance: [missing.slot]\n",
            ErrorCode::UnknownGuidanceSlot,
        ),
        (
            "legacy_gate_save_pre",
            "version: 2\ngates:\n  - id: a\n    save:\n      pre: none\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "fail_drift_unknown",
            "version: 2\ngates:\n  - id: a\n    fail_drift: missing\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "fail_drift_equals_pass",
            "version: 2\ngates:\n  - id: a\n    pass: b\n    fail_drift: b\n  - id: b\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "fail_map_empty",
            "version: 2\ninherit: base\nagents: { r: { mode: inline } }\ngates:\n  - id: a\n    agent: r\n    proof: review\n    contours: [paths]\n    fail: {}\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "fail_map_duplicate_kind",
            "version: 2\ninherit: base\nagents: { r: { mode: inline } }\ncontours: { paths: { description: p } }\ngates:\n  - id: b\n  - id: a\n    agent: r\n    proof: review\n    contours: [paths]\n    fail:\n      defect: b\n      defect: b\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "fail_map_undeclared_kind_for_review",
            "version: 2\ninherit: base\nagents: { r: { mode: inline } }\ncontours: { paths: { description: p } }\ngates:\n  - id: b\n  - id: a\n    agent: r\n    proof: review\n    contours: [paths]\n    fail:\n      bogus_kind: b\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "fail_map_on_proof_none",
            "version: 2\ngates:\n  - id: b\n  - id: a\n    proof: none\n    fail:\n      defect: b\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "fail_map_custom_proof_without_rejection_kinds",
            "version: 2\nagents: { r: { mode: inline } }\nproofs:\n  custom:\n    schema: { type: object }\ngates:\n  - id: b\n  - id: a\n    agent: r\n    proof: custom\n    fail:\n      architecture: b\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "fail_map_unknown_target",
            "version: 2\ninherit: base\nagents: { r: { mode: inline } }\ncontours: { paths: { description: p } }\ngates:\n  - id: a\n    agent: r\n    proof: review\n    contours: [paths]\n    fail:\n      defect: missing\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "fail_map_target_equals_pass",
            "version: 2\ninherit: base\nagents: { r: { mode: inline } }\ncontours: { paths: { description: p } }\ngates:\n  - id: b\n  - id: a\n    agent: r\n    proof: review\n    contours: [paths]\n    pass: b\n    fail:\n      defect: b\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "fail_map_parallel_child_missing_kind",
            "version: 2\nagents: { r: { mode: inline } }\nproofs:\n  custom:\n    rejection_kinds: [bugfix]\n    schema: { type: object }\ngates:\n  - id: b\n  - id: par\n    mode: parallel\n    fail:\n      architecture: b\n    gates:\n      - id: c1\n        agent: r\n        proof: custom\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "gates_merge_removed",
            "version: 2\ninherit: code\ngates_merge: patch\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "gates_and_gates_patch_mutually_exclusive",
            "version: 2\ninherit: code\ngates:\n  - id: a\ngates_patch:\n  - id: b\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "gates_patch_requires_inherit",
            "version: 2\ngates_patch:\n  - id: a\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "gates_patch_forbids_inherit_none",
            "version: 2\ninherit: none\ngates_patch:\n  - id: a\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_traversal",
            "version: 2\ngates:\n  - id: a\n    save:\n      report: ../escape.md\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_absolute",
            "version: 2\ngates:\n  - id: a\n    save:\n      report: /abs.md\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_unknown_var",
            "version: 2\ngates:\n  - id: a\n    save:\n      report: \".acdd/reports/{unknown_var}.md\"\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_empty",
            "version: 2\ngates:\n  - id: a\n    save:\n      report: \"   \"\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_backslash",
            "version: 2\ngates:\n  - id: a\n    save:\n      report: \"reports\\\\out.md\"\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_state_sqlite",
            "version: 2\ngates:\n  - id: a\n    save:\n      report: \".acdd/state.sqlite\"\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_code_map_sqlite",
            "version: 2\ngates:\n  - id: a\n    save:\n      report: \".acdd/code-map.sqlite\"\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_apfs_acdd_state",
            "version: 2\ngates:\n  - id: a\n    save:\n      report: \".ACDD/state.sqlite\"\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_apfs_acdd_reports_case",
            "version: 2\ngates:\n  - id: a\n    save:\n      report: \".ACDD/reports/{run_id}.md\"\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_git_config",
            "version: 2\ngates:\n  - id: a\n    save:\n      report: \".git/config\"\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_apfs_git_head",
            "version: 2\ngates:\n  - id: a\n    save:\n      report: \".GIT/HEAD\"\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "save_report_protected_cargo_toml",
            "version: 2\nprotected_paths: [Cargo.toml]\ngates:\n  - id: a\n    save:\n      report: \"CARGO.TOML\"\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
        (
            "zero_review_cycles",
            "version: 2\nlimits:\n  max_review_cycles: 0\n",
            ErrorCode::WorkflowSchemaInvalid,
        ),
    ];

    let opts = validation_opts(&providers, false);

    for &(label, yaml, expected_code) in cases {
        let err = resolve_workflow_from_str_with_dirs(yaml, label, None, None, None, None)
            .and_then(|p| validate_workflow(&p, &opts))
            .expect_err(&format!("expected validation failure for '{label}'"));
        assert_eq!(err.code, expected_code, "case '{label}': {err}");
    }
}

#[test]
fn max_review_cycles_override_reaches_machine_profile() {
    let providers = code_and_docs_providers();
    let opts = validation_opts(&providers, false);

    // A workflow `limits.max_review_cycles` override reaches the resolved and machine profiles.
    let tuned = resolve_workflow_from_str_with_dirs(
        "version: 2\ninherit: code\nlimits:\n  max_review_cycles: 5\n",
        "tuned_review_cycles",
        None,
        None,
        None,
        None,
    )
    .unwrap();
    validate_workflow(&tuned, &opts).unwrap();
    assert_eq!(tuned.limits.max_review_cycles, 5);
    assert_eq!(
        to_machine_profile(&tuned, None).unwrap().max_review_cycles,
        5
    );
}

#[test]
fn declarative_fail_map_preserves_priority_order_and_roundtrips() {
    let providers = code_and_docs_providers();
    let opts = validation_opts(&providers, false);

    // Declarative fail map with custom proof rejection_kinds preserves YAML priority order and validates
    // both on leaf gates and mode: parallel barrier containers.
    let custom_fail_yaml = r#"version: 2
inherit: none
agents:
  r: { mode: inline }
proofs:
  custom_rev:
    rejection_kinds: [architecture, bugfix]
    schema: { type: object }
gates:
  - id: build
  - id: review
    mode: parallel
    fail:
      bugfix: build
      architecture:
        to: rearchitect
        reset_context: true
    gates:
      - id: c1
        agent: r
        proof: custom_rev
  - id: rearchitect
    pass: build
  - id: done
"#;
    let custom_wf = resolve_workflow_from_str_with_dirs(
        custom_fail_yaml,
        "custom-fail",
        None,
        None,
        None,
        None,
    )
    .unwrap();
    validate_workflow(&custom_wf, &opts).unwrap();
    assert_eq!(
        custom_wf.gates[1].fail,
        Some(FailRouting::Routes(vec![
            FailRouteEntry {
                kind: RejectionKind::new("bugfix").unwrap(),
                to: GateId::new("build").unwrap(),
                reset_context: false,
            },
            FailRouteEntry {
                kind: RejectionKind::new("architecture").unwrap(),
                to: GateId::new("rearchitect").unwrap(),
                reset_context: true,
            },
        ]))
    );
    let roundtrip =
        ResolvedWorkflow::from_persisted_json(&custom_wf.to_canonical_json().unwrap()).unwrap();
    assert_eq!(roundtrip.gates[1].fail, custom_wf.gates[1].fail);
}

#[test]
fn persisted_fail_drift_rejected_and_one_kind_map_routes_architectural_drift() {
    let providers = code_and_docs_providers();
    let opts = validation_opts(&providers, false);

    // Legacy `fail_drift` in persisted `profile_json` must fail closed; new YAML explicit one-kind
    // maps reject undeclared `defect` fail-closed.
    let legacy_drift_only = serde_json::json!({
        "version": 2,
        "workflow_id": "code",
        "agents": { "w": { "mode": "inline" } },
        "gates": [{
            "id": "tasks",
            "swarm": {
                "over": "spec.tasks",
                "gates": [
                    { "id": "build", "agent": "w", "pass": "review" },
                    { "id": "review", "agent": "w", "fail_drift": "rearchitect", "max_attempts": 3 },
                    { "id": "rearchitect", "agent": "w", "pass": "build" }
                ]
            }
        }]
    })
    .to_string();
    assert!(ResolvedWorkflow::from_persisted_json(&legacy_drift_only)
        .unwrap_err()
        .to_string()
        .contains("unknown field `fail_drift`"));
    let yaml_one_kind_wf = resolve_workflow_from_str_with_dirs(
        "version: 2\ninherit: base\nagents: { w: { mode: inline } }\ncontours: { c: { description: d, criteria: [d] } }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: w\n          pass: review\n        - id: review\n          agent: w\n          proof: review\n          contours: [c]\n          fail:\n            architectural_drift:\n              to: rearchitect\n              reset_context: true\n        - id: rearchitect\n          agent: w\n          pass: build\n",
        "explicit-one-kind",
        None,
        None,
        None,
        None,
    )
    .unwrap();
    validate_workflow(&yaml_one_kind_wf, &opts).unwrap();
    let yaml_one_kind_machine = to_machine_profile(&yaml_one_kind_wf, None).unwrap();

    for (label, profile_in, kind_str, expect_ok, expect_ready_node) in [
        (
            "new_yaml_one_kind_map_rejects_defect_fail_closed",
            &yaml_one_kind_machine,
            "defect",
            false,
            "",
        ),
        (
            "new_yaml_one_kind_map_routes_architectural_drift",
            &yaml_one_kind_machine,
            "architectural_drift",
            true,
            "task:T1:rearchitect",
        ),
    ] {
        let rid = RunId::new("run-legacy-drift").unwrap();
        let mut snap = build_initial_run_graph(
            profile_in,
            &BuildGraphInput {
                run_id: rid.clone(),
                run_name: RunName::new("AC-LEG").unwrap(),
                collection: Some("milestones".to_owned()),
                workspace: "/repo".to_owned(),
                spec_path: Some("docs/milestones/AC-LEG.md".to_owned()),
                is_ephemeral: false,
                target_base: Some("main".to_owned()),
                target_base_commit: Some(CommitOid::new("1".repeat(40)).unwrap()),
                branch: Some("run/AC-LEG".to_owned()),
                worktree: Some("/repo/.worktrees/AC-LEG".to_owned()),
                trace_id: "0123456789abcdef0123456789abcdef"
                    .parse()
                    .expect("valid trace id"),
                created_at: "2026-11-17T09:00:00.000Z".to_owned(),
                spec: MachineSpecInput {
                    tasks: vec![MachineTaskSpec {
                        task_ref: acdd_core::contracts::ids::TaskRef::new("T1").unwrap(),
                        tags: vec!["default".to_owned()],
                        scope: vec!["crates/**".to_owned()],
                        extended_scope: Vec::new(),
                        invariants: Vec::new(),
                        depends_on: Vec::new(),
                        subtasks: Vec::new(),
                    }],
                    spec_digest: "leg".to_owned(),
                },
            },
        )
        .unwrap();
        snap.nodes
            .iter_mut()
            .find(|n| n.node_id.as_str() == "task:T1:build")
            .unwrap()
            .status = NodeStatus::Completed;
        snap.nodes
            .iter_mut()
            .find(|n| n.node_id.as_str() == "task:T1:review")
            .unwrap()
            .status = NodeStatus::Ready;
        let obs = ValidatedObservations {
            current_tree: Some(TreeOid::new("a".repeat(40)).unwrap()),
            now_utc: "2026-11-17T10:00:00.000Z".to_owned(),
            ..Default::default()
        };
        let c_rev = admit_claim(
            &snap,
            profile_in,
            &obs,
            &ClaimInput {
                node_cursor: NodeCursor::task(
                    acdd_core::contracts::ids::TaskRef::new("T1").unwrap(),
                    vec![GateId::new("review").unwrap()],
                ),
                worker_id: WorkerId::new("wr").unwrap(),
                session_fingerprint: None,
                worktree: "/repo/.worktrees/T1".to_owned(),
                branch: Some("task/T1".to_owned()),
                baseline_commit: Some(CommitOid::new("1".repeat(40)).unwrap()),
                claim_tree: TreeOid::new("a".repeat(40)).unwrap(),
                span_id: "1000000000000302".parse().expect("valid span id"),
                force: false,
                steal_remote: false,
                previous_local_pid_alive: None,
            },
        )
        .unwrap();
        let ClaimDecision::Admit { claim, transition } = c_rev else {
            panic!("{label}: expected Admit");
        };
        let h = RunHarness::in_memory().unwrap();
        h.seed_run(&snap).unwrap();
        acdd_state::store::traits::exec_tx_with(&h, |tx| {
            tx.admit_claim(&rid, &transition.preconditions, &claim)
        })
        .unwrap();
        let snap = h.reader().load_run_graph(&rid).unwrap().unwrap();
        let res = evaluate_submit(
            &snap,
            profile_in,
            &obs,
            &SubmitInput {
                node_cursor: NodeCursor::task(
                    acdd_core::contracts::ids::TaskRef::new("T1").unwrap(),
                    vec![GateId::new("review").unwrap()],
                ),
                action: SubmitAction::Reject,
                worker_id: WorkerId::new("wr").unwrap(),
                claim_revision: Some(1),
                expected_execution_digest: None,
                rejection_findings: Some(RejectionFindings {
                    kind: RejectionKind::new(kind_str).unwrap(),
                    summary: label.to_owned(),
                    blackboard_message_id: None,
                    items: vec![FindingItem {
                        severity: FindingSeverity::Medium,
                        path: None,
                        message: "msg".to_owned(),
                        remediation: "fix".to_owned(),
                    }],
                }),
                custom_evidence: None,
                verified_invariants: Vec::new(),
                snapshot_commit: None,
                summary: None,
            },
        );
        if expect_ok {
            let SubmitEvaluation::Apply(plan) = res.unwrap_or_else(|e| panic!("{label}: {e}"))
            else {
                panic!("{label}: expected Apply");
            };
            let ready_patch = plan
                .node_patches
                .iter()
                .find(|p| p.node_id.as_str() == expect_ready_node)
                .unwrap();
            assert_eq!(ready_patch.new_status, NodeStatus::Ready, "{label}");
            if kind_str == "defect" {
                assert_eq!(ready_patch.attempt, Some(1), "{label}");
                assert_eq!(ready_patch.cycle_count, None, "{label}");
                assert!(
                    !plan
                        .node_patches
                        .iter()
                        .any(|p| p.node_id.as_str() == "task:T1:rearchitect"),
                    "{label}: defect retry must not activate rearchitect"
                );
            } else {
                let art =
                    serde_json::from_str::<serde_json::Value>(&plan.new_artifacts[0].payload_json)
                        .unwrap();
                assert_eq!(
                    art["reset_worker_context"],
                    serde_json::json!(true),
                    "{label}"
                );
            }
        } else {
            assert_eq!(
                res.unwrap_err().code,
                ErrorCode::WorkflowSchemaInvalid,
                "{label}"
            );
        }
    }
}

#[test]
fn snapshot_save_action_is_supported_only_on_task_leaf_gates() {
    let providers = code_and_docs_providers();
    let opts = validation_opts(&providers, false);

    let cases = [
        ("default", "save: {action}\ngates:\n  - id: root", false),
        ("root", "gates:\n  - id: root\n    save: {action}", false),
        ("container", "gates:\n  - id: c\n    save: {action}\n    gates:\n      - id: leaf", false),
        ("container child", "gates:\n  - id: c\n    gates:\n      - id: leaf\n        save: {action}", false),
        ("tasks block", "gates:\n  - id: tasks\n    save: {action}\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: b", false),
        ("task container", "gates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: c\n          save: {action}\n          gates:\n            - id: b", false),
        ("task gate", "gates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: b\n          save: {action}", true),
    ];
    for (label, body, supported) in cases {
        for action in ["snapshot", "{ snapshot: {} }"] {
            let yaml = format!(
                "version: 2\ninherit: none\n{}",
                body.replace("{action}", action)
            );
            let checked = resolve_workflow_from_str_with_dirs(&yaml, label, None, None, None, None)
                .and_then(|p| validate_workflow(&p, &opts));
            assert_eq!(
                checked.err().map(|err| err.code),
                (!supported).then_some(ErrorCode::WorkflowSchemaInvalid),
                "{label}: {action}"
            );
        }
    }
}
