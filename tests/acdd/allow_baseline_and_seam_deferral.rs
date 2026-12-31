use super::support::{git_cmd, init_git_repo_on_branch, pass_review_json};
use crate::common::Workspace;
use acdd::state_bridge::build_domain_providers;
use acdd_code::lint_contract::{LintCategory, LintSeverity, DEFAULT_LINT_ALLOW_PATH};
use acdd_code::{reader::codemap::CodeMapReader, spectrum::lint as db_lint};
use acdd_core::contracts::ids::{GateId, NodeCursor, RunId, RunName, WorkerId};
use acdd_core::errors::ErrorCode;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};
use acdd_core::response::{QueryOptions, ResponsePolicy};
use acdd_state::types::SubmitAction;
use acdd_state::usecases::dto::{ClaimReq, StartReq, SubmitReq, VerifyReq};
use acdd_state::usecases::{StateCommand, StateCommandOutput, StateEngine};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

fn open_engine(ws: &Workspace) -> StateEngine {
    let adapter = acdd_core::config::load_adapter(ws.root(), None).unwrap();
    let providers = build_domain_providers(
        ws.root(),
        &adapter,
        &crate::common::lint_of(ws.root(), &adapter),
        None,
        Vec::new(),
    )
    .unwrap();
    let mut cfg = super::support::base_engine_config(ws.root());
    cfg.code_db_path = Some(acdd_core::config::resolve_code_db_path(ws.root(), None));
    cfg.spec_collections = adapter.specs.clone();
    cfg.workflows_dirs = adapter.workflows_dirs.clone();
    cfg.modules = adapter.modules.clone();
    StateEngine::open(cfg, providers).unwrap()
}

fn claim_node(
    engine: &StateEngine,
    rid: &str,
    node: &str,
    worker: &WorkerId,
    force: bool,
) -> acdd_state::context::ClaimResp {
    let StateCommandOutput::Claim(resp) = engine
        .execute(StateCommand::Claim(ClaimReq {
            run: Some(rid.to_owned()),
            node: Some(node.to_owned()),
            worker_id: worker.clone(),
            session_fingerprint: None,
            force,
            steal_remote: force,
            worktree: None,
            detail: Default::default(),
        }))
        .unwrap()
    else {
        panic!("expected ClaimResp");
    };
    *resp
}

fn lint_all_dead_tails(root: &Path, db_path: &Path, custom_allow: Option<&Path>) -> Value {
    let (_, lint) = acdd_code::scanner::load_workspace(root, None).unwrap();
    let session = CodeMapReader::open_locked(db_path, root).unwrap();
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(100), 0, None, None).unwrap();
    let cats = [LintCategory::DeadTails];
    let req = db_lint::LintRequest {
        target: None,
        paths: None,
        categories: Some(&cats),
        rule_ids: None,
        minimum_severity: Some(LintSeverity::Error),
        architecture: Some(&lint),
        workspace_root: Some(root),
        page: &page,
    };
    match custom_allow {
        Some(p) => session
            .reader()
            .run_lint_with_diff(
                &req,
                Some(&db_lint::LintDiffContext {
                    custom_allow_path: Some(p),
                    ..Default::default()
                }),
            )
            .unwrap(),
        None => session.reader().run_lint_with_diff(&req, None).unwrap(),
    }
}

/// Regenerates the dead-tails allow baseline through the operator CLI and returns its JSON report.
fn write_allow_cli(root: &Path) -> Value {
    let cli_out = crate::common::cli::run_cli_args(&[
        std::ffi::OsString::from("--root"),
        root.as_os_str().to_os_string(),
        std::ffi::OsString::from("lint"),
        std::ffi::OsString::from("--categories"),
        std::ffi::OsString::from("dead_tails"),
        std::ffi::OsString::from("--severity"),
        std::ffi::OsString::from("error"),
        std::ffi::OsString::from("--write-allow"),
        std::ffi::OsString::from("--format"),
        std::ffi::OsString::from("json"),
    ]);
    assert!(
        cli_out.status.success(),
        "acdd lint --write-allow failed: {}",
        String::from_utf8_lossy(&cli_out.stderr)
    );
    serde_json::from_slice(&cli_out.stdout).expect("json output")
}

#[test]
fn allow_baseline_suppresses_accepted_allows_removal_fails_new_and_isolates_adapter() {
    // 0. LintAllowFile schema validation & roundtrip matrix.
    let allow = acdd_code::lint_contract::LintAllowFile::from_entries(vec![
        acdd_code::lint_contract::LintAllowEntry::from_parts(
            "dead_tails.unreachable".parse().unwrap(),
            "./src\\lib.rs",
            Some("src.lib.old"),
            None,
        ),
        acdd_code::lint_contract::LintAllowEntry::from_parts(
            "dead_tails.unreachable".parse().unwrap(),
            "src/lib.rs",
            Some("src.lib.old"),
            None,
        ),
    ]);
    assert_eq!(allow.entries.len(), 1);
    assert_eq!(
        allow.entries[0].reason, None,
        "a legacy entry has no reason"
    );
    assert_eq!(
        acdd_code::lint_contract::LintAllowFile::parse_yaml(&allow.to_yaml().unwrap()).unwrap(),
        allow
    );
    // A reason is kept verbatim, survives the YAML roundtrip, and never splits one finding into two
    // entries: an explicit reason wins over a legacy reasonless copy in any input order, and
    // conflicting reasons resolve to the lexicographically first one.
    let with_reason = |reason: &str| acdd_code::lint_contract::LintAllowEntry {
        reason: Some(reason.to_owned()),
        ..allow.entries[0].clone()
    };
    for (entries, kept) in [
        (
            vec![
                with_reason(" accepted facade "),
                with_reason("other wording"),
            ],
            " accepted facade ",
        ),
        (
            vec![allow.entries[0].clone(), with_reason("owner accepted")],
            "owner accepted",
        ),
        (
            vec![with_reason("owner accepted"), allow.entries[0].clone()],
            "owner accepted",
        ),
    ] {
        let reasoned = acdd_code::lint_contract::LintAllowFile::from_entries(entries);
        assert_eq!(reasoned.entries.len(), 1);
        assert_eq!(reasoned.entries[0].reason.as_deref(), Some(kept));
        assert_eq!(
            acdd_code::lint_contract::LintAllowFile::parse_yaml(&reasoned.to_yaml().unwrap())
                .unwrap(),
            reasoned
        );
    }
    for raw in [
        "version: 1\nextra: true\n",
        "version: 2\nentries: []\n",
        "version: 1\nentries:\n  - rule_id: x\n    path: ../escape.rs\n",
        "version: 1\nentries:\n  - rule_id: \" \"\n    path: src/lib.rs\n",
        "version: 1\nentries:\n  - rule_id: x\n    path: src/lib.rs\n    reason: \" \"\n",
    ] {
        assert_eq!(
            acdd_code::lint_contract::LintAllowFile::parse_yaml(raw)
                .unwrap_err()
                .code,
            ErrorCode::WorkflowSchemaInvalid
        );
    }

    let ws = Workspace::with_files(&[
        ("acdd.yaml", "roots: [src]\n"),
        (
            ".acdd/lint/rules.yaml",
            "settings:\n  dead_tails.unused_public_api:\n    enabled: true\n",
        ),
        (
            "src/lib.rs",
            "pub fn accepted_one() -> i32 { 1 }\npub fn accepted_two() -> i32 { 2 }\n",
        ),
    ]);
    ws.build();
    let root = ws.root();
    let db_path = root.join(".acdd/code-map.sqlite");

    // 1. Missing allow.yaml evaluates findings normally and captures initial adapter digest.
    let before_adapter = acdd_core::config::load_adapter(root, None).unwrap();
    let baseline_report = lint_all_dead_tails(root, &db_path, None);
    assert_eq!(
        baseline_report["summary"]["errors"], 2,
        "{baseline_report:?}"
    );

    // 2. Operator regeneration via CLI `--write-allow` writes deterministic .acdd/lint/allow.yaml
    //    without breaking load_adapter or changing adapter.digest.
    let cli_json = write_allow_cli(root);
    assert_eq!(cli_json["allow_baseline"]["path"], DEFAULT_LINT_ALLOW_PATH);
    assert_eq!(cli_json["allow_baseline"]["written"], true);
    assert_eq!(cli_json["allow_baseline"]["entries"], 2);

    let after_adapter = acdd_core::config::load_adapter(root, None).unwrap();
    assert_eq!(
        before_adapter.digest, after_adapter.digest,
        "allow.yaml must not enter adapter.digest or trigger cold index rebuilds"
    );

    // 3. Normal lint suppresses listed findings (and lint.lint/run_lint_with_diff never mutates allow.yaml).
    let allow_before_bytes = fs::read(root.join(DEFAULT_LINT_ALLOW_PATH)).unwrap();
    let suppressed_report = lint_all_dead_tails(root, &db_path, None);
    assert_eq!(
        suppressed_report["summary"]["errors"], 0,
        "{suppressed_report:?}"
    );
    assert_eq!(suppressed_report["summary"]["suppressed"], 2);

    // 4. Line shifts in the same file still match the stable allow key.
    fs::write(
        root.join("src/lib.rs"),
        "// shift 1\n// shift 2\n// shift 3\npub fn accepted_one() -> i32 { 1 }\npub fn accepted_two() -> i32 { 2 }\n",
    )
    .unwrap();
    ws.delta(&["src/lib.rs"]);
    let shifted_report = lint_all_dead_tails(root, &db_path, None);
    assert_eq!(shifted_report["summary"]["errors"], 0, "{shifted_report:?}");

    // 5. Adding a new finding fails only on the new finding.
    fs::write(
        root.join("src/lib.rs"),
        "// shift\npub fn accepted_one() -> i32 { 1 }\npub fn accepted_two() -> i32 { 2 }\npub fn new_unlisted() -> i32 { 3 }\n",
    )
    .unwrap();
    ws.delta(&["src/lib.rs"]);
    let added_report = lint_all_dead_tails(root, &db_path, None);
    assert_eq!(added_report["summary"]["errors"], 1, "{added_report:?}");
    assert_eq!(added_report["items"][0]["symbol"], "src.lib.new_unlisted");

    // 6. Removing a listed finding (plus the new one) never fails even while allow.yaml still lists it.
    fs::write(
        root.join("src/lib.rs"),
        "pub fn accepted_two() -> i32 { 2 }\n",
    )
    .unwrap();
    ws.delta(&["src/lib.rs"]);
    let removed_report = lint_all_dead_tails(root, &db_path, None);
    assert_eq!(removed_report["summary"]["errors"], 0, "{removed_report:?}");
    assert_eq!(
        fs::read(root.join(DEFAULT_LINT_ALLOW_PATH)).unwrap(),
        allow_before_bytes,
        "lint runs must never mutate allow.yaml"
    );

    // 6b. Regeneration keeps the reason of each finding still present, also when the file repeats
    //     that finding as a legacy reasonless entry, and drops removed findings.
    let allow_path = root.join(DEFAULT_LINT_ALLOW_PATH);
    let mut reasoned_allow = acdd_code::lint_contract::LintAllowFile::parse_yaml(
        &fs::read_to_string(&allow_path).unwrap(),
    )
    .unwrap();
    let mut legacy_copies = String::new();
    for entry in &mut reasoned_allow.entries {
        let symbol = entry.symbol.clone().unwrap();
        legacy_copies += &format!(
            "- rule_id: {}\n  path: {}\n  symbol: {symbol}\n",
            entry.rule_id, entry.path
        );
        entry.reason = Some(format!("owner keeps {symbol}"));
    }
    fs::write(
        &allow_path,
        reasoned_allow.to_yaml().unwrap() + &legacy_copies,
    )
    .unwrap();
    assert_eq!(write_allow_cli(root)["allow_baseline"]["entries"], 1);
    let regenerated = fs::read_to_string(&allow_path).unwrap();
    let kept = acdd_code::lint_contract::LintAllowFile::parse_yaml(&regenerated).unwrap();
    assert_eq!(kept.entries.len(), 1, "{regenerated}");
    assert_eq!(
        kept.entries[0].reason.as_deref(),
        Some("owner keeps src.lib.accepted_two")
    );
    assert_eq!(regenerated, kept.to_yaml().unwrap(), "deterministic YAML");

    // 7. Malformed / unknown-field allow file fails closed with WorkflowSchemaInvalid;
    //    path traversal and symlink escapes fail closed.
    fs::write(
        root.join(".acdd/lint/bad_allow.yaml"),
        "version: 1\nentries:\n  - rule_id: dead_tails.unused_public_api\n    path: src/lib.rs\n    line: 4\n",
    )
    .unwrap();
    let bad_err =
        db_lint::allow::load_allow_file(root, Some(Path::new(".acdd/lint/bad_allow.yaml")))
            .unwrap_err();
    let bad_acdd = bad_err
        .chain()
        .find_map(|cause| cause.downcast_ref::<acdd_core::errors::AcddError>())
        .unwrap();
    assert_eq!(bad_acdd.code, ErrorCode::WorkflowSchemaInvalid);

    assert!(db_lint::allow::load_allow_file(root, Some(Path::new("../escape.yaml"))).is_err());
    #[cfg(unix)]
    {
        let outside = root.parent().unwrap().join("outside_allow.yaml");
        fs::write(&outside, "version: 1\nentries: []\n").unwrap();
        std::os::unix::fs::symlink(&outside, root.join(".acdd/lint/link_allow.yaml")).unwrap();
        assert!(db_lint::allow::load_allow_file(
            root,
            Some(Path::new(".acdd/lint/link_allow.yaml"))
        )
        .is_err());
    }
}

#[test]
fn outgoing_seams_defers_declared_public_api_on_task_gates_only() {
    // 0. LintAllowFile schema validation & roundtrip matrix.
    let allow = acdd_code::lint_contract::LintAllowFile::from_entries(vec![
        acdd_code::lint_contract::LintAllowEntry::from_parts(
            "dead_tails.unreachable".parse().unwrap(),
            "./src\\lib.rs",
            Some("src.lib.old"),
            None,
        ),
        acdd_code::lint_contract::LintAllowEntry::from_parts(
            "dead_tails.unreachable".parse().unwrap(),
            "src/lib.rs",
            Some("src.lib.old"),
            None,
        ),
    ]);
    assert_eq!(allow.entries.len(), 1);
    assert_eq!(
        acdd_code::lint_contract::LintAllowFile::parse_yaml(&allow.to_yaml().unwrap()).unwrap(),
        allow
    );
    for raw in [
        "version: 1\nextra: true\n",
        "version: 2\nentries: []\n",
        "version: 1\nentries:\n  - rule_id: x\n    path: ../escape.rs\n",
        "version: 1\nentries:\n  - rule_id: \" \"\n    path: src/lib.rs\n",
    ] {
        assert_eq!(
            acdd_code::lint_contract::LintAllowFile::parse_yaml(raw)
                .unwrap_err()
                .code,
            ErrorCode::WorkflowSchemaInvalid
        );
    }

    let ws = Workspace::with_files(&[
        (
            ".gitignore",
            ".acdd/code-map.sqlite*\n.acdd/state.sqlite*\n.acdd/extraction-cache/\n",
        ),
        (
            "acdd.yaml",
            "roots: [src]\nspecs:\n  milestones:\n    path: docs/milestones\n",
        ),
        (
            ".acdd/lint/rules.yaml",
            "settings:\n  dead_tails.unused_public_api:\n    enabled: true\n",
        ),
        (
            ".acdd/workflows/default.yaml",
            r#"version: 2
inherit: code
git:
  isolation: in_place
  worktrees: manual
save: none
contours:
  claims:
    description: "Verify"
    criteria: ["Verify"]
agents:
  architect: {}
  builder: {}
  independent_reviewer:
    reuse: never
commands:
  test:
    command: "echo ok"
    test_filter: "--filter {test}"
  build_check:
    command: "echo ok"
  verify_all:
    command: "echo ok"
  ok_cmd:
    command: "echo ok"
gates:
  - id: blueprint_synthesis
    gates:
      - id: synthesize
        agent: architect
        proof: blueprint
        pass: review
      - id: review
        agent: independent_reviewer
        proof: review
        independent_from: [synthesize]
        need: [synthesize]
        contours: [claims]
  - id: tasks
    need: [blueprint_synthesis]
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
                categories: [dead_tails]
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
  - id: integration_review
    agent: independent_reviewer
    need: [tasks.deliver]
    checks:
      - check: lint.lint
        with:
          categories: [dead_tails]
    proof: review
    contours: [claims]
    pass: handoff
  - id: handoff
    need: [integration_review]
    save: commit
"#,
        ),
        (
            "src/inner.rs",
            "pub struct DeclaredReexport;\n",
        ),
        (
            "src/lib.rs",
            "pub mod inner;\npub use inner::DeclaredReexport;\npub fn declared_seam() -> i32 { 1 }\npub fn undeclared_extra() -> i32 { 2 }\n",
        ),
        (
            "docs/milestones/AC-902-seam.md",
            r#"---
id: AC-902
title: Seam Deferral
status: active
---
# Seam Deferral

### task: t1
```yaml
task_ref: t1
target: Producer task
scope: [src/lib.rs, src/inner.rs]
```

### task: t2
```yaml
task_ref: t2
target: Consumer task
depends_on: [t1]
scope: [src/lib.rs]
```
"#,
        ),
    ]);
    init_git_repo_on_branch(ws.root(), "main");
    fs::write(
        ws.root().join("src/lib.rs"),
        "pub mod inner;\npub use inner::DeclaredReexport;\npub fn declared_seam() -> i32 { 1 }\npub fn undeclared_extra() -> i32 { 2 }\n",
    )
    .unwrap();
    let _ = git_cmd(ws.root(), &["add", "."]);
    let _ = git_cmd(ws.root(), &["commit", "-m", "seed seam workspace"]);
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
    let engine = open_engine(&ws);

    let StateCommandOutput::Start(started) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some("docs/milestones/AC-902-seam.md".to_owned()),
            run_name: Some(RunName::new("seam-run").unwrap()),
            in_place: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let rid = started.run.run_id.to_string();

    // Complete blueprint_synthesis with outgoing_seams on t1 -> t2.
    let arch_w = WorkerId::new("arch-1").unwrap();
    let rev_w = WorkerId::new("rev-1").unwrap();
    let b_w = WorkerId::new("builder-1").unwrap();
    claim_node(
        &engine,
        &rid,
        "blueprint_synthesis.synthesize",
        &arch_w,
        false,
    );
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "blueprint_synthesis.synthesize".to_owned(),
            worker_id: arch_w,
            claim_revision: None,
            action: SubmitAction::Pass,
            test_target: None,
            rejection_findings: None,
            custom_evidence: Some(json!({
                "cited_invariants": ["INV-SINGLE-OWNER"],
                "cited_symbols": ["declared_seam", "DeclaredReexport"],
                "global_negative_boundaries": ["none"],
                "blackboard_decision_id": "bb-seam",
                "rejected_alternatives": [{
                    "option": "inline seam",
                    "steelman_strength": "single task",
                    "killer_evidence": "INV-SINGLE-OWNER",
                    "revisit_when": "single consumer"
                }],
                "tasks": {
                    "t1": {
                        "layer": "core",
                        "summary": "produce seam",
                        "exported_interfaces": ["crate::declared_seam", "crate::DeclaredReexport"],
                        "negative_boundaries": ["none"],
                        "canonical_owners": ["src/lib.rs"],
                        "mechanism_rules": ["defer declared seam until consumer finishes"],
                        "consumers": ["t2"],
                        "edge_cases": ["blank/wildcard ignored"],
                        "reference_patterns": ["src/lib.rs"],
                        "max_net_loc": 200,
                        "incoming_seams": [],
                        "outgoing_seams": [
                            { "target_task": "t2", "contract_type": "shared_type", "contract_ref": "crate::declared_seam", "specification": "Producer fn" },
                            { "target_task": "t2", "contract_type": "shared_type", "contract_ref": "crate::DeclaredReexport", "specification": "Reexport" },
                            { "target_task": "t2", "contract_type": "shared_type", "contract_ref": "", "specification": "Blank ignored" },
                            { "target_task": "t2", "contract_type": "shared_type", "contract_ref": "crate::*", "specification": "Wildcard ignored" }
                        ]
                    },
                    "t2": {
                        "layer": "core",
                        "summary": "consume seam",
                        "exported_interfaces": [],
                        "negative_boundaries": ["none"],
                        "canonical_owners": ["src/lib.rs"],
                        "mechanism_rules": ["wire consumer"],
                        "consumers": ["main"],
                        "edge_cases": ["none"],
                        "reference_patterns": ["src/lib.rs"],
                        "max_net_loc": 200,
                        "incoming_seams": [],
                        "outgoing_seams": []
                    }
                }
            })),
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: true,
            worktree: None,
        })))
        .unwrap();
    claim_node(&engine, &rid, "blueprint_synthesis.review", &rev_w, false);
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "blueprint_synthesis.review".to_owned(),
            worker_id: rev_w.clone(),
            claim_revision: None,
            action: SubmitAction::Pass,
            test_target: None,
            rejection_findings: None,
            custom_evidence: Some(pass_review_json(&["claims"], "blueprint ok")),
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: true,
            worktree: None,
        })))
        .unwrap();

    // 1. Producer t1.build verify fails ONLY on undeclared_extra (declared_seam & DeclaredReexport are skipped).
    claim_node(&engine, &rid, "t1.build", &b_w, false);
    let fail_err = engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(rid.clone()),
            node: "t1.build".to_owned(),
            worker_id: Some(b_w.clone()),
            claim_revision: None,
            test_target: None,
            worktree: None,
        }))
        .unwrap_err();
    let msg = fail_err.to_string();
    assert!(
        msg.contains("undeclared_extra"),
        "expected undeclared_extra violation: {msg}"
    );
    assert!(
        !msg.contains("declared_seam"),
        "declared_seam must be deferred: {msg}"
    );
    assert!(
        !msg.contains("DeclaredReexport"),
        "DeclaredReexport must be deferred: {msg}"
    );

    // 2. Also verify empty changed_paths + deferred_public_seams still skips declared seams, and digest salt tracks seams + allow.yaml.
    let task_req = DomainCheckReq {
        run_id: RunId::new(&rid).unwrap(),
        node_cursor: "t1.build".parse::<NodeCursor>().unwrap(),
        gate_id: GateId::new("build").unwrap(),
        workspace_root: ws.root().to_path_buf(),
        worktree: ws.root().to_path_buf(),
        admitted_scope: vec!["src/lib.rs".into(), "src/inner.rs".into()],
        changed_paths: Vec::new(),
        test_target: None,
        path_policy: WorkspacePathPolicy::default(),
        baseline_ref: None,
        node_tags: Vec::new(),
        deferred_public_seams: vec![
            "crate::declared_seam".into(),
            "crate::DeclaredReexport".into(),
        ],
        candidate_tree: None,
        gate_trees: Default::default(),
    };
    let FreshnessObservation::Passed {
        execution_digest_salt: salt_with_seams,
        ..
    } = providers
        .observe_freshness(
            "lint.lint",
            &json!({"categories": ["dead_tails"]}),
            &task_req,
        )
        .unwrap()
    else {
        panic!("expected freshness pass");
    };
    let FreshnessObservation::Passed {
        execution_digest_salt: salt_no_seams,
        ..
    } = providers
        .observe_freshness(
            "lint.lint",
            &json!({"categories": ["dead_tails"]}),
            &DomainCheckReq {
                deferred_public_seams: Vec::new(),
                ..task_req.clone()
            },
        )
        .unwrap()
    else {
        panic!("expected freshness pass");
    };
    assert_ne!(
        salt_with_seams, salt_no_seams,
        "live digest must bind deferred_public_seams"
    );

    // 3. Removing undeclared_extra lets t1.build verify & submit pass!
    fs::write(
        ws.root().join("src/lib.rs"),
        "pub mod inner;\npub use inner::DeclaredReexport;\npub fn declared_seam() -> i32 { 1 }\n",
    )
    .unwrap();
    let StateCommandOutput::Verify(vresp) = engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(rid.clone()),
            node: "t1.build".to_owned(),
            worker_id: Some(b_w.clone()),
            claim_revision: None,
            test_target: None,
            worktree: None,
        }))
        .unwrap()
    else {
        panic!("expected VerifyResp");
    };
    assert!(
        vresp.passed,
        "t1.build must pass once undeclared_extra is removed"
    );

    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.build".to_owned(),
            worker_id: b_w.clone(),
            claim_revision: None,
            action: SubmitAction::Pass,
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: true,
            worktree: None,
        })))
        .unwrap();
    claim_node(&engine, &rid, "t1.review", &rev_w, false);
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.review".to_owned(),
            worker_id: rev_w.clone(),
            claim_revision: None,
            action: SubmitAction::Pass,
            test_target: None,
            rejection_findings: None,
            custom_evidence: Some(pass_review_json(&["claims"], "t1 ok")),
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: true,
            worktree: None,
        })))
        .unwrap();
    claim_node(&engine, &rid, "t1.deliver", &b_w, false);
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.deliver".to_owned(),
            worker_id: b_w.clone(),
            claim_revision: None,
            action: SubmitAction::Pass,
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: true,
            worktree: None,
        })))
        .unwrap();

    // Complete t2 without wiring a caller for declared_seam -> integration_review must catch it!
    claim_node(&engine, &rid, "t2.build", &b_w, false);
    // For t2, declared_seam has no deferred_public_seams so we skip verify on t2 by checking integration_review directly
    // via CodeDomainProvider without exemption, and verify t2 completion via direct check on integration_review.
    let integration_outcome = providers
        .run_check(
            "lint.lint",
            &json!({"categories": ["dead_tails"]}),
            &DomainCheckReq {
                node_cursor: "integration_review".parse().unwrap(),
                gate_id: GateId::new("integration_review").unwrap(),
                admitted_scope: Vec::new(),
                deferred_public_seams: Vec::new(),
                ..task_req
            },
        )
        .unwrap();
    assert!(
        matches!(
            integration_outcome,
            DomainCheckOutcome::Failed { ref diagnostics, .. }
                if diagnostics.iter().any(|d| d.contains("declared_seam"))
                    && diagnostics.iter().any(|d| d.contains("DeclaredReexport"))
        ),
        "integration_review must report uncalled declared seams: {integration_outcome:?}"
    );
}

#[test]
fn inplace_first_claim_ratchet_preserves_initial_tree_on_reclaim() {
    let initial_file: String = (0..12)
        .map(|i| format!("pub fn f_{i}() -> i32 {{ {i} }}\n"))
        .collect();

    let ws = Workspace::with_files(&[
        (
            ".gitignore",
            ".acdd/code-map.sqlite*\n.acdd/state.sqlite*\n.acdd/extraction-cache/\n",
        ),
        (
            "acdd.yaml",
            "roots: [src]\nspecs:\n  milestones:\n    path: docs/milestones\n",
        ),
        (
            ".acdd/lint/rules.yaml",
            "settings:\n  syntax.file_prod_lines_exceeded:\n    enabled: true\n    max_file_prod_lines: 5\n    max_file_prod_lines_error: 10\n",
        ),
        (
            ".acdd/workflows/default.yaml",
            r#"version: 2
inherit: base
git:
  isolation: in_place
  worktrees: manual
save: none
agents:
  builder: {}
commands:
  ok_cmd:
    command: "echo ok"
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
                categories: [syntax]
          pass: deliver
        - id: deliver
          need: [build]
          save: commit
"#,
        ),
        ("src/ratchet.rs", &initial_file),
        (
            "docs/milestones/AC-903-ratchet.md",
            "---\nid: AC-903\ntitle: Ratchet\nstatus: active\n---\n# Ratchet\n\n### task: t1\n```yaml\ntask_ref: t1\ntarget: Ratchet check\nscope: [src/ratchet.rs]\n```\n",
        ),
    ]);
    init_git_repo_on_branch(ws.root(), "main");
    let _ = git_cmd(ws.root(), &["config", "commit.gpgsign", "false"]);
    ws.build();

    let engine = open_engine(&ws);
    let StateCommandOutput::Start(started) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some("docs/milestones/AC-903-ratchet.md".to_owned()),
            run_name: Some(RunName::new("ratchet-run").unwrap()),
            in_place: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let rid = started.run.run_id.to_string();
    let b_w = WorkerId::new("builder-1").unwrap();
    let b_w2 = WorkerId::new("builder-2").unwrap();

    // First claim captures 12-line src/ratchet.rs (node.claim_tree = Tree1, parent_task.claim_tree = None).
    claim_node(&engine, &rid, "t1.build", &b_w, false);

    // Grow src/ratchet.rs to 15 lines and force re-claim (which recaptures node.claim_tree = Tree2).
    let grown_file: String = (0..15)
        .map(|i| format!("pub fn f_{i}() -> i32 {{ {i} }}\n"))
        .collect();
    fs::write(ws.root().join("src/ratchet.rs"), grown_file).unwrap();
    claim_node(&engine, &rid, "t1.build", &b_w2, true);

    // Verify must compare against first-claim Tree1 (12 lines), NOT recaptured Tree2 (15 lines), so it fails!
    let err = engine
        .execute(StateCommand::Verify(VerifyReq {
            run: Some(rid),
            node: "t1.build".to_owned(),
            worker_id: Some(b_w2),
            claim_revision: None,
            test_target: None,
            worktree: None,
        }))
        .unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("syntax.file_prod_lines_exceeded") && msg.contains("baseline 12"),
        "expected ratchet failure against first-claim baseline 12, got: {msg}"
    );
}
