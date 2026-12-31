use super::support::{git_cmd, init_git_repo_on_branch, pass_review_json, TestProvider};
use crate::common::Workspace;
use acdd::state_bridge::build_domain_providers;
use acdd_code::spectrum::analyze::collect_untouched_cochange_siblings;
use acdd_code::store::reader;
use acdd_core::contracts::ids::{GateId, RunId, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::{
    CompositeDomainProvider, DomainCheckOutcome, DomainCheckReq, FreshnessObservation,
};
use acdd_state::context::{render_claim_prompt_markdown, ClaimResp};
use acdd_state::types::{NodeStatus, RunStatus, SubmitAction};
use acdd_state::usecases::dto::{ClaimReq, StartReq, SubmitReq, VerifyReq};
use acdd_state::usecases::{StateCommand, StateCommandOutput, StateEngine};
use serde_json::{json, Value};
use std::fs;
use std::sync::Arc;

fn init_lint_repo(ws: &Workspace, branch: &str) {
    init_git_repo_on_branch(ws.root(), branch);
    let _ = git_cmd(ws.root(), &["config", "commit.gpgsign", "false"]);
}

fn open_real_engine(ws: &Workspace) -> StateEngine {
    let adapter = acdd_core::config::load_adapter(ws.root(), None).unwrap();
    let providers = build_domain_providers(
        ws.root(),
        &adapter,
        &crate::common::lint_of(ws.root(), &adapter),
        None,
        Vec::new(),
    )
    .unwrap();
    let cfg = acdd_state::usecases::StateEngineConfig {
        workspace_root: ws.root().to_path_buf(),
        worktree: ws.root().to_path_buf(),
        state_db_override: None,
        code_db_path: Some(acdd_core::config::resolve_code_db_path(ws.root(), None)),
        spec_collections: adapter.specs.clone(),
        workflows_dirs: adapter.workflows_dirs.clone(),
        linked_workspaces: adapter
            .linked_workspaces
            .iter()
            .map(|lw| (lw.name.clone(), lw.path.clone()))
            .collect(),
        modules: adapter.modules.clone(),
        response_policy: adapter.response.clone(),
        retain_traces: adapter.retain_traces,
        max_snapshot_file_bytes: adapter.limits.max_snapshot_file_bytes,
        allowed_binary_extensions: adapter
            .limits
            .normalized_allowed_binary_extensions()
            .unwrap(),
        claim_envelope_budget: None,
    };
    StateEngine::open(cfg, providers).unwrap()
}

fn try_claim(
    engine: &StateEngine,
    rid: &str,
    node: &str,
    worker: &WorkerId,
) -> Result<StateCommandOutput, AcddError> {
    engine.execute(StateCommand::Claim(ClaimReq {
        run: Some(rid.to_owned()),
        node: Some(node.to_owned()),
        worker_id: worker.clone(),
        session_fingerprint: None,
        force: false,
        steal_remote: false,
        worktree: None,
        detail: Default::default(),
    }))
}

fn claim_node(engine: &StateEngine, rid: &str, node: &str, worker: &WorkerId) -> ClaimResp {
    let StateCommandOutput::Claim(resp) = try_claim(engine, rid, node, worker).unwrap() else {
        panic!("expected ClaimResp");
    };
    *resp
}

fn verify_node(
    engine: &StateEngine,
    rid: &str,
    node: &str,
    worker: &WorkerId,
    claim: &ClaimResp,
) -> Result<StateCommandOutput, AcddError> {
    engine.execute(StateCommand::Verify(VerifyReq {
        run: Some(rid.to_owned()),
        node: node.to_owned(),
        worker_id: Some(worker.clone()),
        test_target: None,
        claim_revision: Some(claim.claim_revision),
        worktree: None,
    }))
}

fn pass_req(rid: &str, node: &str, worker: &WorkerId, claim: &ClaimResp) -> SubmitReq {
    SubmitReq {
        run: Some(rid.to_owned()),
        node: node.to_owned(),
        action: SubmitAction::Pass,
        worker_id: worker.clone(),
        claim_revision: Some(claim.claim_revision),
        test_target: None,
        rejection_findings: None,
        custom_evidence: None,
        verified_invariants: Vec::new(),
        summary: None,
        allow_main: false,
        worktree: None,
    }
}

fn submit(engine: &StateEngine, req: SubmitReq) -> Result<StateCommandOutput, AcddError> {
    engine.execute(StateCommand::Submit(Box::new(req)))
}

fn submit_pass(
    engine: &StateEngine,
    rid: &str,
    node: &str,
    worker: &WorkerId,
    claim: &ClaimResp,
) -> Result<StateCommandOutput, AcddError> {
    submit(engine, pass_req(rid, node, worker, claim))
}

fn submit_review_pass(
    engine: &StateEngine,
    rid: &str,
    node: &str,
    worker: &WorkerId,
    claim: &ClaimResp,
    contours: &[&str],
    summary: &str,
) {
    submit(
        engine,
        SubmitReq {
            custom_evidence: Some(pass_review_json(contours, summary)),
            ..pass_req(rid, node, worker, claim)
        },
    )
    .unwrap();
}

const DOCS_CONTOURS: &[&str] = &["paths", "claims", "architecture", "administration"];

fn lint_gate_workspace() -> Workspace {
    Workspace::with_files(&[
        (
            ".gitignore",
            ".acdd/code-map.sqlite*\n.acdd/state.sqlite*\n.acdd/extraction-cache/\n",
        ),
        (
            "acdd.yaml",
            r#"roots: [src, docs]
specs:
  milestones:
    path: docs/milestones
"#,
        ),
        (
            ".acdd/lint/zones.yaml",
            r#"zones:
  core: ["src/core/**"]
  infra: ["src/infra/**"]
"#,
        ),
        (
            ".acdd/workflows/default.yaml",
            r#"version: 2
inherit: base
git:
  isolation: in_place
  worktrees: manual
save: none
contours:
  claims:
    description: "Verify claims"
    criteria: ["Verify claims"]
agents:
  builder: {}
  independent_reviewer:
    reuse: never
commands:
  ok_cmd:
    command: "printf 'test result: ok. 1 passed; 0 failed\n'"
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: command
          command: ok_cmd
          checks:
            - check: lint.lint
              with:
                categories: [arch, syntax, docs]
          context: [docs.invariants]
          save: snapshot
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          independent_from: [build]
          need: [build]
          contours: [claims]
          pass: deliver
        - id: deliver
          need: [build, review]
          save: commit
  - id: verify_all
    checks:
      - check: lint.lint
        with:
          categories: [arch, docs]
    pass: handoff
  - id: handoff
    need: [tasks.deliver, verify_all]
    save: commit
"#,
        ),
        (
            "docs/architecture/core-rule.md",
            r#"---
title: Core Isolation
doc_type: architecture
---
# Core Isolation

> - INV-TEST-CORE: `core` must not depend on `infra`.

```acdd-rule
id: INV-TEST-CORE
kind: forbid_dependency
severity: error
from:
  zones: [core]
to:
  zones: [infra]
message: "core must not import infra"
```
"#,
        ),
        ("src/infra/db.rs", "pub fn db() {}\n"),
        (
            "src/core/scoped.rs",
            "use crate::infra::db::db;\npub fn bad() { db(); }\n",
        ),
        (
            "src/core/other.rs",
            "use crate::infra::db::db;\npub fn out_of_scope_bad() { db(); }\n",
        ),
        (
            "docs/milestones/AR-901-lint-gate.md",
            r#"---
id: AR-901
title: Lint Gate Test
status: active
---
# Lint Gate Test

### task: t1
```yaml
task_ref: t1
target: Implement scoped core fn
scope: [src/core/scoped.rs]
```
"#,
        ),
    ])
}

struct LintGateRun {
    ws: Workspace,
    engine: StateEngine,
    providers: Arc<CompositeDomainProvider>,
    run_id: RunId,
    rid: String,
    w_build: WorkerId,
    w_rev: WorkerId,
}

fn lint_gate_run() -> LintGateRun {
    let ws = lint_gate_workspace();
    init_lint_repo(&ws, "main");
    ws.build();

    let adapter = acdd_core::config::load_adapter(ws.root(), None).unwrap();
    let providers = build_domain_providers(
        ws.root(),
        &adapter,
        &crate::common::lint_of(ws.root(), &adapter),
        None,
        Vec::new(),
    )
    .unwrap();
    providers
        .validate_check_ref("lint.lint", &json!({"categories": ["arch", "docs"]}))
        .expect("real CodeDomainProvider registers lint.lint");

    let engine = open_real_engine(&ws);
    let StateCommandOutput::Start(started) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some("docs/milestones/AR-901-lint-gate.md".to_owned()),
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    LintGateRun {
        ws,
        engine,
        providers,
        run_id: started.run.run_id.clone(),
        rid: started.run.run_id.to_string(),
        w_build: WorkerId::new("b-1").unwrap(),
        w_rev: WorkerId::new("r-1").unwrap(),
    }
}

fn lint_gate_check_req(fx: &LintGateRun, node: &str, gate: &str, scope: &[&str]) -> DomainCheckReq {
    DomainCheckReq {
        run_id: fx.run_id.clone(),
        node_cursor: node.parse().unwrap(),
        gate_id: GateId::new(gate).unwrap(),
        workspace_root: fx.ws.root().to_path_buf(),
        worktree: fx.ws.root().to_path_buf(),
        admitted_scope: scope.iter().map(|s| (*s).to_owned()).collect(),
        changed_paths: Vec::new(),
        test_target: None,
        path_policy: acdd_core::path_policy::WorkspacePathPolicy::default(),
        baseline_ref: None,
        node_tags: vec![],
        deferred_public_seams: vec![],
        candidate_tree: None,
        gate_trees: Default::default(),
    }
}

fn task_lint_params() -> Value {
    json!({"categories": ["arch", "syntax", "docs"]})
}

/// Observe `lint.lint` freshness and return the execution digest salt.
fn observed_salt(fx: &LintGateRun, params: &Value, req: &DomainCheckReq, what: &str) -> String {
    let FreshnessObservation::Passed {
        execution_digest_salt: Some(salt),
        ..
    } = fx
        .providers
        .observe_freshness("lint.lint", params, req)
        .unwrap()
    else {
        panic!("expected FreshnessObservation::Passed with salt for {what}");
    };
    salt
}

#[test]
fn lint_gate_capability_registration_and_no_index_invariants() {
    // 1. Capability registration & schema validation.
    let test_provider = TestProvider::full_composite();
    test_provider
        .validate_check_ref("lint.lint", &json!({"categories": ["arch", "docs"]}))
        .expect("valid lint.lint params pass");
    let err = test_provider
        .validate_check_ref("lint.lint", &json!({"categories": ["invalid"]}))
        .expect_err("invalid category must fail closed");
    assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);

    // 1b. No code index: docs.invariants derives [ENFORCED] from enabled `.acdd/lint` rules only.
    let no_db = Workspace::with_files(&[
        ("acdd.yaml", "roots: [src, docs]\n"),
        (
            ".acdd/lint/rules.yaml",
            "rules:\n  - {id: INV-ON-LINT, kind: forbid_dependency, from: {paths: [src/a/**]}, to: {paths: [src/b/**]}}\n  - {id: INV-OFF-LINT, enabled: false, kind: forbid_dependency, from: {paths: [src/b/**]}, to: {paths: [src/a/**]}}\n",
        ),
        (
            "docs/architecture/rules.md",
            "# Rules\n\n> - INV-ON-LINT: a must not use b.\n> - INV-OFF-LINT: b must not use a.\n",
        ),
    ]);
    let no_db_adapter = acdd_core::config::load_adapter(no_db.root(), None).unwrap();
    let no_db_items = build_domain_providers(
        no_db.root(),
        &no_db_adapter,
        &crate::common::lint_of(no_db.root(), &no_db_adapter),
        None,
        Vec::new(),
    )
    .unwrap()
    .provide_context(
        "docs.invariants",
        &acdd_core::ports::DomainContextReq {
            run_id: RunId::new("no-db").unwrap(),
            node_cursor: "t1.build".parse().unwrap(),
            gate_id: GateId::new("build").unwrap(),
            workspace_root: no_db.root().to_path_buf(),
            worktree: no_db.root().to_path_buf(),
            admitted_scope: Vec::new(),
            target: None,
            max_bytes: 16_384,
            path_policy: Default::default(),
            baseline_ref: None,
            candidate_tree: None,
            candidate_object_dir: None,
            rejected_claim_trees: Vec::new(),
            reserved_task_scopes: Vec::new(),
            lens_globs: Vec::new(),
            citation_text: None,
            params: Value::Null,
        },
    )
    .unwrap();
    for (id, enforced) in [("INV-ON-LINT", true), ("INV-OFF-LINT", false)] {
        let item = no_db_items["items"]
            .as_array()
            .and_then(|items| items.iter().find(|i| i["id"] == id))
            .unwrap_or_else(|| panic!("{id} in no-index docs.invariants: {no_db_items}"));
        assert_eq!(item["enforced"] == true, enforced, "{id}: {item}");
    }
}

#[test]
fn lint_gate_task_scoping_enforced_badge_and_freshness_drift() {
    // Host CodeDomainProvider + DocsDomainProvider: task scoping, gate blocking, [ENFORCED], and freshness drift.
    let fx = lint_gate_run();
    let (ws, engine, rid) = (&fx.ws, &fx.engine, fx.rid.as_str());

    // Claim t1.build -> DocsDomainProvider stamps enforced: true and ClaimResp renders [ENFORCED].
    let c_build = claim_node(engine, rid, "t1.build", &fx.w_build);
    let inv_items = c_build.context_lenses["docs.invariants"]["items"]
        .as_array()
        .expect("docs.invariants items");
    let core_inv = inv_items
        .iter()
        .find(|i| i["id"] == "INV-TEST-CORE")
        .expect("INV-TEST-CORE in docs.invariants");
    assert_eq!(core_inv["enforced"], true);
    let rendered_claim = render_claim_prompt_markdown(&c_build, None);
    assert!(
        rendered_claim.contains("INV-TEST-CORE` [ENFORCED]"),
        "expected [ENFORCED] badge in ClaimResp markdown:\n{rendered_claim}"
    );

    // Verify fails while scoped file violates INV-TEST-CORE; t1.review remains blocked.
    let verify_fail = verify_node(engine, rid, "t1.build", &fx.w_build, &c_build).unwrap_err();
    assert_eq!(verify_fail.code, ErrorCode::GateVerificationFailed);
    let _rev_blocked = try_claim(engine, rid, "t1.review", &fx.w_rev).unwrap_err();

    // Fix ONLY scoped.rs (leaving out-of-scope other.rs violating) -> task gate Verify passes!
    ws.write("src/core/scoped.rs", "pub fn good() -> i32 { 1 }\n");
    verify_node(engine, rid, "t1.build", &fx.w_build, &c_build).unwrap();

    // Freshness observation is strictly read-only (does not mutate SQLite bytes).
    let db_bytes_before = fs::read(ws.db()).unwrap();
    let check_req = lint_gate_check_req(&fx, "t1.build", "build", &["src/core/scoped.rs"]);
    let params = task_lint_params();
    let FreshnessObservation::Passed {
        index_generation: Some(_),
        execution_digest_salt: Some(baseline_salt),
    } = fx
        .providers
        .observe_freshness("lint.lint", &params, &check_req)
        .unwrap()
    else {
        panic!("expected FreshnessObservation::Passed with index_generation and salt");
    };
    assert_eq!(fs::read(ws.db()).unwrap(), db_bytes_before);

    // Linked-worktree freshness isolation (never falls back to primary ws.db()) + gitignored docs excluded from digest.
    let child_wt = ws.root().join(".worktrees/isolated-child");
    fs::create_dir_all(child_wt.join("src/core")).unwrap();
    fs::write(
        child_wt.join("src/core/scoped.rs"),
        "pub fn good() -> i32 { 1 }\n",
    )
    .unwrap();
    let FreshnessObservation::Passed {
        index_generation: Some(child_gen),
        ..
    } = fx
        .providers
        .observe_freshness(
            "lint.lint",
            &params,
            &DomainCheckReq {
                worktree: child_wt,
                ..check_req.clone()
            },
        )
        .unwrap()
    else {
        panic!("expected child worktree FreshnessObservation::Passed");
    };
    assert_eq!(child_gen, "no-index");

    let orig_gitignore = fs::read_to_string(ws.path(".gitignore")).unwrap();
    ws.write(
        ".gitignore",
        ".acdd/code-map.sqlite*\n.acdd/state.sqlite*\n.acdd/extraction-cache/\nignored_docs/\n",
    );
    ws.write("ignored_docs/scratch.md", "# Ignored\n");
    let with_ignored_salt = observed_salt(&fx, &params, &check_req, "gitignored doc");
    assert_eq!(with_ignored_salt, baseline_salt);
    ws.write(".gitignore", &orig_gitignore);
    fs::remove_dir_all(ws.path("ignored_docs")).unwrap();

    // Task-scoped source mutation after Verify drifts observe_freshness read-only and fails Submit closed!
    let orig_src = fs::read_to_string(ws.path("src/core/scoped.rs")).unwrap();
    ws.write(
        "src/core/scoped.rs",
        "use crate::infra::db::db;\npub fn good() { db(); }\n",
    );
    let drifted_src_salt = observed_salt(&fx, &params, &check_req, "source mutation");
    assert_ne!(drifted_src_salt, baseline_salt);
    assert_eq!(fs::read(ws.db()).unwrap(), db_bytes_before);
    let submit_err = submit_pass(engine, rid, "t1.build", &fx.w_build, &c_build).unwrap_err();
    assert_eq!(submit_err.code, ErrorCode::TaskProofUnobserved);
    ws.write("src/core/scoped.rs", &orig_src);
    verify_node(engine, rid, "t1.build", &fx.w_build, &c_build).unwrap();
}

#[test]
fn lint_gate_root_gate_workspace_scope_and_freshness_drift_matrix() {
    let fx = lint_gate_run();
    let (ws, engine, rid) = (&fx.ws, &fx.engine, fx.rid.as_str());

    // Submit t1.build -> t1.review -> t1.deliver.
    let c_build = claim_node(engine, rid, "t1.build", &fx.w_build);
    ws.write("src/core/scoped.rs", "pub fn good() -> i32 { 1 }\n");
    verify_node(engine, rid, "t1.build", &fx.w_build, &c_build).unwrap();
    submit_pass(engine, rid, "t1.build", &fx.w_build, &c_build).unwrap();
    let c_rev = claim_node(engine, rid, "t1.review", &fx.w_rev);
    submit_review_pass(
        engine,
        rid,
        "t1.review",
        &fx.w_rev,
        &c_rev,
        &["claims"],
        "clean",
    );
    let c_del = claim_node(engine, rid, "t1.deliver", &fx.w_rev);
    submit_pass(engine, rid, "t1.deliver", &fx.w_rev, &c_del).unwrap();

    // Root gate verify_all runs workspace-wide -> catches src/core/other.rs until fixed!
    let c_verify = claim_node(engine, rid, "verify_all", &fx.w_rev);
    let root_err = verify_node(engine, rid, "verify_all", &fx.w_rev, &c_verify).unwrap_err();
    assert_eq!(root_err.code, ErrorCode::GateVerificationFailed);

    ws.write("src/core/other.rs", "pub fn fixed() -> i32 { 2 }\n");
    verify_node(engine, rid, "verify_all", &fx.w_rev, &c_verify).unwrap();

    // Root-gate freshness drift matrix (doc + valid zone-breaking acdd.yaml + malformed acdd.yaml):
    // zero OutOfScopeChanges; observe_freshness drifts/fails closed and Submit rejects closed.
    let root_req = lint_gate_check_req(&fx, "verify_all", "verify_all", &[]);
    let root_params = json!({"categories": ["arch", "docs"]});
    let root_salt = observed_salt(&fx, &root_params, &root_req, "root gate");

    let root_drift_cases: &[(&str, &str, &str, bool)] = &[
        (
            "doc mutation",
            "docs/architecture/core-rule.md",
            "---\ntitle: Core Isolation\ndoc_type: architecture\n---\n# Core Isolation\n\n```acdd-rule\ninvalid_yaml: [\n```\n",
            false,
        ),
        (
            "valid lint zone removal",
            ".acdd/lint/zones.yaml",
            "zones:\n  core: [\"src/core/**\"]\n",
            false,
        ),
        (
            "malformed acdd.yaml fail-closed",
            "acdd.yaml",
            "roots: [src, docs\n",
            true,
        ),
    ];
    for &(label, rel, mutated, expect_obs_err) in root_drift_cases {
        let orig = fs::read_to_string(ws.path(rel)).unwrap();
        ws.write(rel, mutated);
        let db_before_obs = fs::read(ws.db()).unwrap();
        let obs = fx
            .providers
            .observe_freshness("lint.lint", &root_params, &root_req);
        if expect_obs_err {
            assert!(
                obs.is_err(),
                "broken {label} must fail closed, not fall back"
            );
        } else {
            let FreshnessObservation::Passed {
                execution_digest_salt: Some(drifted),
                ..
            } = obs.unwrap()
            else {
                panic!("expected FreshnessObservation::Passed for {label}");
            };
            assert_ne!(drifted, root_salt, "expected salt drift for {label}");
        }
        assert_eq!(fs::read(ws.db()).unwrap(), db_before_obs, "{label}");

        let submit_err = submit_pass(engine, rid, "verify_all", &fx.w_rev, &c_verify).unwrap_err();
        if expect_obs_err {
            assert!(
                matches!(
                    submit_err.code,
                    ErrorCode::WorkflowSchemaInvalid | ErrorCode::TaskProofUnobserved
                ),
                "expected fail-closed error (not OutOfScopeChanges) for {label}, got {:?}",
                submit_err.code
            );
        } else {
            assert_eq!(
                submit_err.code,
                ErrorCode::TaskProofUnobserved,
                "expected fail-closed error (not OutOfScopeChanges) for {label}"
            );
        }

        ws.write(rel, &orig);
        verify_node(engine, rid, "verify_all", &fx.w_rev, &c_verify).unwrap();
    }

    submit_pass(engine, rid, "verify_all", &fx.w_rev, &c_verify).unwrap();
}

#[test]
fn lint_gate_documentation_profile_end_to_end_run() {
    // End-to-end `--workflow documentation` run using real CodeDomainProvider + DocsDomainProvider.
    let doc_ws = Workspace::with_files(&[
        (
            ".gitignore",
            ".acdd/code-map.sqlite*\n.acdd/state.sqlite*\n.acdd/extraction-cache/\n",
        ),
        (
            "acdd.yaml",
            "roots: [src, docs]\nspecs:\n  milestones:\n    path: docs/milestones\n",
        ),
        ("src/lib.rs", "pub fn helper() -> i32 { 1 }\n"),
        (
            "docs/architecture/guide.md",
            "---\ntitle: Docs Profile Fixture\ndoc_type: architecture\n---\n# Guide\n\n> - INV-DOC-CLEAN: `src/lib.rs` exports [`base`](../../src/lib.rs).\n",
        ),
        (
            "docs/milestones/AR-902-docs-run.md",
            r#"---
id: AR-902
title: Documentation Profile E2E
status: active
---
# Documentation Profile E2E

### task: d1
```yaml
task_ref: d1
target: Update architecture doc
scope: [docs/architecture/guide.md]
```
"#,
        ),
    ]);
    init_lint_repo(&doc_ws, "docs/run-ar902");
    doc_ws.build();

    let engine = open_real_engine(&doc_ws);
    let StateCommandOutput::Start(doc_started) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some("docs/milestones/AR-902-docs-run.md".to_owned()),
            workflow: Some("documentation".to_owned()),
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp for documentation profile");
    };
    let rid = doc_started.run.run_id.to_string();
    let rid = rid.as_str();
    assert_eq!(doc_started.run.profile_id.as_str(), "documentation");

    let arch = WorkerId::new("doc-arch").unwrap();
    let doc_b = WorkerId::new("doc-builder").unwrap();
    let doc_r = WorkerId::new("doc-reviewer").unwrap();

    let c_syn = claim_node(&engine, rid, "blueprint_synthesis.synthesize", &arch);
    let blueprint_proof: Value = json!({
        "cited_invariants": ["INV-DOC-CLEAN"],
        "cited_symbols": ["src/lib.rs::base"],
        "global_negative_boundaries": ["Do not mutate src/"],
        "blackboard_decision_id": "1",
        "tasks": {
            "d1": {
                "layer": "docs",
                "summary": "Update architecture doc",
                "exported_interfaces": ["docs/architecture/guide.md"],
                "negative_boundaries": ["Do not touch src/"],
                "incoming_seams": [],
                "outgoing_seams": []
            }
        }
    });
    submit(
        &engine,
        SubmitReq {
            custom_evidence: Some(blueprint_proof),
            summary: Some("blueprint ready".to_owned()),
            ..pass_req(rid, "blueprint_synthesis.synthesize", &arch, &c_syn)
        },
    )
    .unwrap();

    let c_bp_rev = claim_node(&engine, rid, "blueprint_synthesis.review", &doc_r);
    submit_review_pass(
        &engine,
        rid,
        "blueprint_synthesis.review",
        &doc_r,
        &c_bp_rev,
        DOCS_CONTOURS,
        "blueprint approved",
    );

    let c_d1 = claim_node(&engine, rid, "d1.build", &doc_b);
    verify_node(&engine, rid, "d1.build", &doc_b, &c_d1).unwrap();
    submit_pass(&engine, rid, "d1.build", &doc_b, &c_d1).unwrap();

    let c_d1_rev = claim_node(&engine, rid, "d1.review", &doc_r);
    submit_review_pass(
        &engine,
        rid,
        "d1.review",
        &doc_r,
        &c_d1_rev,
        DOCS_CONTOURS,
        "d1 verified",
    );

    let c_d1_del = claim_node(&engine, rid, "d1.deliver", &doc_r);
    submit_pass(&engine, rid, "d1.deliver", &doc_r, &c_d1_del).unwrap();

    // `verify_docs` runs `docs.links` + `lint.lint` ([arch, docs]).
    let c_vdocs = claim_node(&engine, rid, "verify_docs", &doc_r);
    verify_node(&engine, rid, "verify_docs", &doc_r, &c_vdocs).unwrap();
    submit_pass(&engine, rid, "verify_docs", &doc_r, &c_vdocs).unwrap();

    let c_int = claim_node(&engine, rid, "integration_review", &doc_r);
    submit_review_pass(
        &engine,
        rid,
        "integration_review",
        &doc_r,
        &c_int,
        DOCS_CONTOURS,
        "integration docs clean",
    );

    let c_hand = claim_node(&engine, rid, "handoff", &doc_r);
    let StateCommandOutput::Submit(hand_resp) = submit(
        &engine,
        SubmitReq {
            summary: Some("docs profile handoff".to_owned()),
            ..pass_req(rid, "handoff", &doc_r, &c_hand)
        },
    )
    .unwrap() else {
        panic!("expected SubmitResp");
    };
    assert_eq!(hand_resp.new_node_status, NodeStatus::Completed);
    assert_eq!(hand_resp.run_status, RunStatus::Completed);
}

// Baseline owner source shared by the diff-duplicates / cochange / reuse_hint tests below.
const BASE_OWNER: &str = "\
pub fn shared_target(v: i32) -> i32 { v + 1 }
pub fn shared_helper(v: i32) -> i32 { v * 2 }
pub fn owner_fn(x: i32) -> i32 {
    let a = x + 10;
    let b = a * 20;
    let c = b - 30;
    let d = c + 40;
    let e = d * 50;
    let f = e - 60;
    shared_target(f) + shared_helper(f)
}
pub fn owner_caller_one(x: i32) -> i32 { owner_fn(x) + 1 }
pub fn owner_caller_two(x: i32) -> i32 { owner_fn(x) + 2 }
pub fn pre_existing_clone(x: i32) -> i32 {
    let a = x + 10;
    let b = a * 20;
    let c = b - 30;
    let d = c + 40;
    let e = d * 50;
    let f = e - 60;
    shared_target(f) + shared_helper(f)
}
pub struct Original;
impl Original {
    pub fn same_name(&self, x: i32) -> i32 {
        let p = x + 11;
        let q = p * 22;
        let r = q - 33;
        let s = r + 44;
        let t = s * 55;
        t - 66
    }
}
pub struct Alpha(pub u32);
impl From<u32> for Alpha {
    fn from(v: u32) -> Self {
        let a = v.wrapping_add(1);
        let b = a.wrapping_mul(2);
        let c = b.wrapping_add(3);
        let d = c.wrapping_mul(4);
        let e = d.wrapping_add(5);
        Self(e)
    }
}
pub trait Display {
    fn render(&self, x: i32) -> i32;
}
pub struct CustomA;
impl Display for CustomA {
    fn render(&self, x: i32) -> i32 {
        let a = x + 10;
        let b = a * 2;
        let c = b + 3;
        let d = c * 4;
        let e = d + 5;
        e
    }
}
pub struct OwnA;
impl OwnA {
    pub fn from(v: u32) -> u32 {
        let a = v.wrapping_add(10);
        let b = a.wrapping_mul(20);
        let c = b.wrapping_add(30);
        let d = c.wrapping_mul(40);
        let e = d.wrapping_add(50);
        e
    }
}
pub fn free_from_a(v: u32) -> u32 {
    let a = v.wrapping_add(100);
    let b = a.wrapping_mul(200);
    let c = b.wrapping_add(300);
    let d = c.wrapping_mul(400);
    let e = d.wrapping_add(500);
    e
}
";

struct XrayFixture {
    ws: Workspace,
    providers: Arc<CompositeDomainProvider>,
    check_req: DomainCheckReq,
}

fn xray_fixture() -> XrayFixture {
    let ws = Workspace::new();
    let root = ws.root();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/baseline.rs"), BASE_OWNER).unwrap();
    // 9 changed siblings + 4 untouched disallowed siblings each share 2 callees
    // (`shared_target` + `shared_helper`) with baseline.rs, strictly outranking
    // `eligible_ninth.rs` (1 shared callee) if truncation happened before filtering.
    for i in 0..9 {
        fs::write(
                root.join(format!("src/changed_{i}.rs")),
                format!(
                    "use crate::baseline::{{shared_helper, shared_target}};\npub fn c_{i}(x: i32) -> i32 {{ shared_target(x + {i}) + shared_helper(x) }}\n"
                ),
            )
            .unwrap();
    }
    for i in 0..4 {
        fs::write(
                root.join(format!("src/disallowed_{i}.rs")),
                format!(
                    "use crate::baseline::{{shared_helper, shared_target}};\npub fn d_{i}(x: i32) -> i32 {{ shared_target(x + {i}) + shared_helper(x) }}\n"
                ),
            )
            .unwrap();
    }
    fs::write(
            root.join("src/eligible_ninth.rs"),
            "use crate::baseline::shared_target;\npub fn ninth(x: i32) -> i32 { shared_target(x + 99) }\n",
        )
        .unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    let mut lib_rs = String::from("pub mod baseline;\npub mod eligible_ninth;\n");
    for i in 0..9 {
        lib_rs.push_str(&format!("pub mod changed_{i};\n"));
    }
    for i in 0..4 {
        lib_rs.push_str(&format!("pub mod disallowed_{i};\n"));
    }
    fs::write(root.join("src/lib.rs"), lib_rs).unwrap();

    init_lint_repo(&ws, "main");
    ws.build();
    let adapter = acdd_core::config::Adapter::default();
    let db_path = root.join(".acdd/code-map.sqlite");
    let providers = build_domain_providers(
        root,
        &adapter,
        &crate::common::lint_of(root, &adapter),
        Some(&db_path),
        Vec::new(),
    )
    .unwrap();
    let mut many_changed: Vec<String> = (0..9).map(|i| format!("src/changed_{i}.rs")).collect();
    many_changed.push("src/baseline.rs".to_owned());
    let exposure_policy = acdd_core::path_policy::WorkspacePathPolicy::from_workspace_config(
        ".acdd/state.sqlite",
        ".acdd/code-map.sqlite",
        xray_disallowed_paths(),
    );
    let check_req = DomainCheckReq {
        run_id: "xray-check".parse().unwrap(),
        node_cursor: "t1.build".parse().unwrap(),
        gate_id: "build".parse().unwrap(),
        workspace_root: root.to_path_buf(),
        worktree: root.to_path_buf(),
        admitted_scope: vec!["src/baseline.rs".to_owned()],
        changed_paths: many_changed,
        test_target: None,
        path_policy: exposure_policy,
        baseline_ref: Some("HEAD".to_owned()),
        node_tags: vec![],
        deferred_public_seams: vec![],
        candidate_tree: None,
        gate_trees: Default::default(),
    };
    XrayFixture {
        ws,
        providers,
        check_req,
    }
}

fn xray_disallowed_paths() -> Vec<String> {
    (0..4).map(|i| format!("src/disallowed_{i}.rs")).collect()
}

#[test]
fn lint_gate_duplicates_cochange_exposure_and_same_file_callable_identity() {
    let XrayFixture {
        ws,
        providers,
        check_req,
    } = xray_fixture();
    let root = ws.root();
    let db_path = root.join(".acdd/code-map.sqlite");
    let many_changed = check_req.changed_paths.clone();
    let exposure_policy = check_req.path_policy.clone();
    let disallowed_paths = xray_disallowed_paths();

    // 1. Comment + line-shift edit on baseline.rs: pre-existing exact clones & Original::same_name stay Warn (Passed),
    //    AND higher-count changed_0..8 and exposure-disallowed disallowed_0..3 (2 shared callees each)
    //    must NEVER leak and must NOT crowd out eligible_ninth.rs (1 shared callee).
    fs::write(
        root.join("src/baseline.rs"),
        format!("// leading line shift comment\n// second comment line\n{BASE_OWNER}pub fn ratchet_probe() -> u8 {{ 7 }}\n"),
    )
    .unwrap();
    let outcome = providers
        .run_check(
            "lint.lint",
            &json!({ "categories": ["duplicates"] }),
            &check_req,
        )
        .unwrap();
    match outcome {
        DomainCheckOutcome::Passed { diagnostics, .. } => {
            assert!(
                    diagnostics
                        .iter()
                        .any(|d| d.starts_with("[xray.cochange]") && d.contains("src/eligible_ninth.rs")),
                    "expected [xray.cochange] for eligible_ninth.rs in passing diagnostics: {diagnostics:?}"
                );
            // Verify-side edit_pulse ratchets name the new public callable against the gate baseline.
            assert!(
                diagnostics.iter().any(|d| d
                    .starts_with("[edit_pulse.new_public_symbol] src/baseline.rs:")
                    && d.contains("`ratchet_probe`")),
                "{diagnostics:?}"
            );
            assert!(
                    diagnostics
                        .iter()
                        .all(|d| !disallowed_paths.iter().any(|p| d.contains(p))),
                    "exposure-disallowed siblings must never leak into [xray.cochange]: {diagnostics:?}"
                );
        }
        other => panic!("comment/line-shift edit must pass: {other:?}"),
    }
    let conn = reader::open_locked(&db_path, root).unwrap();
    let siblings =
        collect_untouched_cochange_siblings(&conn, root, &many_changed, Some(&exposure_policy), 3)
            .unwrap();
    assert!(
            siblings.iter().any(|(_, sib, _)| sib == "src/eligible_ninth.rs"),
            "higher-count changed/disallowed siblings must not suppress eligible_ninth.rs: {siblings:?}"
        );
    assert!(
            siblings
                .iter()
                .all(|(_, sib, _)| !disallowed_paths.contains(sib)),
            "exposure-disallowed siblings must not leak from collect_untouched_cochange_siblings: {siblings:?}"
        );
    drop(conn);

    // 2. Canonical callable structural identity: adding Introduced::same_name in the same file
    //    as Original::same_name MUST promote to duplicates.exact Error.
    fs::write(
            root.join("src/baseline.rs"),
            format!(
                "{BASE_OWNER}\npub struct Introduced;\nimpl Introduced {{\n    pub fn same_name(&self, x: i32) -> i32 {{\n        let p = x + 11;\n        let q = p * 22;\n        let r = q - 33;\n        let s = r + 44;\n        let t = s * 55;\n        t - 66\n    }}\n}}\n"
            ),
        )
        .unwrap();
    let same_name_outcome = providers
        .run_check(
            "lint.lint",
            &json!({ "categories": ["duplicates"] }),
            &DomainCheckReq {
                admitted_scope: vec!["src/baseline.rs".to_owned()],
                changed_paths: vec!["src/baseline.rs".to_owned()],
                ..check_req.clone()
            },
        )
        .unwrap();
    assert!(
            matches!(
                same_name_outcome,
                DomainCheckOutcome::Failed { ref diagnostics, .. }
                    if diagnostics.iter().any(|d| d.contains("duplicates.exact"))
                        // Ratchet advisories stay on a failing verify too.
                        && diagnostics.iter().any(|d| d.starts_with("[edit_pulse.new_public_symbol] src/baseline.rs:"))
            ),
            "Introduced::same_name in same file as Original::same_name must fail with duplicates.exact: {same_name_outcome:?}"
        );
    fs::write(root.join("src/baseline.rs"), BASE_OWNER).unwrap();
}

#[test]
fn lint_gate_duplicates_std_trait_resolution_and_crate_alias_shadowing_matrix() {
    let XrayFixture {
        ws,
        providers,
        check_req,
    } = xray_fixture();
    let root = ws.root();

    // 3. Real indexed impl trait resolution matrix:
    //    (a) std `impl From<u32> for Beta` (<=6 stmts, different literals) -> Passed (exempted!)
    //    (b) local custom `impl Display for CustomB` -> Failed (`duplicates.similar`, NOT exempted!)
    //    (c) inherent `impl OwnB::from` -> Failed (`duplicates.similar`, NOT exempted!)
    //    (d) free function `free_from_b` -> Failed (`duplicates.similar`, NOT exempted!)
    for (rel_path, code, expect_pass) in [
            (
                "src/std_from.rs",
                "pub struct Beta(pub u32);\nimpl From<u32> for Beta {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(91);\n        let b = a.wrapping_mul(92);\n        let c = b.wrapping_add(93);\n        let d = c.wrapping_mul(94);\n        let e = d.wrapping_add(95);\n        Self(e)\n    }\n}\n",
                true,
            ),
            (
                "src/custom_display.rs",
                "use crate::baseline::Display;\npub struct CustomB;\nimpl Display for CustomB {\n    fn render(&self, x: i32) -> i32 {\n        let a = x + 71;\n        let b = a * 72;\n        let c = b + 73;\n        let d = c * 74;\n        let e = d + 75;\n        e\n    }\n}\n",
                false,
            ),
            (
                "src/inherent_from.rs",
                "pub struct OwnB;\nimpl OwnB {\n    pub fn from(v: u32) -> u32 {\n        let a = v.wrapping_add(61);\n        let b = a.wrapping_mul(62);\n        let c = b.wrapping_add(63);\n        let d = c.wrapping_mul(64);\n        let e = d.wrapping_add(65);\n        e\n    }\n}\n",
                false,
            ),
            (
                "src/free_from.rs",
                "pub fn free_from_b(v: u32) -> u32 {\n    let a = v.wrapping_add(81);\n    let b = a.wrapping_mul(82);\n    let c = b.wrapping_add(83);\n    let d = c.wrapping_mul(84);\n    let e = d.wrapping_add(85);\n    e\n}\n",
                false,
            ),
            (
                "src/macro_local_from.rs",
                "macro_rules! define_local_from {\n    () => {\n        pub trait From<T> {\n            fn from(v: T) -> Self;\n        }\n    };\n}\ndefine_local_from!();\npub struct MacroAlpha(pub u32);\nimpl From<u32> for MacroAlpha {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(11);\n        let b = a.wrapping_mul(12);\n        let c = b.wrapping_add(13);\n        let d = c.wrapping_mul(14);\n        let e = d.wrapping_add(15);\n        Self(e)\n    }\n}\npub struct MacroBeta(pub u32);\nimpl From<u32> for MacroBeta {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(21);\n        let b = a.wrapping_mul(22);\n        let c = b.wrapping_add(23);\n        let d = c.wrapping_mul(24);\n        let e = d.wrapping_add(25);\n        Self(e)\n    }\n}\n",
                false,
            ),
            (
                "src/local_from_control.rs",
                "pub trait LocalFrom<T> {\n    fn from(v: T) -> Self;\n}\npub struct LocalAlpha(pub u32);\nimpl LocalFrom<u32> for LocalAlpha {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(31);\n        let b = a.wrapping_mul(32);\n        let c = b.wrapping_add(33);\n        let d = c.wrapping_mul(34);\n        let e = d.wrapping_add(35);\n        Self(e)\n    }\n}\npub struct LocalBeta(pub u32);\nimpl LocalFrom<u32> for LocalBeta {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(41);\n        let b = a.wrapping_mul(42);\n        let c = b.wrapping_add(43);\n        let d = c.wrapping_mul(44);\n        let e = d.wrapping_add(45);\n        Self(e)\n    }\n}\n",
                false,
            ),
            (
                "src/macro_local_qualified_std_from.rs",
                "#![no_std]\nmacro_rules! local_std {\n    () => {\n        pub mod std {\n            pub mod convert {\n                pub trait From<T> {\n                    fn from(v: T) -> Self;\n                }\n            }\n        }\n    };\n}\nlocal_std!();\npub struct QualMacroAlpha(pub u32);\nimpl std::convert::From<u32> for QualMacroAlpha {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(11);\n        let b = a.wrapping_mul(12);\n        let c = b.wrapping_add(13);\n        let d = c.wrapping_mul(14);\n        let e = d.wrapping_add(15);\n        Self(e)\n    }\n}\npub struct QualMacroBeta(pub u32);\nimpl std::convert::From<u32> for QualMacroBeta {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(21);\n        let b = a.wrapping_mul(22);\n        let c = b.wrapping_add(23);\n        let d = c.wrapping_mul(24);\n        let e = d.wrapping_add(25);\n        Self(e)\n    }\n}\n",
                false,
            ),
            (
                "src/std_qualified_from.rs",
                "pub struct QualStdAlpha(pub u32);\nimpl std::convert::From<u32> for QualStdAlpha {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(51);\n        let b = a.wrapping_mul(52);\n        let c = b.wrapping_add(53);\n        let d = c.wrapping_mul(54);\n        let e = d.wrapping_add(55);\n        Self(e)\n    }\n}\npub struct QualStdBeta(pub u32);\nimpl std::convert::From<u32> for QualStdBeta {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(61);\n        let b = a.wrapping_mul(62);\n        let c = b.wrapping_add(63);\n        let d = c.wrapping_mul(64);\n        let e = d.wrapping_add(65);\n        Self(e)\n    }\n}\n",
                true,
            ),
            (
                "src/local_mod_std_from.rs",
                "#![no_std]\npub mod std {\n    pub mod convert {\n        pub trait From<T> {\n            fn from(v: T) -> Self;\n        }\n    }\n}\npub struct LocalModAlpha(pub u32);\nimpl std::convert::From<u32> for LocalModAlpha {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(71);\n        let b = a.wrapping_mul(72);\n        let c = b.wrapping_add(73);\n        let d = c.wrapping_mul(74);\n        let e = d.wrapping_add(75);\n        Self(e)\n    }\n}\npub struct LocalModBeta(pub u32);\nimpl std::convert::From<u32> for LocalModBeta {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(81);\n        let b = a.wrapping_mul(82);\n        let c = b.wrapping_add(83);\n        let d = c.wrapping_mul(84);\n        let e = d.wrapping_add(85);\n        Self(e)\n    }\n}\n",
                false,
            ),
            (
                "src/abs_std_qualified_from.rs",
                "pub struct AbsStdAlpha(pub u32);\nimpl ::std::convert::From<u32> for AbsStdAlpha {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(91);\n        let b = a.wrapping_mul(92);\n        let c = b.wrapping_add(93);\n        let d = c.wrapping_mul(94);\n        let e = d.wrapping_add(95);\n        Self(e)\n    }\n}\npub struct AbsStdBeta(pub u32);\nimpl ::std::convert::From<u32> for AbsStdBeta {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(101);\n        let b = a.wrapping_mul(102);\n        let c = b.wrapping_add(103);\n        let d = c.wrapping_mul(104);\n        let e = d.wrapping_add(105);\n        Self(e)\n    }\n}\n",
                true,
            ),
            (
                "src/abs_core_qualified_from.rs",
                "pub struct AbsCoreAlpha(pub u32);\nimpl ::core::convert::From<u32> for AbsCoreAlpha {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(111);\n        let b = a.wrapping_mul(112);\n        let c = b.wrapping_add(113);\n        let d = c.wrapping_mul(114);\n        let e = d.wrapping_add(115);\n        Self(e)\n    }\n}\npub struct AbsCoreBeta(pub u32);\nimpl ::core::convert::From<u32> for AbsCoreBeta {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(121);\n        let b = a.wrapping_mul(122);\n        let c = b.wrapping_add(123);\n        let d = c.wrapping_mul(124);\n        let e = d.wrapping_add(125);\n        Self(e)\n    }\n}\n",
                true,
            ),
            (
                "src/abs_alias_std_from.rs",
                "#![no_std]\nextern crate self as std;\npub mod convert { pub trait From<T> { fn from(v: T) -> Self; } }\npub struct AbsAliasAlpha(pub u32);\nimpl ::std::convert::From<u32> for AbsAliasAlpha {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(131);\n        let b = a.wrapping_mul(132);\n        let c = b.wrapping_add(133);\n        let d = c.wrapping_mul(134);\n        let e = d.wrapping_add(135);\n        Self(e)\n    }\n}\npub struct AbsAliasBeta(pub u32);\nimpl ::std::convert::From<u32> for AbsAliasBeta {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(141);\n        let b = a.wrapping_mul(142);\n        let c = b.wrapping_add(143);\n        let d = c.wrapping_mul(144);\n        let e = d.wrapping_add(145);\n        Self(e)\n    }\n}\n",
                false,
            ),
        ] {
            fs::write(root.join(rel_path), code).unwrap();
            let res = providers
                .run_check(
                    "lint.lint",
                    &json!({ "categories": ["duplicates"] }),
                    &DomainCheckReq {
                        admitted_scope: vec![rel_path.to_owned()],
                        changed_paths: vec![rel_path.to_owned()],
                        ..check_req.clone()
                    },
                )
                .unwrap();
            if expect_pass {
                assert!(
                    matches!(res, DomainCheckOutcome::Passed { .. }),
                    "expected recognized std trait mapper in {rel_path} to pass, got {res:?}"
                );
            } else {
                assert!(
                    matches!(
                        res,
                        DomainCheckOutcome::Failed { ref diagnostics, .. }
                            if diagnostics.iter().any(|d| d.contains("duplicates.similar"))
                    ),
                    "expected non-std/custom/inherent/free clone in {rel_path} to fail duplicates.similar, got {res:?}"
                );
            }
            fs::remove_file(root.join(rel_path)).unwrap();
        }

    // 3b. Cross-file trait-name isolation & crate-root extern crate alias shadowing (#716):
    //     (a) Unrelated `pub trait Display` in `src/local_fmt.rs` must NOT block `::std::fmt::Display` in `src/std_display.rs`.
    //     (b) Crate-root `extern crate self as std;` + re-export alias `From` in `src/lib.rs` MUST shadow `::std::convert::From` in `src/probe.rs`.
    fs::write(
        root.join("src/local_fmt.rs"),
        "pub trait Display { fn fmt(&self) -> u32; }\n",
    )
    .unwrap();
    fs::write(
            root.join("src/std_display.rs"),
            "pub struct StdDispA(pub u32);\nimpl ::std::fmt::Display for StdDispA {\n    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {\n        let a = self.0.wrapping_add(1);\n        let b = a.wrapping_mul(2);\n        let c = b.wrapping_add(3);\n        let d = c.wrapping_mul(4);\n        write!(f, \"{}\", d)\n    }\n}\npub struct StdDispB(pub u32);\nimpl ::std::fmt::Display for StdDispB {\n    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {\n        let a = self.0.wrapping_add(11);\n        let b = a.wrapping_mul(12);\n        let c = b.wrapping_add(13);\n        let d = c.wrapping_mul(14);\n        write!(f, \"{}\", d)\n    }\n}\n",
        )
        .unwrap();
    let cross_file_std = providers
        .run_check(
            "lint.lint",
            &json!({ "categories": ["duplicates"] }),
            &DomainCheckReq {
                admitted_scope: vec!["src/std_display.rs".to_owned()],
                changed_paths: vec!["src/std_display.rs".to_owned()],
                ..check_req.clone()
            },
        )
        .unwrap();
    assert!(
        matches!(cross_file_std, DomainCheckOutcome::Passed { .. }),
        "unrelated local Display trait must not block ::std::fmt::Display: {cross_file_std:?}"
    );
    fs::remove_file(root.join("src/local_fmt.rs")).unwrap();
    fs::remove_file(root.join("src/std_display.rs")).unwrap();

    fs::write(
            root.join("src/lib.rs"),
            "#![no_std]\nextern crate self as std;\npub mod other { pub trait MyFrom<T> { fn from(v: T) -> Self; } }\npub mod convert { pub use crate::other::MyFrom as From; }\n",
        )
        .unwrap();
    fs::write(
            root.join("src/probe.rs"),
            "pub struct ProbeA(pub u32);\nimpl ::std::convert::From<u32> for ProbeA {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(151);\n        let b = a.wrapping_mul(152);\n        let c = b.wrapping_add(153);\n        let d = c.wrapping_mul(154);\n        let e = d.wrapping_add(155);\n        Self(e)\n    }\n}\npub struct ProbeB(pub u32);\nimpl ::std::convert::From<u32> for ProbeB {\n    fn from(v: u32) -> Self {\n        let a = v.wrapping_add(161);\n        let b = a.wrapping_mul(162);\n        let c = b.wrapping_add(163);\n        let d = c.wrapping_mul(164);\n        let e = d.wrapping_add(165);\n        Self(e)\n    }\n}\n",
        )
        .unwrap();
    let crate_alias_shadowed = providers
        .run_check(
            "lint.lint",
            &json!({ "categories": ["duplicates"] }),
            &DomainCheckReq {
                admitted_scope: vec!["src/probe.rs".to_owned()],
                changed_paths: vec!["src/probe.rs".to_owned()],
                ..check_req.clone()
            },
        )
        .unwrap();
    assert!(
            matches!(
                crate_alias_shadowed,
                DomainCheckOutcome::Failed { ref diagnostics, .. }
                    if diagnostics.iter().any(|d| d.contains("duplicates.similar"))
            ),
            "crate-root extern crate self as std must shadow ::std::convert::From in src/probe.rs: {crate_alias_shadowed:?}"
        );
    fs::remove_file(root.join("src/lib.rs")).unwrap();
    fs::remove_file(root.join("src/probe.rs")).unwrap();

    // (c) `#![no_std]` with genuine `extern crate alloc;` must NOT shadow `::alloc::string::ToString`.
    fs::write(
            root.join("src/alloc_no_std.rs"),
            "#![no_std]\nextern crate alloc;\npub struct AllocA(pub u32);\nimpl ::alloc::string::ToString for AllocA {\n    fn to_string(&self) -> ::alloc::string::String {\n        let a = self.0.wrapping_add(1);\n        let b = a.wrapping_mul(2);\n        let c = b.wrapping_add(3);\n        let d = c.wrapping_mul(4);\n        ::alloc::format!(\"{}\", d)\n    }\n}\npub struct AllocB(pub u32);\nimpl ::alloc::string::ToString for AllocB {\n    fn to_string(&self) -> ::alloc::string::String {\n        let a = self.0.wrapping_add(11);\n        let b = a.wrapping_mul(12);\n        let c = b.wrapping_add(13);\n        let d = c.wrapping_mul(14);\n        ::alloc::format!(\"{}\", d)\n    }\n}\n",
        )
        .unwrap();
    let alloc_no_std = providers
        .run_check(
            "lint.lint",
            &json!({ "categories": ["duplicates"] }),
            &DomainCheckReq {
                admitted_scope: vec!["src/alloc_no_std.rs".to_owned()],
                changed_paths: vec!["src/alloc_no_std.rs".to_owned()],
                ..check_req.clone()
            },
        )
        .unwrap();
    assert!(
            matches!(alloc_no_std, DomainCheckOutcome::Passed { .. }),
            "genuine #![no_std] extern crate alloc; must not shadow ::alloc::string::ToString: {alloc_no_std:?}"
        );
    fs::remove_file(root.join("src/alloc_no_std.rs")).unwrap();
}

#[test]
fn lint_gate_duplicates_reuse_hint_masked_clone_and_file_monolith_ratchet() {
    let XrayFixture {
        ws,
        providers,
        check_req,
    } = xray_fixture();
    let root = ws.root();

    // 4. Partial-similarity (0.45..0.80) reuse_hint ranked by inbound callers without hardcoded repo names.
    let partial_overlap = "\
use crate::baseline::{shared_helper, shared_target};
pub fn partial_probe(x: i32) -> i32 {
    let a = x + 10;
    let b = a * 20;
    let c = b - 30;
    let d = c + 40;
    let extra = shared_helper(d) + 777;
    let extra2 = extra * 3;
    shared_target(extra2)
}
";
    fs::write(root.join("src/partial_overlap.rs"), partial_overlap).unwrap();
    let hint_outcome = providers
        .run_check(
            "lint.lint",
            &json!({ "categories": ["duplicates"] }),
            &DomainCheckReq {
                admitted_scope: vec!["src/partial_overlap.rs".to_owned()],
                changed_paths: vec!["src/partial_overlap.rs".to_owned()],
                ..check_req.clone()
            },
        )
        .unwrap();
    match hint_outcome {
        DomainCheckOutcome::Passed { diagnostics, .. } => {
            let hint = diagnostics
                .iter()
                .find(|d| d.starts_with("[xray.reuse_hint]"))
                .unwrap_or_else(|| {
                    panic!("expected [xray.reuse_hint] diagnostic: {diagnostics:?}")
                });
            assert!(
                hint.contains("owner_fn"),
                "expected canonical owner_fn in hint: {hint}"
            );
            assert!(
                hint.contains("2 inbound callers"),
                "expected inbound caller rank in hint: {hint}"
            );
            assert!(
                !hint.contains("acdd-core")
                    && !hint.contains("contextunity-acdd")
                    && !hint.contains("build_manifests.rs"),
                "reuse hint must not contain hardcoded repo names: {hint}"
            );
        }
        other => panic!("expected Passing outcome with reuse_hint, got {other:?}"),
    }
    fs::remove_file(root.join("src/partial_overlap.rs")).unwrap();

    // 5. Newly introduced 7-stmt literal-masked clone -> Failed (`duplicates.similar`).
    let masked_clone = "\
use crate::baseline::{shared_helper, shared_target};
pub fn new_masked_clone(x: i32) -> i32 {
    let a = x + 101;
    let b = a * 202;
    let c = b - 303;
    let d = c + 404;
    let e = d * 505;
    let f = e - 606;
    shared_target(f) + shared_helper(f)
}
";
    fs::write(root.join("src/new_clone.rs"), masked_clone).unwrap();
    let masked_outcome = providers
        .run_check(
            "lint.lint",
            &json!({ "categories": ["duplicates"] }),
            &DomainCheckReq {
                admitted_scope: vec!["src/new_clone.rs".to_owned()],
                changed_paths: vec!["src/new_clone.rs".to_owned()],
                ..check_req.clone()
            },
        )
        .unwrap();
    assert!(
        matches!(
            masked_outcome,
            DomainCheckOutcome::Failed { ref diagnostics, .. }
                if diagnostics.iter().any(|d| d.contains("duplicates.similar"))
        ),
        "new 7-stmt literal-masked clone must fail duplicates.similar: {masked_outcome:?}"
    );
    fs::remove_file(root.join("src/new_clone.rs")).unwrap();

    // 6. Git-baseline file-monolith ratchet (`max_file_prod_lines: 10` WARN, `max_file_prod_lines_error: 20` ERROR).
    fs::create_dir_all(root.join(".acdd/lint")).unwrap();
    fs::write(root.join("acdd.yaml"), "lint_dirs:\n  - .acdd/lint\n").unwrap();
    fs::write(
            root.join(".acdd/lint/zones.yaml"),
            "settings:\n  syntax.file_prod_lines_exceeded:\n    enabled: true\n    max_file_prod_lines: 10\n    max_file_prod_lines_error: 20\nzones:\n  src:\n    - \"src/**\"\n",
        )
        .unwrap();
    let existing_monolith = providers
        .run_check(
            "lint.lint",
            &json!({ "categories": ["syntax"] }),
            &DomainCheckReq {
                admitted_scope: vec!["src/eligible_ninth.rs".to_owned()],
                changed_paths: vec!["src/eligible_ninth.rs".to_owned()],
                ..check_req.clone()
            },
        )
        .unwrap();
    assert!(
        matches!(existing_monolith, DomainCheckOutcome::Passed { .. }),
        "unchanged file above warn threshold must stay non-blocking: {existing_monolith:?}"
    );
    let big_new: String = (0..25)
        .map(|i| format!("pub fn f_{i}() -> i32 {{ {i} }}\n"))
        .collect();
    fs::write(root.join("src/big_new.rs"), big_new).unwrap();
    let new_monolith = providers
        .run_check(
            "lint.lint",
            &json!({ "categories": ["syntax"] }),
            &DomainCheckReq {
                admitted_scope: vec!["src/big_new.rs".to_owned()],
                changed_paths: vec!["src/big_new.rs".to_owned()],
                ..check_req
            },
        )
        .unwrap();
    assert!(
        matches!(
            new_monolith,
            DomainCheckOutcome::Failed { ref diagnostics, .. }
                if diagnostics.iter().any(|d| d.contains("syntax.file_prod_lines_exceeded") && d.contains("error ratchet 20, new file"))
        ),
        "new file exceeding max_file_prod_lines_error must fail syntax ratchet: {new_monolith:?}"
    );
}

#[test]
fn lint_severity_alias_and_rule_owner_categories_matrix() {
    use acdd_code::lint_contract::{LintCategory as C, LintSeverity as S};
    for (raw, expected) in [("warn", S::Warn), ("warning", S::Warn), ("error", S::Error)] {
        assert_eq!(raw.parse::<S>().unwrap(), expected, "{raw}");
        assert_eq!(
            serde_json::from_value::<S>(json!(raw)).unwrap(),
            expected,
            "{raw}"
        );
    }
    assert!("fatal".parse::<S>().is_err());

    let ids = |raw: &[&str]| raw.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let default = C::DEFAULT_VERIFY.to_vec();
    let with = |extra: &[C]| [default.clone(), extra.to_vec()].concat();
    for (label, requested, rules, expected) in [
        ("no rules keeps engine default", None, ids(&[]), None),
        ("repo rule id adds nothing", None, ids(&["ARCH-X"]), None),
        (
            "unknown prefix adds nothing",
            None,
            ids(&["bogus.rule"]),
            None,
        ),
        (
            "owner appended to default",
            None,
            ids(&["cycles.scc"]),
            Some(with(&[C::Cycles])),
        ),
        (
            "explicit categories preserved",
            Some(vec![C::Syntax]),
            ids(&[
                " dead_tails.unreachable ",
                "duplicates.block",
                "dead_tails.x",
            ]),
            Some(vec![C::Syntax, C::DeadTails, C::Duplicates]),
        ),
        (
            "owner already requested",
            Some(vec![C::Cycles]),
            ids(&["cycles.scc"]),
            Some(vec![C::Cycles]),
        ),
    ] {
        assert_eq!(
            C::with_rule_owners(requested.as_deref(), &rules),
            expected,
            "{label}"
        );
    }
}
