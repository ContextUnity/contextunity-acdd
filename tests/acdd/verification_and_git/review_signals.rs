use super::super::support::{
    base_engine_config, git_cmd, init_git_repo_on_branch, pass_review_json,
};
use crate::common::Workspace;
use acdd_core::config::Adapter;
use acdd_core::contracts::ids::{GateId, NodeCursor, RunId, RunName, TaskRef, TreeOid, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::{CompositeDomainProvider, DomainContextReq, DomainTaskScope};
use acdd_state::context::{render_claim_prompt_markdown, ClaimResp};
use acdd_state::types::{
    FindingItem, FindingSeverity, RejectionFindings, RejectionKind, SubmitAction,
};
use acdd_state::usecases::dto::{
    ClaimReq, ContextReq, ExtendScopeReq, ShowReq, ShowResp, StartReq, SubmitReq,
};
use acdd_state::usecases::{
    StateCommand, StateCommandOutput, StateEngine, StateEngineConfig, StateQuery, StateQueryEngine,
    StateQueryOutput,
};
use contextunity_acdd::state_bridge::services::build_domain_providers;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const LENS: &str = "code.review_signals";
const IGNORE: &str = ".acdd/\n.worktrees/\n";

pub(super) fn try_claim(
    engine: &StateEngine,
    run: &str,
    node: &str,
    worker: &str,
) -> Result<Box<ClaimResp>, AcddError> {
    engine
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
        .map(|out| match out {
            StateCommandOutput::Claim(resp) => resp,
            _ => panic!("expected ClaimResp"),
        })
}

pub(super) fn claim(engine: &StateEngine, run: &str, node: &str, worker: &str) -> Box<ClaimResp> {
    try_claim(engine, run, node, worker).unwrap()
}

/// Passing `SubmitReq` with every optional field unset; callers override via struct update.
pub(super) fn submit_req(run: &str, node: &str, worker: &str, action: SubmitAction) -> SubmitReq {
    SubmitReq {
        run: Some(run.to_owned()),
        node: node.to_owned(),
        action,
        worker_id: WorkerId::new(worker).unwrap(),
        claim_revision: None,
        test_target: None,
        rejection_findings: None,
        custom_evidence: None,
        verified_invariants: Vec::new(),
        summary: None,
        allow_main: false,
        worktree: None,
    }
}

pub(super) fn submit(
    engine: &StateEngine,
    req: SubmitReq,
) -> Result<StateCommandOutput, AcddError> {
    engine.execute(StateCommand::Submit(Box::new(req)))
}

pub(super) fn findings(
    kind: RejectionKind,
    severity: FindingSeverity,
    path: &str,
    summary: &str,
    message: &str,
    remediation: &str,
) -> RejectionFindings {
    RejectionFindings {
        kind,
        summary: summary.to_owned(),
        blackboard_message_id: None,
        items: vec![FindingItem {
            severity,
            path: Some(path.to_owned()),
            message: message.to_owned(),
            remediation: remediation.to_owned(),
        }],
    }
}

struct Session {
    engine: StateEngine,
    q: StateQueryEngine,
    provider: Arc<CompositeDomainProvider>,
}

impl Session {
    fn open(root: &Path, cfg: StateEngineConfig) -> Self {
        let provider = build_domain_providers(
            root,
            &Adapter::default(),
            &crate::common::lint_of(root, &Adapter::default()),
            None,
            Vec::new(),
        )
        .unwrap();
        Self {
            engine: StateEngine::open(cfg.clone(), provider.clone()).unwrap(),
            q: StateQueryEngine::open_read_only(cfg, provider.clone()).unwrap(),
            provider,
        }
    }

    fn at(root: &Path) -> Self {
        Self::open(root, base_engine_config(root))
    }

    fn start(&self, spec: &str, name: &str, workflow: &str, worktree: bool) -> String {
        let StateCommandOutput::Start(start) = self
            .engine
            .execute(StateCommand::Start(StartReq {
                spec_path: Some(spec.to_owned()),
                run_name: Some(RunName::new(name).unwrap()),
                workflow: Some(format!(".acdd/workflows/{workflow}.yaml")),
                worktree,
                ..StartReq::default()
            }))
            .unwrap()
        else {
            panic!("expected StartResp");
        };
        start.run.run_id.to_string()
    }

    fn claim(&self, run: &str, node: &str, worker: &str) -> Box<ClaimResp> {
        claim(&self.engine, run, node, worker)
    }

    fn try_claim(&self, run: &str, node: &str, worker: &str) -> Result<Box<ClaimResp>, AcddError> {
        try_claim(&self.engine, run, node, worker)
    }

    fn pass(&self, run: &str, node: &str, worker: &str, evidence: Option<Value>) {
        let req = SubmitReq {
            custom_evidence: evidence,
            ..submit_req(run, node, worker, SubmitAction::Pass)
        };
        submit(&self.engine, req).unwrap();
    }

    fn context(&self, run: &str, node: &str, worker: &str) -> Result<Box<ClaimResp>, AcddError> {
        self.q
            .query(StateQuery::Context(ContextReq {
                run: Some(run.to_owned()),
                node: Some(node.to_owned()),
                worker_id: Some(WorkerId::new(worker).unwrap()),
                detail: Some(acdd_core::response::Detail::Compact),
            }))
            .map(|out| match out {
                StateQueryOutput::Context(ctx) => ctx,
                _ => panic!("expected Context"),
            })
    }

    fn show(&self, run: &str, node: &str) -> Result<Box<ShowResp>, AcddError> {
        self.q
            .query(StateQuery::Show(ShowReq {
                run: Some(run.to_owned()),
                node: Some(node.to_owned()),
                ..Default::default()
            }))
            .map(|out| match out {
                StateQueryOutput::Show(show) => show,
                _ => panic!("expected Show"),
            })
    }

    /// Runs Context then Show for `node`, asserting neither writes into `.git/objects`.
    fn preview_without_odb_writes(
        &self,
        root: &Path,
        run: &str,
        node: &str,
        worker: &str,
        msg: &str,
    ) -> (
        Result<Box<ClaimResp>, AcddError>,
        Result<Box<ShowResp>, AcddError>,
    ) {
        let before = collect_objects(root);
        let ctx = self.context(run, node, worker);
        let show = self.show(run, node);
        assert_eq!(before, collect_objects(root), "{msg}");
        (ctx, show)
    }

    /// Context, Show, and Claim of `node` must all fail closed with `ExternalGitDrift`.
    fn assert_review_fails_external_drift(
        &self,
        root: &Path,
        run: &str,
        node: &str,
        worker: &str,
        msg: &str,
    ) {
        let (ctx, show) = self.preview_without_odb_writes(root, run, node, worker, msg);
        let claim = self.try_claim(run, node, worker);
        assert_eq!(ctx.unwrap_err().code, ErrorCode::ExternalGitDrift);
        assert_eq!(show.unwrap_err().code, ErrorCode::ExternalGitDrift);
        assert_eq!(claim.unwrap_err().code, ErrorCode::ExternalGitDrift);
    }
}

fn collect_objects(root: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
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
}

fn has_git_object(repo_root: &Path, oid: &str) -> bool {
    acdd_core::git::git_command(repo_root, &["cat-file", "-e", oid])
        .unwrap()
        .status
        .success()
}

fn blob_oid_readonly(repo_root: &Path, file: &Path) -> String {
    git_cmd(repo_root, &["hash-object", file.to_str().unwrap()])
}

/// Ready-context (`Context`) must equal what the later `Claim` returns.
fn assert_lens_parity(ctx: &ClaimResp, claim: &ClaimResp) {
    assert_eq!(ctx.candidate_tree, claim.candidate_tree);
    assert_eq!(ctx.context_lenses.get(LENS), claim.context_lenses.get(LENS));
}

fn assert_show_preview_matches(show: &ShowResp, claim: &ClaimResp) {
    let preview = show.context_preview.as_ref().expect("show context_preview");
    assert_eq!(
        preview["candidate_tree"].as_str(),
        Some(claim.candidate_tree.as_str())
    );
    assert_eq!(
        preview["context_lenses"].get(LENS),
        claim.context_lenses.get(LENS)
    );
}

fn round_deltas(claim: &ClaimResp) -> &Value {
    &claim.context_lenses[LENS]["round_deltas"]
}

/// One `tasks` swarm workflow: `worktrees`/`build_save` vary, `lens` toggles `code.review_signals`.
fn rs_wf(worktrees: &str, build_save: &str, lens: bool) -> String {
    let context_line = if lens {
        "          context: [code.review_signals]\n"
    } else {
        ""
    };
    format!(
        r#"
version: 2
inherit: base
git: {{ isolation: worktree, worktrees: {worktrees} }}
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
          save: {build_save}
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
}

fn spec_md(id: &str, title: &str, tasks: &[(&str, &str)]) -> String {
    let mut out = format!("---\nid: {id}\ntitle: {title}\nstatus: planned\n---\n");
    for (task_ref, scope) in tasks {
        out.push_str(&format!(
            "### task: {task_ref}\n```yaml\ntask_ref: {task_ref}\nscope: [{scope}]\n```\n"
        ));
    }
    out
}

/// Initializes `root` as a git repo on `main` with the shared ignore file and `files`.
fn seed(root: &Path, files: &[(&str, &str)]) {
    fs::create_dir_all(root).unwrap();
    init_git_repo_on_branch(root, "main");
    for (rel, content) in std::iter::once((".gitignore", IGNORE)).chain(files.iter().copied()) {
        let target = root.join(rel);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, content).unwrap();
    }
}

fn commit_all(root: &Path, msg: &str) {
    git_cmd(root, &["add", "."]);
    git_cmd(root, &["commit", "-m", msg]);
}

const SPEC: &str = "docs/milestones/AC-RS.md";

struct Fx {
    ws: Workspace,
    s: Session,
}

fn rs_fixture() -> Fx {
    let ws = Workspace::new();
    let repo = ws.root();
    seed(
        repo,
        &[
            ("src/a.rs", "pub fn a() -> i32 {\n    1\n}\n"),
            ("src/shared.rs", "pub fn s() -> i32 {\n    0\n}\n"),
            ("src/done.rs", "pub fn d() -> i32 {\n    0\n}\n"),
            ("src/extended.rs", "pub fn ext() -> i32 {\n    0\n}\n"),
            (
                "tests/existing_test.rs",
                "#[test]\nfn check_vals() {\n    let x = 1;\n    assert_eq!(x, 1);\n    let y = 2;\n    assert_eq!(y, 2);\n    let z = 3;\n    assert_eq!(z, 3);\n}\n",
            ),
            (
                "tests/deleted_test.rs",
                "#[test]\nfn gone() {\n    assert_eq!(1, 1);\n}\n",
            ),
            (
                "tests/таб\ttest.rs",
                "#[test]\nfn utf8_tab() {\n    let v = 1;\n    assert_eq!(v, 1);\n    assert_eq!(v + 1, 2);\n}\n",
            ),
            (
                "tests/case[1].rs",
                "#[test]\nfn bracket_case() {\n    assert_eq!(1, 1);\n}\n",
            ),
            (
                "tests/case1.rs",
                "#[test]\nfn plain_case() {\n    assert_eq!(1, 1);\n    assert_eq!(2, 2);\n}\n",
            ),
            ("tests/z1_test.rs", "#[test]\nfn z() {}\n"),
            ("tests/z2_test.rs", "#[test]\nfn z() {}\n"),
            ("tests/z3_test.rs", "#[test]\nfn z() {}\n"),
            ("tests/test_binary.bin", "\0\u{1}\u{2}\u{3}"),
            (".acdd/workflows/review-signals.yaml", &rs_wf("managed", "snapshot", true)),
            (".acdd/workflows/no-lens.yaml", &rs_wf("managed", "snapshot", false)),
            (".acdd/workflows/save-none-build.yaml", &rs_wf("manual", "none", true)),
            (".acdd/workflows/save-none-managed.yaml", &rs_wf("managed", "none", true)),
            (
                SPEC,
                &spec_md(
                    "AC-RS",
                    "Review Signals",
                    &[
                        ("t3", "src/done.rs"),
                        (
                            "t1",
                            "src/a.rs, src/shared.rs, src/done.rs, tests/existing_test.rs, tests/new_test.rs",
                        ),
                        ("t2", "src/shared.rs"),
                    ],
                ),
            ),
        ],
    );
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
    git_cmd(repo, &["config", "diff.noprefix", "true"]);
    commit_all(repo, "seed baseline");
    let s = Session::at(repo);
    Fx { ws, s }
}

#[test]
fn review_signals_lens_is_omitted_when_workflow_does_not_declare_it() {
    let Fx { s, ws: _ws } = rs_fixture();
    let rid = s.start(SPEC, "no-lens", "no-lens", false);
    s.claim(&rid, "t3.build", "b0");
    s.pass(&rid, "t3.build", "b0", None);
    let rev = s.claim(&rid, "t3.review", "r0");
    assert!(
        !rev.context_lenses.contains_key(LENS),
        "workflow without code.review_signals must omit lens"
    );
}

#[test]
fn review_signals_multi_round_deltas_and_provider_edge_cases() {
    let Fx { ws, s } = rs_fixture();
    let repo = ws.root();
    let rid = s.start(SPEC, "with-lens", "review-signals", false);
    let review_ok = Some(pass_review_json(&["claims"], "ok"));

    s.claim(&rid, "t3.build", "b3");
    s.pass(&rid, "t3.build", "b3", None);
    let r3 = s.claim(&rid, "t3.review", "rev3");
    assert!(r3.context_lenses.contains_key(LENS));
    assert!(r3.context_lenses[LENS]
        .get("foreign_scope_writes_hint")
        .is_none());
    s.pass(&rid, "t3.review", "rev3", review_ok);
    s.claim(&rid, "t3.deliver", "rev3");
    s.pass(&rid, "t3.deliver", "rev3", None);

    s.engine
        .execute(StateCommand::ExtendScope(ExtendScopeReq {
            run: Some(rid.clone()),
            node: "t2".to_owned(),
            paths: vec!["src/extended.rs".to_owned()],
            reason: "t2 extended scope".to_owned(),
            worker_id: None,
        }))
        .unwrap();

    let b1 = s.claim(&rid, "t1.build", "b1");
    assert!(!b1.context_lenses.contains_key(LENS));
    let wt = PathBuf::from(&b1.worktree);
    git_cmd(&wt, &["config", "diff.noprefix", "true"]);
    for (rel, content) in [
        (
            "src/a.rs",
            "pub fn a() -> i32 {\n    1\n}\npub fn a1() -> i32 {\n    2\n}\n",
        ),
        (
            "src/shared.rs",
            "pub fn s() -> i32 {\n    0\n}\npub fn s2() -> i32 { 1 }\n",
        ),
        (
            "src/done.rs",
            "pub fn d() -> i32 {\n    0\n}\npub fn d2() -> i32 { 1 }\n",
        ),
        (
            "src/extended.rs",
            "pub fn ext() -> i32 {\n    0\n}\npub fn ext2() -> i32 { 1 }\n",
        ),
        (
            "tests/new_test.rs",
            "#[test]\nfn brand_new() {\n    assert_eq!(1, 1);\n}\n",
        ),
        (
            "tests/existing_test.rs",
            "#[test]\nfn check_vals() {\n    let x = 1;\n    let y = 2;\n    // assert_eq!(y, 2);\n    let z = 3;\n    assert!(z > 0);\n}\n",
        ),
        (
            "tests/таб\ttest.rs",
            "#[test]\nfn utf8_tab() {\n    let v = 1;\n    if false {\n    assert_eq!(v, 1);\n    }\n    debug_assert_eq!(v + 1, 2);\n}\n",
        ),
        (
            "tests/case[1].rs",
            "#[test]\nfn bracket_case() {\n    let keep = 1;\n    assert_eq!(keep, 1);\n}\n",
        ),
        (
            "tests/case1.rs",
            "#[test]\nfn plain_case() {\n    assert_eq!(1, 1);\n}\n",
        ),
    ] {
        fs::write(wt.join(rel), content).unwrap();
    }
    fs::remove_file(wt.join("tests/deleted_test.rs")).unwrap();
    fs::write(wt.join("tests/test_binary.bin"), [0u8, 1, 2, 3, 4]).unwrap();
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
    s.pass(&rid, "t1.build", "b1", None);

    let ctx_ready1 = s.context(&rid, "t1.review", "rev1").unwrap();

    let rev1 = s.claim(&rid, "t1.review", "rev1");
    assert!(rev1.total_bytes <= 24_576, "claim must fit default budget");
    let sig1 = &rev1.context_lenses[LENS];
    assert_eq!(ctx_ready1.candidate_tree, rev1.candidate_tree);
    assert_eq!(ctx_ready1.context_lenses.get(LENS), Some(sig1));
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
    assert!(sig1["foreign_scope_writes_hint"]
        .as_str()
        .is_some_and(|h| h.contains("escalate") && h.contains("extend-scope")));

    let md1 = render_claim_prompt_markdown(&rev1, None);
    assert!(md1.contains(LENS), "{md1}");
    assert!(md1.contains("`src/extended.rs`"), "{md1}");
    assert!(md1.contains("`tests/case[1].rs`"), "{md1}");

    let ctx1 = s.context(&rid, "t1.review", "rev1").unwrap();
    assert_eq!(ctx1.context_lenses.get(LENS), Some(sig1));

    let reject = |rev| SubmitReq {
        claim_revision: Some(rev),
        rejection_findings: Some(findings(
            RejectionKind::defect(),
            FindingSeverity::High,
            "src/a.rs",
            "fix signals",
            "bad",
            "fix",
        )),
        ..submit_req(&rid, "t1.review", "rev1", SubmitAction::Reject)
    };
    submit(&s.engine, reject(rev1.claim_revision)).unwrap();

    // Round 2: identical candidate_tree dedup.
    s.claim(&rid, "t1.build", "b1");
    s.pass(&rid, "t1.build", "b1", None);
    let rev2 = s.claim(&rid, "t1.review", "rev1");
    assert_eq!(round_deltas(&rev2).as_array().unwrap().len(), 1);
    submit(&s.engine, reject(rev2.claim_revision)).unwrap();

    // Round 3: +3 prod LOC and >8 modified tests truncate with omission count.
    s.claim(&rid, "t1.build", "b1");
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
    s.pass(&rid, "t1.build", "b1", None);
    fs::write(
        wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a1() -> i32 {\n    2\n}\npub fn a2() -> i32 {\n    3\npub fn a3() -> i32 { 4 }\n",
    )
    .unwrap();
    let ctx_ready3 = s.context(&rid, "t1.review", "rev1").unwrap();
    let rev3 = s.claim(&rid, "t1.review", "rev1");
    let sig3 = &rev3.context_lenses[LENS];
    assert_eq!(ctx_ready3.candidate_tree, rev3.candidate_tree);
    assert_eq!(ctx_ready3.context_lenses.get(LENS), Some(sig3));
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

    // Direct CodeDomainProvider::provide_context('review_signals') edge cases.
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
        let val = s.provider.provide_context(LENS, &bad_req).unwrap();
        assert_eq!(val["items"], json!([]), "{label}: {val}");
        assert_eq!(val["total"], json!(0), "{label}: {val}");
        assert_eq!(val["truncated"], json!(false), "{label}: {val}");
    }

    let tight = s
        .provider
        .provide_context(
            LENS,
            &DomainContextReq {
                max_bytes: 220,
                ..base_ctx_req.clone()
            },
        )
        .unwrap();
    assert!(
        acdd_core::format::json::estimate_json_bytes(&tight) <= 220,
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

    let exhausted = s
        .provider
        .provide_context(
            LENS,
            &DomainContextReq {
                max_bytes: 16,
                ..base_ctx_req
            },
        )
        .unwrap();
    assert_eq!(exhausted["items"], json!([]), "{exhausted}");
    assert_eq!(exhausted["truncated"], json!(true), "{exhausted}");
}

#[test]
fn review_signals_ready_context_parity_with_save_none_predecessor() {
    let Fx { ws, s } = rs_fixture();
    let repo = ws.root();
    let rid = s.start(SPEC, "save-none-pred", "save-none-build", false);
    s.claim(&rid, "t1.build", "b_sn");
    ws.write(
        "src/a.rs",
        "pub fn a() -> i32 {\n    1\n}\npub fn a_sn() -> i32 { 2 }\n",
    );
    s.pass(&rid, "t1.build", "b_sn", None);
    let unstaged_blob = blob_oid_readonly(repo, &repo.join("src/a.rs"));
    let objs_before = collect_objects(repo);
    assert!(
        !has_git_object(repo, &unstaged_blob),
        "unstaged blob must not exist in .git/objects before Context"
    );
    let ctx_ready = s.context(&rid, "t1.review", "rev_sn").unwrap();
    assert_eq!(
        objs_before,
        collect_objects(repo),
        "StateQuery::Context must not write any files into .git/objects"
    );
    assert!(
        !has_git_object(repo, &unstaged_blob),
        "StateQuery::Context must keep unstaged blob absent from .git/objects"
    );
    let rev = s.claim(&rid, "t1.review", "rev_sn");
    assert!(
        !ctx_ready.candidate_tree.as_str().bytes().all(|b| b == b'0'),
        "ready context after save:none predecessor must resolve nonzero live tree"
    );
    assert_lens_parity(&ctx_ready, &rev);
    assert_eq!(round_deltas(&rev), &json!([{ "round": 1, "net_loc": 1 }]));
}

#[test]
fn review_signals_managed_save_none_ready_context_parity() {
    let Fx { ws, s } = rs_fixture();
    let repo = ws.root();
    let rid = s.start(SPEC, "save-none-managed", "save-none-managed", true);
    let build = s.claim(&rid, "t1.build", "b_mg");
    let run_wt = PathBuf::from(&build.worktree);
    git_cmd(&run_wt, &["config", "diff.noprefix", "true"]);
    fs::write(
        run_wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a_committed() -> i32 { 2 }\n",
    )
    .unwrap();
    git_cmd(&run_wt, &["add", "src/a.rs"]);
    git_cmd(&run_wt, &["commit", "-m", "scoped commit"]);
    fs::write(
        run_wt.join("src/a.rs"),
        "pub fn a() -> i32 {\n    1\n}\npub fn a_committed() -> i32 { 2 }\npub fn a_unstaged() -> i32 { 3 }\n",
    )
    .unwrap();
    s.pass(&rid, "t1.build", "b_mg", None);

    let unstaged_blob = blob_oid_readonly(repo, &run_wt.join("src/a.rs"));
    assert!(
        !has_git_object(repo, &unstaged_blob),
        "unstaged blob must be absent from .git/objects before managed ready Context"
    );
    let (ctx_ready, _show) = s.preview_without_odb_writes(
        repo,
        &rid,
        "t1.review",
        "rev_mg",
        "StateQuery::Context/Show must not write any files into .git/objects",
    );
    assert!(
        !has_git_object(repo, &unstaged_blob),
        "managed ready Context/Show must keep unstaged blob absent from .git/objects"
    );
    let rev = s.claim(&rid, "t1.review", "rev_mg");
    assert_lens_parity(&ctx_ready.unwrap(), &rev);
    assert_eq!(round_deltas(&rev), &json!([{ "round": 1, "net_loc": 0 }]));
}

/// Managed-worktree repo with two tasks: `t1` rewrites `src/a.rs` / `src/link.rs`, `t2` stages a gitlink.
fn sym_fixture() -> (Workspace, Session) {
    let ws = Workspace::new();
    let root = ws.root();
    seed(
        root,
        &[
            ("src/a.rs", "pub fn a() -> i32 { 1 }\n"),
            ("src/b.rs", "pub fn b() -> i32 { 2 }\n"),
            (
                ".acdd/workflows/sym.yaml",
                &rs_wf("managed", "snapshot", true),
            ),
            (
                "docs/milestones/AC-SYM.md",
                &spec_md(
                    "AC-SYM",
                    "Symlink And Gitlink Parity",
                    &[
                        ("t1", "src/a.rs, src/b.rs, src/link.rs"),
                        ("t2", "src/a.rs, src/submod"),
                    ],
                ),
            ),
        ],
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink("a.rs", root.join("src/link.rs")).unwrap();
    commit_all(root, "seed sym baseline");
    let s = Session::at(root);
    (ws, s)
}

fn sym_start(s: &Session) -> String {
    s.start("docs/milestones/AC-SYM.md", "sym-parity", "sym", true)
}

#[cfg(unix)]
#[test]
fn review_signals_symlink_context_show_claim_parity() {
    let (ws, s) = sym_fixture();
    let rid = sym_start(&s);
    let t1_b = s.claim(&rid, "t1.build", "b_sym");
    let t1_wt = PathBuf::from(&t1_b.worktree);
    s.pass(&rid, "t1.build", "b_sym", None);

    fs::remove_file(t1_wt.join("src/link.rs")).unwrap();
    std::os::unix::fs::symlink("b.rs", t1_wt.join("src/link.rs")).unwrap();

    let (ctx_sym, show_sym) = s.preview_without_odb_writes(
        ws.root(),
        &rid,
        "t1.review",
        "rev_sym",
        "symlink Context/Show preview must not write to .git/objects",
    );
    let claim_sym = s.claim(&rid, "t1.review", "rev_sym");
    assert_lens_parity(&ctx_sym.unwrap(), &claim_sym);
    assert_show_preview_matches(&show_sym.unwrap(), &claim_sym);
    assert_eq!(
        round_deltas(&claim_sym),
        &json!([{ "round": 1, "net_loc": 0 }])
    );
}

#[test]
fn review_signals_staged_gitlink_fails_closed_with_external_git_drift() {
    let (ws, s) = sym_fixture();
    let sym_head = git_cmd(ws.root(), &["rev-parse", "HEAD"]);
    let rid = sym_start(&s);
    let t2_b = s.claim(&rid, "t2.build", "b_gitlink");
    let t2_wt = PathBuf::from(&t2_b.worktree);
    s.pass(&rid, "t2.build", "b_gitlink", None);
    git_cmd(
        &t2_wt,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sym_head},src/submod"),
        ],
    );
    s.assert_review_fails_external_drift(
        ws.root(),
        &rid,
        "t2.review",
        "rev_gl",
        "gitlink failure in Context/Show must not write to .git/objects",
    );
}

#[test]
fn review_signals_pending_managed_parity_colon_path_occupied_worktree_and_oversized_file() {
    let ws_p = Workspace::new();
    let dir_name = if cfg!(unix) {
        "ac012:review-probe"
    } else {
        "ac012-review-probe"
    };
    let repo = ws_p.root().join(dir_name);
    let spec = "docs/milestones/AC-P1035.md";
    seed(
        &repo,
        &[
            ("src/a.rs", "pub fn a() -> i32 { 1 }\n"),
            (
                ".acdd/workflows/save-none-managed.yaml",
                &rs_wf("managed", "none", true),
            ),
            (
                spec,
                &spec_md(
                    "AC-P1035",
                    "Pending Managed Parity Matrix",
                    &[
                        ("t1", "src/a.rs"),
                        ("t2", "src/a.rs"),
                        ("t3", "src/blocked.rs"),
                    ],
                ),
            ),
        ],
    );
    commit_all(&repo, "seed p1035 baseline");

    let mut cfg = base_engine_config(&repo);
    cfg.max_snapshot_file_bytes = Some(4096);
    let s = Session::open(&repo, cfg);
    let rid = s.start(spec, "p1035", "save-none-managed", true);

    // Colon in repo path preserves Context/Show/Claim parity and zero ODB writes.
    let t1_b = s.claim(&rid, "t1.build", "b_p1");
    let run_wt = PathBuf::from(&t1_b.worktree);
    fs::write(run_wt.join("src/a.rs"), "pub fn a() -> i32 { 42 }\n").unwrap();
    git_cmd(&run_wt, &["add", "src/a.rs"]);
    git_cmd(&run_wt, &["commit", "-m", "update a in colon repo"]);
    s.pass(&rid, "t1.build", "b_p1", None);
    let (ctx_p1, show_p1) = s.preview_without_odb_writes(
        &repo,
        &rid,
        "t1.review",
        "rev_p1",
        "colon-path Context/Show preview must not write to .git/objects",
    );
    let claim_p1 = s.claim(&rid, "t1.review", "rev_p1");
    assert_lens_parity(&ctx_p1.unwrap(), &claim_p1);
    assert_show_preview_matches(&show_p1.unwrap(), &claim_p1);

    // Occupied planned managed worktree path fails with ExternalGitDrift across Context/Show/Claim.
    s.claim(&rid, "t2.build", "b_p2");
    s.pass(&rid, "t2.build", "b_p2", None);
    fs::create_dir_all(repo.join(".worktrees").join("p1035-t2")).unwrap();
    s.assert_review_fails_external_drift(
        &repo,
        &rid,
        "t2.review",
        "rev_p2",
        "occupied-worktree Context/Show failure must not write to .git/objects",
    );

    // Committed oversized file in pending_base fails with ExternalGitDrift across Context/Show/Claim.
    s.claim(&rid, "t3.build", "b_p3");
    fs::write(run_wt.join("src/blocked.rs"), "a".repeat(5001)).unwrap();
    git_cmd(&run_wt, &["add", "src/blocked.rs"]);
    git_cmd(&run_wt, &["commit", "-m", "commit oversized file"]);
    s.pass(&rid, "t3.build", "b_p3", None);
    s.assert_review_fails_external_drift(
        &repo,
        &rid,
        "t3.review",
        "rev_p3",
        "oversized pending_base Context/Show failure must not write to .git/objects",
    );
}
