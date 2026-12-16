use super::super::support::{
    base_engine_config, git_cmd, init_git_repo_on_branch, pass_review_json,
};
use crate::common::Workspace;
use acdd_core::config::Adapter;
use acdd_core::contracts::ids::{GateId, NodeCursor, RunId, RunName, TaskRef, TreeOid, WorkerId};
use acdd_core::errors::ErrorCode;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::{DomainContextReq, DomainTaskScope};
use acdd_state::context::render_claim_prompt_markdown;
use acdd_state::types::{
    FindingItem, FindingSeverity, RejectionFindings, RejectionKind, SubmitAction,
};
use acdd_state::usecases::dto::{ClaimReq, ContextReq, ExtendScopeReq, StartReq, SubmitReq};
use acdd_state::usecases::{
    StateCommand, StateCommandOutput, StateEngine, StateQuery, StateQueryEngine, StateQueryOutput,
};
use contextunity_acdd::state_bridge::services::build_domain_providers;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

#[test]
fn code_review_signals_real_git_multi_round_and_budget_matrix() {
    let ws = Workspace::new();
    let repo = ws.root();
    init_git_repo_on_branch(repo, "main");
    ws.write(".gitignore", ".acdd/\n.worktrees/\n");
    ws.write("src/a.rs", "pub fn a() -> i32 {\n    1\n}\n");
    ws.write("src/shared.rs", "pub fn s() -> i32 {\n    0\n}\n");
    ws.write("src/done.rs", "pub fn d() -> i32 {\n    0\n}\n");
    ws.write("src/extended.rs", "pub fn ext() -> i32 {\n    0\n}\n");
    ws.write(
        "tests/existing_test.rs",
        "#[test]\nfn check_vals() {\n    let x = 1;\n    assert_eq!(x, 1);\n    let y = 2;\n    assert_eq!(y, 2);\n    let z = 3;\n    assert_eq!(z, 3);\n}\n",
    );
    ws.write(
        "tests/deleted_test.rs",
        "#[test]\nfn gone() {\n    assert_eq!(1, 1);\n}\n",
    );
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::write(repo.join("tests/test_binary.bin"), [0u8, 1, 2, 3]).unwrap();
    ws.write(
        "tests/таб\ttest.rs",
        "#[test]\nfn utf8_tab() {\n    let v = 1;\n    assert_eq!(v, 1);\n    assert_eq!(v + 1, 2);\n}\n",
    );
    ws.write(
        "tests/case[1].rs",
        "#[test]\nfn bracket_case() {\n    assert_eq!(1, 1);\n}\n",
    );
    ws.write(
        "tests/case1.rs",
        "#[test]\nfn plain_case() {\n    assert_eq!(1, 1);\n    assert_eq!(2, 2);\n}\n",
    );
    for name in ["z1_test.rs", "z2_test.rs", "z3_test.rs"] {
        ws.write(format!("tests/{name}"), "#[test]\nfn z() {}\n");
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        fs::write(
            repo.join(OsStr::from_bytes(b"tests/raw_\xff_test.rs")),
            "#[test]\nfn raw_byte() {\n    assert_eq!(1, 1);\n}\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/raw_\u{fffd}_test.rs"),
            "#[test]\nfn repl_char() {\n    assert_eq!(1, 1);\n    assert_eq!(2, 2);\n}\n",
        )
        .unwrap();
    }
    let _ = git_cmd(repo, &["config", "diff.noprefix", "true"]);

    let rs_wf = |context_line: &str| {
        format!(
            r#"
version: 2
inherit: base
git: {{ isolation: worktree, worktrees: managed }}
agents:
  builder: {{ mode: subagent }}
  independent_reviewer: {{ mode: subagent }}
contours:
  claims: {{ description: "ok", criteria: ["ok"] }}
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: snapshot
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          contours: [claims]
{context_line}          independent_from: [build]
          need: [build]
          save:
            readonly: {{ immutable: true }}
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          proof: none
          save: commit
"#
        )
    };
    ws.write(
        ".acdd/workflows/review-signals.yaml",
        &rs_wf("          context: [code.review_signals]\n"),
    );
    ws.write(".acdd/workflows/no-lens.yaml", &rs_wf(""));
    let spec = "docs/milestones/AC-RS.md";
    ws.write(
        spec,
        r#"---
id: AC-RS
title: Review Signals
status: planned
---
### task: t3
```yaml
task_ref: t3
scope: [src/done.rs]
```
### task: t1
```yaml
task_ref: t1
scope: [src/a.rs, src/shared.rs, src/done.rs, tests/existing_test.rs, tests/new_test.rs]
```
### task: t2
```yaml
task_ref: t2
scope: [src/shared.rs]
```
"#,
    );
    let _ = git_cmd(repo, &["add", "."]);
    let _ = git_cmd(repo, &["commit", "-m", "seed baseline"]);

    let cfg = base_engine_config(repo);
    let provider = build_domain_providers(repo, &Adapter::default(), None, Vec::new()).unwrap();
    let engine = StateEngine::open(cfg.clone(), provider.clone()).unwrap();

    let claim_in = |run: &str, node: &str, worker: &str| {
        let StateCommandOutput::Claim(resp) = engine
            .execute(StateCommand::Claim(ClaimReq {
                run: Some(run.to_owned()),
                node: Some(node.to_owned()),
                worker_id: WorkerId::new(worker).unwrap(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: Default::default(),
            }))
            .unwrap()
        else {
            panic!("expected ClaimResp");
        };
        resp
    };
    let pass_in = |run: &str, node: &str, worker: &str, review: Option<Value>| {
        engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(run.to_owned()),
                node: node.to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new(worker).unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: None,
                custom_evidence: review,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();
    };

    // 1. Workflow omitting code.review_signals never injects code.review_signals.
    let StateCommandOutput::Start(no_lens_start) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(spec.to_owned()),
            run_name: Some(RunName::new("no-lens").unwrap()),
            workflow: Some(".acdd/workflows/no-lens.yaml".to_owned()),
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let no_lens_rid = no_lens_start.run.run_id.to_string();
    claim_in(&no_lens_rid, "t3.build", "b0");
    pass_in(&no_lens_rid, "t3.build", "b0", None);
    let no_lens_rev = claim_in(&no_lens_rid, "t3.review", "r0");
    assert!(
        !no_lens_rev
            .context_lenses
            .contains_key("code.review_signals"),
        "workflow without code.review_signals must omit lens"
    );

    // 2. Declarative code.review_signals run: complete t3, extend t2, then run multi-round t1.
    let StateCommandOutput::Start(start) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(spec.to_owned()),
            run_name: Some(RunName::new("with-lens").unwrap()),
            workflow: Some(".acdd/workflows/review-signals.yaml".to_owned()),
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let rid = start.run.run_id.to_string();

    let claim_node = |node: &str, worker: &str| claim_in(&rid, node, worker);
    let pass_node = |node: &str, worker: &str, review: Option<Value>| {
        pass_in(&rid, node, worker, review);
    };
    let review_ok = Some(pass_review_json(&["claims"], "ok"));

    claim_node("t3.build", "b3");
    pass_node("t3.build", "b3", None);
    let r3 = claim_node("t3.review", "rev3");
    assert!(r3.context_lenses.contains_key("code.review_signals"));
    pass_node("t3.review", "rev3", review_ok);
    claim_node("t3.deliver", "rev3");
    pass_node("t3.deliver", "rev3", None);

    engine
        .execute(StateCommand::ExtendScope(ExtendScopeReq {
            run: Some(rid.clone()),
            node: "t2".to_owned(),
            paths: vec!["src/extended.rs".to_owned()],
            reason: "t2 extended scope".to_owned(),
            worker_id: None,
        }))
        .unwrap();

    let b1 = claim_node("t1.build", "b1");
    assert!(!b1.context_lenses.contains_key("code.review_signals"));
    let wt = PathBuf::from(&b1.worktree);
    let _ = git_cmd(&wt, &["config", "diff.noprefix", "true"]);
    fs::write(
        wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a1() -> i32 {\n    2\n}\n",
    )
    .unwrap();
    fs::write(
        wt.join("src/shared.rs"),
        "pub fn s() -> i32 {\n    0\n}\npub fn s2() -> i32 { 1 }\n",
    )
    .unwrap();
    fs::write(
        wt.join("src/done.rs"),
        "pub fn d() -> i32 {\n    0\n}\npub fn d2() -> i32 { 1 }\n",
    )
    .unwrap();
    fs::write(
        wt.join("src/extended.rs"),
        "pub fn ext() -> i32 {\n    0\n}\npub fn ext2() -> i32 { 1 }\n",
    )
    .unwrap();
    fs::write(
        wt.join("tests/new_test.rs"),
        "#[test]\nfn brand_new() {\n    assert_eq!(1, 1);\n}\n",
    )
    .unwrap();
    fs::write(
        wt.join("tests/existing_test.rs"),
        "#[test]\nfn check_vals() {\n    let x = 1;\n    let y = 2;\n    // assert_eq!(y, 2);\n    let z = 3;\n    assert!(z > 0);\n}\n",
    )
    .unwrap();
    fs::remove_file(wt.join("tests/deleted_test.rs")).unwrap();
    fs::write(wt.join("tests/test_binary.bin"), [0u8, 1, 2, 3, 4]).unwrap();
    fs::write(
        wt.join("tests/таб\ttest.rs"),
        "#[test]\nfn utf8_tab() {\n    let v = 1;\n    if false {\n    assert_eq!(v, 1);\n    }\n    debug_assert_eq!(v + 1, 2);\n}\n",
    )
    .unwrap();
    fs::write(
        wt.join("tests/case[1].rs"),
        "#[test]\nfn bracket_case() {\n    let keep = 1;\n    assert_eq!(keep, 1);\n}\n",
    )
    .unwrap();
    fs::write(
        wt.join("tests/case1.rs"),
        "#[test]\nfn plain_case() {\n    assert_eq!(1, 1);\n}\n",
    )
    .unwrap();
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        fs::remove_file(wt.join(OsStr::from_bytes(b"tests/raw_\xff_test.rs"))).unwrap();
        fs::write(
            wt.join("tests/raw_\u{fffd}_test.rs"),
            "#[test]\nfn repl_char() {\n}\n",
        )
        .unwrap();
    }
    pass_node("t1.build", "b1", None);

    let q_engine = StateQueryEngine::open_read_only(cfg, provider.clone()).unwrap();
    let query_review_context = || {
        let StateQueryOutput::Context(ctx) = q_engine
            .query(StateQuery::Context(ContextReq {
                run: Some(rid.clone()),
                node: Some("t1.review".to_owned()),
                worker_id: Some(WorkerId::new("rev1").unwrap()),
                detail: Some(acdd_core::response::Detail::Compact),
            }))
            .unwrap()
        else {
            panic!("expected Context");
        };
        ctx
    };
    let ctx_ready1 = query_review_context();

    let rev1 = claim_node("t1.review", "rev1");
    assert!(rev1.total_bytes <= 24_576, "claim must fit default budget");
    let sig1 = &rev1.context_lenses["code.review_signals"];
    assert_eq!(ctx_ready1.candidate_tree, rev1.candidate_tree);
    assert_eq!(
        ctx_ready1.context_lenses.get("code.review_signals"),
        Some(sig1)
    );
    assert_eq!(sig1["round_deltas"], json!([{ "round": 1, "net_loc": 5 }]));
    assert!(sig1.get("modified_existing_tests_omitted").is_none());

    let mut expected_tests = vec![
        json!({ "path": "tests/case1.rs", "added": 0, "removed": 1 }),
        json!({ "path": "tests/case[1].rs", "added": 2, "removed": 1 }),
        json!({ "path": "tests/deleted_test.rs", "added": 0, "removed": 4 }),
        json!({ "path": "tests/existing_test.rs", "added": 2, "removed": 3 }),
    ];
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        expected_tests.push(json!({ "path": "tests/raw_\\xff_test.rs", "added": 0, "removed": 4 }));
        expected_tests
            .push(json!({ "path": "tests/raw_\u{fffd}_test.rs", "added": 0, "removed": 2 }));
    }
    expected_tests.push(json!({ "path": "tests/test_binary.bin", "added": 0, "removed": 0 }));
    expected_tests.push(json!({ "path": "tests/таб\ttest.rs", "added": 3, "removed": 1 }));
    assert_eq!(sig1["modified_existing_tests"], json!(expected_tests));
    assert_eq!(
        sig1["foreign_scope_writes"],
        json!([
            { "path": "src/extended.rs", "task_ref": "t2" },
            { "path": "src/shared.rs", "task_ref": "t2" }
        ])
    );

    let md1 = render_claim_prompt_markdown(&rev1, None);
    assert!(md1.contains("code.review_signals"), "{md1}");
    assert!(md1.contains("`src/extended.rs`"), "{md1}");
    assert!(md1.contains("`tests/case[1].rs`"), "{md1}");

    let ctx1 = query_review_context();
    assert_eq!(ctx1.context_lenses.get("code.review_signals"), Some(sig1));

    let reject_req = |rev| {
        Box::new(SubmitReq {
            run: Some(rid.clone()),
            node: "t1.review".to_owned(),
            action: SubmitAction::Reject,
            worker_id: WorkerId::new("rev1").unwrap(),
            claim_revision: Some(rev),
            test_target: None,
            rejection_findings: Some(RejectionFindings {
                kind: RejectionKind::defect(),
                summary: "fix signals".to_owned(),
                blackboard_message_id: None,
                items: vec![FindingItem {
                    severity: FindingSeverity::High,
                    path: Some("src/a.rs".to_owned()),
                    message: "bad".to_owned(),
                    remediation: "fix".to_owned(),
                }],
            }),
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })
    };
    engine
        .execute(StateCommand::Submit(reject_req(rev1.claim_revision)))
        .unwrap();

    // Round 2: identical candidate_tree dedup.
    claim_node("t1.build", "b1");
    pass_node("t1.build", "b1", None);
    let rev2 = claim_node("t1.review", "rev1");
    assert_eq!(
        rev2.context_lenses["code.review_signals"]["round_deltas"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    engine
        .execute(StateCommand::Submit(reject_req(rev2.claim_revision)))
        .unwrap();

    // Round 3: +3 prod LOC and >8 modified tests truncate with omission count.
    claim_node("t1.build", "b1");
    fs::write(
        wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a1() -> i32 {\n    2\n}\npub fn a2() -> i32 {\n    3\n",
    )
    .unwrap();
    for name in ["z1_test.rs", "z2_test.rs", "z3_test.rs"] {
        fs::write(
            wt.join("tests").join(name),
            "#[test]\nfn z() {\n    assert!(true);\n}\n",
        )
        .unwrap();
    }
    pass_node("t1.build", "b1", None);
    fs::write(
        wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a1() -> i32 {\n    2\n}\npub fn a2() -> i32 {\n    3\npub fn a3() -> i32 { 4 }\n",
    )
    .unwrap();
    let ctx_ready3 = query_review_context();
    let rev3 = claim_node("t1.review", "rev1");
    let sig3 = &rev3.context_lenses["code.review_signals"];
    assert_eq!(ctx_ready3.candidate_tree, rev3.candidate_tree);
    assert_eq!(
        ctx_ready3.context_lenses.get("code.review_signals"),
        Some(sig3)
    );
    assert_eq!(
        sig3["round_deltas"],
        json!([
            { "round": 1, "net_loc": 5 },
            { "round": 2, "net_loc": 3 }
        ])
    );
    assert_eq!(sig3["modified_existing_tests"].as_array().unwrap().len(), 8);
    let expected_omitted = if cfg!(all(unix, not(target_os = "macos"))) {
        3
    } else {
        1
    };
    assert_eq!(
        sig3["modified_existing_tests_omitted"],
        json!(expected_omitted)
    );

    // 3. Direct CodeDomainProvider::provide_context('review_signals') edge cases.
    let base_ctx_req = DomainContextReq {
        run_id: RunId::new("rs-edge").unwrap(),
        node_cursor: "t1.review".parse::<NodeCursor>().unwrap(),
        gate_id: GateId::new("review").unwrap(),
        workspace_root: repo.to_path_buf(),
        worktree: wt.clone(),
        admitted_scope: vec![
            "src/a.rs".to_owned(),
            "src/shared.rs".to_owned(),
            "src/done.rs".to_owned(),
        ],
        target: None,
        max_bytes: 16_384,
        path_policy: WorkspacePathPolicy::default(),
        baseline_ref: Some("HEAD".to_owned()),
        candidate_tree: Some(rev3.candidate_tree.clone()),
        candidate_object_dir: None,
        rejected_claim_trees: vec![rev1.candidate_tree.clone()],
        reserved_task_scopes: vec![DomainTaskScope {
            task_ref: TaskRef::new("t2").unwrap(),
            scope: vec!["src/shared.rs".to_owned(), "src/extended.rs".to_owned()],
        }],
        lens_globs: Vec::new(),
        citation_text: None,
        params: serde_json::Value::Null,
    };
    let non_git = Workspace::new();
    for (label, bad_req) in [
        (
            "zero candidate_tree",
            DomainContextReq {
                candidate_tree: Some(TreeOid::new("0".repeat(40)).unwrap()),
                ..base_ctx_req.clone()
            },
        ),
        (
            "missing candidate_tree",
            DomainContextReq {
                candidate_tree: None,
                ..base_ctx_req.clone()
            },
        ),
        (
            "missing baseline_ref",
            DomainContextReq {
                baseline_ref: None,
                ..base_ctx_req.clone()
            },
        ),
        (
            "non-git worktree",
            DomainContextReq {
                worktree: non_git.root().to_path_buf(),
                ..base_ctx_req.clone()
            },
        ),
    ] {
        let val = provider
            .provide_context("code.review_signals", &bad_req)
            .unwrap();
        assert_eq!(val["items"], json!([]), "{label}: {val}");
        assert_eq!(val["total"], json!(0), "{label}: {val}");
        assert_eq!(val["truncated"], json!(false), "{label}: {val}");
    }

    let tight = provider
        .provide_context(
            "code.review_signals",
            &DomainContextReq {
                max_bytes: 220,
                ..base_ctx_req.clone()
            },
        )
        .unwrap();
    assert!(
        acdd_core::format::estimate_json_bytes(&tight) <= 220,
        "{tight}"
    );
    assert!(
        tight.get("round_deltas").is_some()
            && tight["modified_existing_tests_omitted"]
                .as_u64()
                .unwrap_or(0)
                > 0,
        "{tight}"
    );

    let exhausted = provider
        .provide_context(
            "code.review_signals",
            &DomainContextReq {
                max_bytes: 16,
                ..base_ctx_req
            },
        )
        .unwrap();
    assert_eq!(exhausted["items"], json!([]), "{exhausted}");
    assert_eq!(exhausted["truncated"], json!(true), "{exhausted}");

    // 4. Ready-context parity with a valid `save: none` predecessor.
    ws.write(
        ".acdd/workflows/save-none-build.yaml",
        r#"
version: 2
inherit: base
git: { isolation: worktree, worktrees: manual }
agents:
  builder: { mode: subagent }
  independent_reviewer: { mode: subagent }
contours:
  claims: { description: "ok", criteria: ["ok"] }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: none
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          contours: [claims]
          context: [code.review_signals]
          independent_from: [build]
          need: [build]
          save:
            readonly: { immutable: true }
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          proof: none
          save: commit
"#,
    );
    let StateCommandOutput::Start(sn_start) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(spec.to_owned()),
            run_name: Some(RunName::new("save-none-pred").unwrap()),
            workflow: Some(".acdd/workflows/save-none-build.yaml".to_owned()),
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let collect_objects = |root: &std::path::Path| -> std::collections::BTreeSet<PathBuf> {
        let mut out = std::collections::BTreeSet::new();
        let mut stack = vec![root.join(".git/objects")];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Ok(rel) = p.strip_prefix(root) {
                    out.insert(rel.to_path_buf());
                }
            }
        }
        out
    };
    let has_git_object = |repo_root: &std::path::Path, oid: &str| -> bool {
        std::process::Command::new("git")
            .current_dir(repo_root)
            .args(["cat-file", "-e", oid])
            .output()
            .unwrap()
            .status
            .success()
    };
    let blob_oid_readonly = |repo_root: &std::path::Path, file: &std::path::Path| -> String {
        let bytes = fs::read(file).unwrap();
        let out = std::process::Command::new("git")
            .current_dir(repo_root)
            .args(["hash-object", "--stdin"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                child.stdin.take().unwrap().write_all(&bytes)?;
                child.wait_with_output()
            })
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };

    let sn_rid = sn_start.run.run_id.to_string();
    claim_in(&sn_rid, "t1.build", "b_sn");
    ws.write(
        "src/a.rs",
        "pub fn a() -> i32 {\n    1\n}\npub fn a_sn() -> i32 { 2 }\n",
    );
    pass_in(&sn_rid, "t1.build", "b_sn", None);
    let sn_unstaged_blob = blob_oid_readonly(repo, &repo.join("src/a.rs"));
    let objs_before_sn = collect_objects(repo);
    assert!(
        !has_git_object(repo, &sn_unstaged_blob),
        "unstaged blob must not exist in .git/objects before Context"
    );
    let StateQueryOutput::Context(sn_ctx_ready) = q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(sn_rid.clone()),
            node: Some("t1.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_sn").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap()
    else {
        panic!("expected Context");
    };
    let objs_after_sn = collect_objects(repo);
    assert_eq!(
        objs_before_sn, objs_after_sn,
        "StateQuery::Context must not write any files into .git/objects"
    );
    assert!(
        !has_git_object(repo, &sn_unstaged_blob),
        "StateQuery::Context must keep unstaged blob absent from .git/objects"
    );
    let sn_rev = claim_in(&sn_rid, "t1.review", "rev_sn");
    assert!(
        !sn_ctx_ready
            .candidate_tree
            .as_str()
            .bytes()
            .all(|b| b == b'0'),
        "ready context after save:none predecessor must resolve nonzero live tree"
    );
    assert_eq!(sn_ctx_ready.candidate_tree, sn_rev.candidate_tree);
    assert_eq!(
        sn_ctx_ready.context_lenses.get("code.review_signals"),
        sn_rev.context_lenses.get("code.review_signals")
    );
    assert_eq!(
        sn_rev.context_lenses["code.review_signals"]["round_deltas"],
        json!([{ "round": 1, "net_loc": 1 }])
    );

    // 5. Managed task worktrees + `save: none` predecessor.
    let save_none_managed_wf = r#"
version: 2
inherit: base
git: { isolation: worktree, worktrees: managed }
agents:
  builder: { mode: subagent }
  independent_reviewer: { mode: subagent }
contours:
  claims: { description: "ok", criteria: ["ok"] }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: none
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          contours: [claims]
          context: [code.review_signals]
          independent_from: [build]
          need: [build]
          save:
            readonly: { immutable: true }
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          proof: none
          save: commit
"#;
    ws.write(
        ".acdd/workflows/save-none-managed.yaml",
        save_none_managed_wf,
    );
    let StateCommandOutput::Start(mg_start) = engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(spec.to_owned()),
            run_name: Some(RunName::new("save-none-managed").unwrap()),
            workflow: Some(".acdd/workflows/save-none-managed.yaml".to_owned()),
            worktree: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let mg_rid = mg_start.run.run_id.to_string();
    let mg_build = claim_in(&mg_rid, "t1.build", "b_mg");
    let mg_run_wt = PathBuf::from(&mg_build.worktree);
    let _ = git_cmd(&mg_run_wt, &["config", "diff.noprefix", "true"]);
    fs::write(
        mg_run_wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a_committed() -> i32 { 2 }\n",
    )
    .unwrap();
    git_cmd(&mg_run_wt, &["add", "src/a.rs"]);
    git_cmd(&mg_run_wt, &["commit", "-m", "scoped commit"]);
    fs::write(
        mg_run_wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a_committed() -> i32 { 2 }\npub fn a_unstaged() -> i32 { 3 }\n",
    )
    .unwrap();
    pass_in(&mg_rid, "t1.build", "b_mg", None);

    let mg_unstaged_blob = blob_oid_readonly(repo, &mg_run_wt.join("src/a.rs"));
    let objs_before_mg = collect_objects(repo);
    assert!(
        !has_git_object(repo, &mg_unstaged_blob),
        "unstaged blob must be absent from .git/objects before managed ready Context"
    );
    let StateQueryOutput::Context(mg_ctx_ready) = q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(mg_rid.clone()),
            node: Some("t1.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_mg").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap()
    else {
        panic!("expected Context");
    };
    let _ = q_engine
        .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
            run: Some(mg_rid.clone()),
            node: Some("t1.review".to_owned()),
            ..Default::default()
        }))
        .unwrap();
    let objs_after_mg = collect_objects(repo);
    assert_eq!(
        objs_before_mg, objs_after_mg,
        "StateQuery::Context/Show must not write any files into .git/objects"
    );
    assert!(
        !has_git_object(repo, &mg_unstaged_blob),
        "managed ready Context/Show must keep unstaged blob absent from .git/objects"
    );
    let mg_rev = claim_in(&mg_rid, "t1.review", "rev_mg");
    assert_eq!(mg_ctx_ready.candidate_tree, mg_rev.candidate_tree);
    assert_eq!(
        mg_ctx_ready.context_lenses.get("code.review_signals"),
        mg_rev.context_lenses.get("code.review_signals")
    );
    assert_eq!(
        mg_rev.context_lenses["code.review_signals"]["round_deltas"],
        json!([{ "round": 1, "net_loc": 0 }])
    );

    // 6. Tracked relative symlink parity (Context/Show/Claim) and staged gitlink shared ExternalGitDrift.
    let ws_sym = Workspace::new();
    let sym_repo = ws_sym.root();
    init_git_repo_on_branch(sym_repo, "main");
    ws_sym.write(".gitignore", ".acdd/\n.worktrees/\n");
    ws_sym.write("src/a.rs", "pub fn a() -> i32 { 1 }\n");
    ws_sym.write("src/b.rs", "pub fn b() -> i32 { 2 }\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink("a.rs", sym_repo.join("src/link.rs")).unwrap();
    ws_sym.write(
        ".acdd/workflows/sym.yaml",
        r#"
version: 2
inherit: base
git: { isolation: worktree, worktrees: managed }
agents:
  builder: { mode: subagent }
  independent_reviewer: { mode: subagent }
contours:
  claims: { description: "ok", criteria: ["ok"] }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          proof: none
          save: snapshot
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          contours: [claims]
          context: [code.review_signals]
          independent_from: [build]
          need: [build]
          save:
            readonly: { immutable: true }
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          proof: none
          save: commit
"#,
    );
    let sym_spec = "docs/milestones/AC-SYM.md";
    ws_sym.write(
        sym_spec,
        r#"---
id: AC-SYM
title: Symlink And Gitlink Parity
status: planned
---
### task: t1
```yaml
task_ref: t1
scope: [src/a.rs, src/b.rs, src/link.rs]
```
### task: t2
```yaml
task_ref: t2
scope: [src/a.rs, src/submod]
```
"#,
    );
    let _ = git_cmd(sym_repo, &["add", "."]);
    let _ = git_cmd(sym_repo, &["commit", "-m", "seed sym baseline"]);
    let sym_head = git_cmd(sym_repo, &["rev-parse", "HEAD"]);

    let sym_cfg = base_engine_config(sym_repo);
    let sym_provider =
        build_domain_providers(sym_repo, &Adapter::default(), None, Vec::new()).unwrap();
    let sym_engine = StateEngine::open(sym_cfg.clone(), sym_provider.clone()).unwrap();
    let sym_q_engine = StateQueryEngine::open_read_only(sym_cfg, sym_provider).unwrap();

    let StateCommandOutput::Start(sym_start) = sym_engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(sym_spec.to_owned()),
            run_name: Some(RunName::new("sym-parity").unwrap()),
            workflow: Some(".acdd/workflows/sym.yaml".to_owned()),
            worktree: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let sym_rid = sym_start.run.run_id.to_string();

    let sym_claim = |node: &str, worker: &str| {
        sym_engine.execute(StateCommand::Claim(ClaimReq {
            run: Some(sym_rid.clone()),
            node: Some(node.to_owned()),
            worker_id: WorkerId::new(worker).unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
    };
    let sym_pass_build = |node: &str, worker: &str| {
        sym_engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(sym_rid.clone()),
                node: node.to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new(worker).unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();
    };

    #[cfg(unix)]
    {
        let StateCommandOutput::Claim(t1_b) = sym_claim("t1.build", "b_sym").unwrap() else {
            panic!("expected ClaimResp");
        };
        let t1_wt = PathBuf::from(&t1_b.worktree);
        sym_pass_build("t1.build", "b_sym");

        fs::remove_file(t1_wt.join("src/link.rs")).unwrap();
        std::os::unix::fs::symlink("b.rs", t1_wt.join("src/link.rs")).unwrap();

        let objs_before_sym = collect_objects(sym_repo);
        let StateQueryOutput::Context(ctx_sym) = sym_q_engine
            .query(StateQuery::Context(ContextReq {
                run: Some(sym_rid.clone()),
                node: Some("t1.review".to_owned()),
                worker_id: Some(WorkerId::new("rev_sym").unwrap()),
                detail: Some(acdd_core::response::Detail::Compact),
            }))
            .unwrap()
        else {
            panic!("expected Context");
        };
        let StateQueryOutput::Show(show_sym) = sym_q_engine
            .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
                run: Some(sym_rid.clone()),
                node: Some("t1.review".to_owned()),
                ..Default::default()
            }))
            .unwrap()
        else {
            panic!("expected Show");
        };
        let objs_after_sym = collect_objects(sym_repo);
        assert_eq!(
            objs_before_sym, objs_after_sym,
            "symlink Context/Show preview must not write to .git/objects"
        );

        let StateCommandOutput::Claim(claim_sym) = sym_claim("t1.review", "rev_sym").unwrap()
        else {
            panic!("expected ClaimResp");
        };
        assert_eq!(ctx_sym.candidate_tree, claim_sym.candidate_tree);
        assert_eq!(
            ctx_sym.context_lenses.get("code.review_signals"),
            claim_sym.context_lenses.get("code.review_signals")
        );
        let show_preview = show_sym
            .context_preview
            .as_ref()
            .expect("show context_preview");
        assert_eq!(
            show_preview["candidate_tree"].as_str(),
            Some(claim_sym.candidate_tree.as_str())
        );
        assert_eq!(
            show_preview["context_lenses"].get("code.review_signals"),
            claim_sym.context_lenses.get("code.review_signals")
        );
        assert_eq!(
            claim_sym.context_lenses["code.review_signals"]["round_deltas"],
            json!([{ "round": 1, "net_loc": 0 }])
        );
    }

    let StateCommandOutput::Claim(t2_b) = sym_claim("t2.build", "b_gitlink").unwrap() else {
        panic!("expected ClaimResp");
    };
    let t2_wt = PathBuf::from(&t2_b.worktree);
    sym_pass_build("t2.build", "b_gitlink");
    git_cmd(
        &t2_wt,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sym_head},src/submod"),
        ],
    );

    let objs_before_gl = collect_objects(sym_repo);
    let ctx_gl_err = sym_q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(sym_rid.clone()),
            node: Some("t2.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_gl").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap_err();
    let show_gl_err = sym_q_engine
        .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
            run: Some(sym_rid.clone()),
            node: Some("t2.review".to_owned()),
            ..Default::default()
        }))
        .unwrap_err();
    let objs_after_gl = collect_objects(sym_repo);
    assert_eq!(
        objs_before_gl, objs_after_gl,
        "gitlink failure in Context/Show must not write to .git/objects"
    );
    let claim_gl_err = sym_claim("t2.review", "rev_gl").unwrap_err();
    assert_eq!(ctx_gl_err.code, ErrorCode::ExternalGitDrift);
    assert_eq!(show_gl_err.code, ErrorCode::ExternalGitDrift);
    assert_eq!(claim_gl_err.code, ErrorCode::ExternalGitDrift);

    // 7. Pending managed save:none parity: colon in repo path, occupied planned worktree, oversized file.
    let ws_p = Workspace::new();
    let p_dir_name = if cfg!(unix) {
        "ac012:review-probe"
    } else {
        "ac012-review-probe"
    };
    let p_repo = ws_p.root().join(p_dir_name);
    fs::create_dir_all(p_repo.join("src")).unwrap();
    fs::create_dir_all(p_repo.join(".acdd/workflows")).unwrap();
    fs::create_dir_all(p_repo.join("docs/milestones")).unwrap();
    init_git_repo_on_branch(&p_repo, "main");
    fs::write(p_repo.join(".gitignore"), ".acdd/\n.worktrees/\n").unwrap();
    fs::write(p_repo.join("src/a.rs"), "pub fn a() -> i32 { 1 }\n").unwrap();
    fs::write(
        p_repo.join(".acdd/workflows/save-none-managed.yaml"),
        save_none_managed_wf,
    )
    .unwrap();
    let p_spec = "docs/milestones/AC-P1035.md";
    fs::write(
        p_repo.join(p_spec),
        r#"---
id: AC-P1035
title: Pending Managed Parity Matrix
status: planned
---
### task: t1
```yaml
task_ref: t1
scope: [src/a.rs]
```
### task: t2
```yaml
task_ref: t2
scope: [src/a.rs]
```
### task: t3
```yaml
task_ref: t3
scope: [src/blocked.rs]
```
"#,
    )
    .unwrap();
    let _ = git_cmd(&p_repo, &["add", "."]);
    let _ = git_cmd(&p_repo, &["commit", "-m", "seed p1035 baseline"]);

    let mut p_cfg = base_engine_config(&p_repo);
    p_cfg.max_snapshot_file_bytes = Some(4096);
    let p_provider =
        build_domain_providers(&p_repo, &Adapter::default(), None, Vec::new()).unwrap();
    let p_engine = StateEngine::open(p_cfg.clone(), p_provider.clone()).unwrap();
    let p_q_engine = StateQueryEngine::open_read_only(p_cfg, p_provider).unwrap();
    let StateCommandOutput::Start(p_start) = p_engine
        .execute(StateCommand::Start(StartReq {
            spec_path: Some(p_spec.to_owned()),
            run_name: Some(RunName::new("p1035").unwrap()),
            workflow: Some(".acdd/workflows/save-none-managed.yaml".to_owned()),
            worktree: true,
            ..StartReq::default()
        }))
        .unwrap()
    else {
        panic!("expected StartResp");
    };
    let p_rid = p_start.run.run_id.to_string();
    let p_claim = |node: &str, worker: &str| {
        p_engine.execute(StateCommand::Claim(ClaimReq {
            run: Some(p_rid.clone()),
            node: Some(node.to_owned()),
            worker_id: WorkerId::new(worker).unwrap(),
            session_fingerprint: None,
            force: false,
            steal_remote: false,
            worktree: None,
            detail: Default::default(),
        }))
    };
    let p_pass = |node: &str, worker: &str| {
        p_engine
            .execute(StateCommand::Submit(Box::new(SubmitReq {
                run: Some(p_rid.clone()),
                node: node.to_owned(),
                action: SubmitAction::Pass,
                worker_id: WorkerId::new(worker).unwrap(),
                claim_revision: None,
                test_target: None,
                rejection_findings: None,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();
    };

    // 7a. Colon in repo path preserves Context/Show/Claim parity and zero ODB writes.
    let StateCommandOutput::Claim(p_t1_b) = p_claim("t1.build", "b_p1").unwrap() else {
        panic!("expected ClaimResp");
    };
    let p_run_wt = PathBuf::from(&p_t1_b.worktree);
    fs::write(p_run_wt.join("src/a.rs"), "pub fn a() -> i32 { 42 }\n").unwrap();
    git_cmd(&p_run_wt, &["add", "src/a.rs"]);
    git_cmd(&p_run_wt, &["commit", "-m", "update a in colon repo"]);
    p_pass("t1.build", "b_p1");

    let objs_before_p1 = collect_objects(&p_repo);
    let StateQueryOutput::Context(ctx_p1) = p_q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(p_rid.clone()),
            node: Some("t1.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_p1").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap()
    else {
        panic!("expected Context");
    };
    let StateQueryOutput::Show(show_p1) = p_q_engine
        .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
            run: Some(p_rid.clone()),
            node: Some("t1.review".to_owned()),
            ..Default::default()
        }))
        .unwrap()
    else {
        panic!("expected Show");
    };
    let objs_after_p1 = collect_objects(&p_repo);
    assert_eq!(
        objs_before_p1, objs_after_p1,
        "colon-path Context/Show preview must not write to .git/objects"
    );
    let StateCommandOutput::Claim(claim_p1) = p_claim("t1.review", "rev_p1").unwrap() else {
        panic!("expected ClaimResp");
    };
    assert_eq!(ctx_p1.candidate_tree, claim_p1.candidate_tree);
    assert_eq!(
        ctx_p1.context_lenses.get("code.review_signals"),
        claim_p1.context_lenses.get("code.review_signals")
    );
    let show_p1_preview = show_p1
        .context_preview
        .as_ref()
        .expect("show p1 context_preview");
    assert_eq!(
        show_p1_preview["candidate_tree"].as_str(),
        Some(claim_p1.candidate_tree.as_str())
    );
    assert_eq!(
        show_p1_preview["context_lenses"].get("code.review_signals"),
        claim_p1.context_lenses.get("code.review_signals")
    );

    // 7b. Occupied planned managed worktree path fails with ExternalGitDrift across Context/Show/Claim.
    let _ = p_claim("t2.build", "b_p2").unwrap();
    p_pass("t2.build", "b_p2");
    let occupied_wt = p_repo.join(".worktrees").join("p1035-t2");
    fs::create_dir_all(&occupied_wt).unwrap();
    let objs_before_p2 = collect_objects(&p_repo);
    let ctx_p2_err = p_q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(p_rid.clone()),
            node: Some("t2.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_p2").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap_err();
    let show_p2_err = p_q_engine
        .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
            run: Some(p_rid.clone()),
            node: Some("t2.review".to_owned()),
            ..Default::default()
        }))
        .unwrap_err();
    let objs_after_p2 = collect_objects(&p_repo);
    assert_eq!(
        objs_before_p2, objs_after_p2,
        "occupied-worktree Context/Show failure must not write to .git/objects"
    );
    let claim_p2_err = p_claim("t2.review", "rev_p2").unwrap_err();
    assert_eq!(ctx_p2_err.code, ErrorCode::ExternalGitDrift);
    assert_eq!(show_p2_err.code, ErrorCode::ExternalGitDrift);
    assert_eq!(claim_p2_err.code, ErrorCode::ExternalGitDrift);

    // 7c. Committed oversized file in pending_base fails with ExternalGitDrift across Context/Show/Claim.
    let _ = p_claim("t3.build", "b_p3").unwrap();
    fs::write(p_run_wt.join("src/blocked.rs"), "a".repeat(5001)).unwrap();
    git_cmd(&p_run_wt, &["add", "src/blocked.rs"]);
    git_cmd(&p_run_wt, &["commit", "-m", "commit oversized file"]);
    p_pass("t3.build", "b_p3");

    let objs_before_p3 = collect_objects(&p_repo);
    let ctx_p3_err = p_q_engine
        .query(StateQuery::Context(ContextReq {
            run: Some(p_rid.clone()),
            node: Some("t3.review".to_owned()),
            worker_id: Some(WorkerId::new("rev_p3").unwrap()),
            detail: Some(acdd_core::response::Detail::Compact),
        }))
        .unwrap_err();
    let show_p3_err = p_q_engine
        .query(StateQuery::Show(acdd_state::usecases::dto::ShowReq {
            run: Some(p_rid.clone()),
            node: Some("t3.review".to_owned()),
            ..Default::default()
        }))
        .unwrap_err();
    let objs_after_p3 = collect_objects(&p_repo);
    assert_eq!(
        objs_before_p3, objs_after_p3,
        "oversized pending_base Context/Show failure must not write to .git/objects"
    );
    let claim_p3_err = p_claim("t3.review", "rev_p3").unwrap_err();
    assert_eq!(ctx_p3_err.code, ErrorCode::ExternalGitDrift);
    assert_eq!(show_p3_err.code, ErrorCode::ExternalGitDrift);
    assert_eq!(claim_p3_err.code, ErrorCode::ExternalGitDrift);
}
