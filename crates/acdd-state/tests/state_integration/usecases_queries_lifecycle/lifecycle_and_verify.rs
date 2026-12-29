use super::*;
use std::path::PathBuf;

const LINKED_ACDD_YAML: &str = "state_db: .acdd/foreign.sqlite\nworkflows_dirs: [workflows]\nspecs:\n  custom: {path: work}\nlinked_workspaces:\n  - name: configured\n    path: .worktrees/linked\n";

/// Primary repository plus a linked checkout that owns specs, workflows and an archived producer run.
struct Checkout {
    tmp: tempfile::TempDir,
    primary: PathBuf,
    linked: PathBuf,
    head: String,
    cfg: acdd_state::usecases::StateEngineConfig,
    provider: std::sync::Arc<acdd_core::ports::CompositeDomainProvider>,
    shared: StateEngine,
    backend: acdd_state::store::sqlite::SqliteStateBackend,
    foreign: PathBuf,
    owned_alias: PathBuf,
}

impl Checkout {
    fn new() -> Self {
        let tmp = make_temp_dir("source-checkout");
        let primary = tmp.path().join("primary");
        init_git_repo(&primary, "primary");
        let primary = primary.canonicalize().unwrap();
        let linked = primary.join(".worktrees/linked");
        git_ok(
            &primary,
            &["worktree", "add", "-b", "linked", linked.to_str().unwrap()],
        );
        for (path, body) in [
            (
                "work/AC-001.md",
                "---\nid: AC-001\ntitle: Linked checkout\nstatus: active\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\n```\n",
            ),
            (".acdd/workflows/default.yaml", "version: 2\ninherit: shared\n"),
            (
                "work/AC-003.md",
                "---\nid: AC-003\ntitle: Linked dependency\nstatus: active\ndepends_on: [AC-002]\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\n```\n",
            ),
            (
                "work/AC-010.md",
                "---\nid: AC-010\ntitle: Taskless lineage\nstatus: active\n---\n",
            ),
            (
                "work/archive/AC-002.md",
                "---\nid: AC-002\ntitle: Linked archive\nstatus: completed\n---\n",
            ),
            (
                "workflows/shared.yaml",
                "version: 2\ninherit: none\nsave: none\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          save: commit\n  - id: handoff\n",
            ),
            ("acdd.yaml", LINKED_ACDD_YAML),
            (
                "work/AC-004.md",
                "---\nid: AC-004\ntitle: Alias dependency\nstatus: active\n---\n### task: consume\n```yaml\ntask_ref: consume\ntarget: consume\nscope: [src/]\ndepends_on: [\"alias/producer-case:build\"]\n```\n",
            ),
            (
                "work/AC-005.md",
                "---\nid: AC-005\ntitle: Relative alias\nstatus: active\nrepositories:\n  - name: alias\n    path: ../linked\n---\n### task: consume\n```yaml\ntask_ref: consume\ntarget: consume\nscope: [src/]\ndepends_on: [\"alias/producer-case:build\"]\n```\n",
            ),
            (
                "work/archive/AC-006.md",
                "---\nid: AC-006\ntitle: Archived task\nstatus: completed\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\nstatus: completed\n```\n",
            ),
            (
                "work/archive/AC-PRODUCER.md",
                "---\nid: AC-PRODUCER\ntitle: Archived producer\nstatus: completed\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\nstatus: completed\n```\n",
            ),
            (
                "work/AC-007.md",
                "---\nid: AC-007\ntitle: Archive dependency\nstatus: active\n---\n### task: consume\n```yaml\ntask_ref: consume\ntarget: consume\nscope: [src/]\ndepends_on: [\"AC-006:build\"]\n```\n",
            ),
            (
                "work/AC-008.md",
                "---\nid: AC-008\ntitle: Rebind task\nstatus: active\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\n```\n",
            ),
            (
                "work/AC-009.md",
                "---\nid: AC-009\ntitle: Configured alias\nstatus: active\n---\n### task: consume\n```yaml\ntask_ref: consume\ntarget: consume\nscope: [src/]\ndepends_on: [\"configured/AC-006:build\"]\n```\n",
            ),
        ] {
            let path = linked.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, body).unwrap();
        }
        git_ok(&linked, &["add", "work/archive", "workflows"]);
        git_ok(&linked, &["commit", "-m", "linked inputs"]);
        let head = git_ok(&linked, &["rev-parse", "HEAD"]);
        fs::create_dir_all(primary.join("work")).unwrap();
        fs::write(
            primary.join("work/AC-006.md"),
            "---\nid: AC-006\ntitle: Active substitute\nstatus: active\n---\n### task: build\n```yaml\ntask_ref: build\ntarget: build\nscope: [src/]\n```\n",
        )
        .unwrap();
        fs::create_dir_all(primary.join("workflows")).unwrap();
        fs::write(
            primary.join("workflows/new-parent.yaml"),
            "version: 2\ninherit: none\nprotected_paths: [src/]\n",
        )
        .unwrap();
        git_ok(
            &primary,
            &["add", "workflows/new-parent.yaml", "work/AC-006.md"],
        );
        git_ok(&primary, &["commit", "-m", "primary profile"]);

        let mut cfg = base_config(&primary);
        cfg.linked_workspaces
            .insert("alias".to_owned(), linked.clone());
        let (_, provider) = build_provider_with_mock(&cfg.modules);
        let shared = StateEngine::open(cfg.clone(), provider.clone()).unwrap();
        let mut producer = build_rich_graph(&primary, "producer-id", IsolationMode::InPlace);
        producer.run.worktree = Some(linked.display().to_string());
        producer.run.run_name = RunName::new("producer-case").unwrap();
        producer.run.spec_id = Some(acdd_core::contracts::ids::SpecId::new("AC-PRODUCER").unwrap());
        let mut completed = producer
            .nodes
            .iter()
            .find(|node| node.node_id.as_str() == "task:t1")
            .unwrap()
            .clone();
        completed.node_id = acdd_core::contracts::ids::NodeId::new("task:build").unwrap();
        completed.task_ref = Some(TaskRef::new("build").unwrap());
        completed.status = NodeStatus::Completed;
        producer.nodes.push(completed);
        let producer_tomb = sample_tombstone(
            "producer-id",
            "producer-case",
            Some("AC-PRODUCER"),
            TerminalStatus::Completed,
            Some("work/archive/AC-PRODUCER.md"),
        );
        let backend = backend_for(&cfg);
        backend
            .exec_tx(|tx| {
                tx.insert_run_graph(&producer)?;
                tx.archive_and_prune_run(&empty_preconditions(1), &producer_tomb)
            })
            .unwrap();
        assert!(!primary.join("work/AC-001.md").exists());
        assert!(!primary.join(".acdd/workflows/default.yaml").exists());

        let foreign = tmp.path().join("foreign");
        init_git_repo(&foreign, "foreign");
        let alias = primary.join("alias");
        std::os::unix::fs::symlink(&foreign, &alias).unwrap();
        let owned_alias = primary.join("owned-alias");
        std::os::unix::fs::symlink(&linked, &owned_alias).unwrap();
        Self {
            tmp,
            primary,
            linked,
            head,
            cfg,
            provider,
            shared,
            backend,
            foreign,
            owned_alias,
        }
    }

    fn restore_linked_acdd_yaml(&self) {
        fs::write(self.linked.join("acdd.yaml"), LINKED_ACDD_YAML).unwrap();
    }

    fn case(&self, name: &'static str) -> Case {
        let (p, l) = (&self.primary, &self.linked);
        let worktree = match name {
            "configured" | "explicit" | "unowned" | "foreign" | "subdirectory" | "escape"
            | "owned-symlink" | "trailing-dot" => p.clone(),
            _ => l.clone(),
        };
        let explicit = match name {
            "create" => Some(p.join(".worktrees/custom-destination")),
            "configured" | "explicit" => Some(PathBuf::from(".worktrees/linked")),
            "unowned" => Some(self.tmp.path().to_path_buf()),
            "foreign" => Some(self.foreign.clone()),
            "subdirectory" => Some(l.join("src")),
            "escape" => Some(PathBuf::from("alias")),
            "owned-symlink" => Some(self.owned_alias.clone()),
            "trailing-dot" => Some(self.owned_alias.join(".")),
            _ => None,
        };
        let expected = match name {
            "caller" | "relative" | "archive-task" | "dependencies" | "configured" | "explicit" => {
                Some(l.clone())
            }
            "create" => explicit.clone(),
            "managed" | "alias-case" | "rebind-worktree" | "lineage" => {
                Some(p.join(".worktrees").join(name))
            }
            _ => None,
        };
        Case {
            name,
            worktree,
            explicit,
            expected,
        }
    }
}

/// One start/sync scenario: caller checkout, explicit destination, and expected run worktree.
struct Case {
    name: &'static str,
    worktree: PathBuf,
    explicit: Option<PathBuf>,
    expected: Option<PathBuf>,
}

impl Checkout {
    fn start(
        engine: &StateEngine,
        name: &str,
        case_spec: &str,
        worktree_path: Option<PathBuf>,
    ) -> Result<acdd_state::usecases::dto::StartResp, acdd_core::errors::AcddError> {
        start_run(
            engine,
            StartReq {
                spec_path: Some(case_spec.to_owned()),
                run_name: Some(RunName::new(name).unwrap()),
                worktree_path,
                worktree: matches!(
                    name,
                    "managed"
                        | "alias-case"
                        | "lineage"
                        | "base-missing"
                        | "archive-base"
                        | "rebind-worktree"
                ),
                target_base: matches!(name, "base-missing" | "lineage" | "archive-base")
                    .then(|| "primary".to_owned()),
                ..StartReq::default()
            },
        )
    }

    fn sync_cmd(run: &RunId) -> StateCommand {
        StateCommand::Sync(SyncReq {
            run: Some(run.to_string()),
            rebind_workflow: true,
            rebind_base: false,
        })
    }

    fn assert_producer_dependency(&self, run: &RunId, name: &str) {
        let graph = self.backend.load_run_graph(run).unwrap().unwrap();
        assert_eq!(
            graph.dependencies[0].depends_on_run_id.as_str(),
            "producer-id"
        );
        assert!(graph.dependencies[0].satisfied, "{name}");
    }

    /// Mutates the linked checkout the way each scenario needs before starting.
    fn prepare_case(&self, name: &str, caller: &mut acdd_state::usecases::StateEngineConfig) {
        let linked = &self.linked;
        if name == "relative" {
            caller.linked_workspaces.remove("alias");
            fs::write(
                linked.join("acdd.yaml"),
                "state_db: .acdd/foreign.sqlite\nworkflows_dirs: [workflows]\nspecs:\n  custom: {path: work}\n",
            )
            .unwrap();
        }
        if name == "rebind-worktree" {
            fs::write(
                linked.join("workflows/shared.yaml"),
                "version: 2\ninherit: none\nsave: none\ngit:\n  isolation: in_place\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          save: commit\n  - id: handoff\n",
            )
            .unwrap();
        }
        if name == "lineage" {
            fs::write(
                linked.join(".acdd/workflows/default.yaml"),
                "version: 2\ninherit: new-parent\n",
            )
            .unwrap();
            fs::write(
                linked.join("workflows/new-parent.yaml"),
                "version: 2\ninherit: none\nsave: none\ngates:\n  - id: handoff\n",
            )
            .unwrap();
        }
    }

    /// Runs the named scenarios in order; returns the run kept by the `explicit` scenario.
    fn run_cases(&self, names: &[&'static str]) -> Option<RunId> {
        let mut started_run = None;
        for &name in names {
            if let Some(run) = self.run_case(self.case(name), started_run.as_ref()) {
                started_run = Some(run);
            }
        }
        started_run
    }

    fn run_case(&self, case: Case, started_run: Option<&RunId>) -> Option<RunId> {
        let Case {
            name,
            worktree,
            explicit,
            expected,
        } = case;
        let (primary, linked) = (&self.primary, &self.linked);
        let mut caller = self.cfg.clone();
        caller.worktree = worktree;
        self.prepare_case(name, &mut caller);
        let case_spec = match name {
            "dependencies" | "base-missing" => "work/AC-003.md",
            "alias-case" => "work/AC-004.md",
            "relative" => "work/AC-005.md",
            "archive-task" | "archive-base" => "work/AC-007.md",
            "configured" => "work/AC-009.md",
            "rebind-worktree" => "work/AC-008.md",
            "lineage" => "work/AC-010.md",
            _ => "work/AC-001.md",
        };
        if let Some(expected) = expected {
            let engine = StateEngine::open(caller, self.provider.clone()).unwrap();
            let started = Self::start(&engine, name, case_spec, explicit.clone()).expect(name);
            let ready_nodes = started.ready_nodes.clone();
            let run = started.run;
            assert_eq!(run.collection.as_deref(), Some("custom"));
            assert_eq!(run.profile_id.as_str(), ".acdd/workflows/default.yaml");
            assert_eq!(
                run.target_base.as_deref(),
                Some(if name == "lineage" {
                    "primary"
                } else {
                    "linked"
                })
            );
            let expected_base_commit = if name == "lineage" {
                acdd_core::git::resolve_git_commit(&self.linked, "primary").unwrap()
            } else {
                self.head.clone()
            };
            assert_eq!(
                run.target_base_commit.as_ref().unwrap().as_str(),
                expected_base_commit
            );
            assert_eq!(run.worktree.as_deref(), expected.to_str());
            assert!(
                matches!(self.shared.execute(Self::sync_cmd(&run.run_id)).unwrap(),
                StateCommandOutput::Sync(output) if output.rebound_workflow)
            );
            if name == "explicit" {
                return Some(run.run_id);
            } else if &expected == linked {
                if name == "relative" {
                    self.assert_producer_dependency(&run.run_id, name);
                    self.restore_linked_acdd_yaml();
                }
                if name == "configured" {
                    let graph = self.backend.load_run_graph(&run.run_id).unwrap().unwrap();
                    assert_eq!(graph.dependencies[0].depends_on_ref.as_str(), "build");
                    assert!(graph.dependencies[0].satisfied, "{name}");
                }
                clear_run(&self.shared, run.run_id.as_str());
            } else {
                if name == "rebind-worktree" {
                    assert_eq!(run.isolation, IsolationMode::Worktree);
                    let node = ready_nodes
                        .iter()
                        .find(|cursor| cursor.as_str().ends_with(".build"))
                        .expect("ready task gate")
                        .clone();
                    let claimed = self
                        .shared
                        .execute(StateCommand::Claim(ClaimReq {
                            run: Some(run.run_id.to_string()),
                            node: Some(node),
                            worker_id: WorkerId::new("worker-rebind").unwrap(),
                            session_fingerprint: None,
                            force: false,
                            steal_remote: false,
                            worktree: None,
                            detail: acdd_core::response::Detail::Compact,
                        }))
                        .expect(name);
                    let StateCommandOutput::Claim(claim) = claimed else {
                        panic!("expected claim");
                    };
                    let task_wt = primary.join(".worktrees").join(format!("{name}-build"));
                    assert_eq!(claim.worktree, task_wt.to_str().unwrap());
                    assert!(task_wt.is_dir(), "{name}");
                    fs::write(
                        linked.join("workflows/shared.yaml"),
                        "version: 2\ninherit: none\nsave: none\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n  - id: handoff\n",
                    )
                    .unwrap();
                } else if name == "alias-case" {
                    self.assert_producer_dependency(&run.run_id, name);
                } else {
                    assert_eq!(
                        fs::read(expected.join(case_spec)).unwrap(),
                        fs::read(linked.join(case_spec)).unwrap()
                    );
                }
                let profile = ".acdd/workflows/default.yaml";
                assert_eq!(
                    fs::read(expected.join(profile)).unwrap(),
                    fs::read(linked.join(profile)).unwrap()
                );
            }
            if name == "lineage" {
                assert_eq!(
                    fs::read(expected.join("workflows/new-parent.yaml")).unwrap(),
                    fs::read(linked.join("workflows/new-parent.yaml")).unwrap()
                );
                fs::write(
                    linked.join(".acdd/workflows/default.yaml"),
                    "version: 2\ninherit: shared\n",
                )
                .unwrap();
            }
        } else if name == "base-missing" || name == "archive-base" {
            let engine = StateEngine::open(caller, self.provider.clone()).unwrap();
            assert!(
                Self::start(&engine, name, case_spec, None).is_err(),
                "{name}"
            );
            assert!(!primary.join(".worktrees").join(name).exists(), "{name}");
            assert!(
                git_ok(primary, &["branch", "--list", &format!("run/{name}")]).is_empty(),
                "{name}"
            );
        } else {
            self.assert_unowned_rejected(caller, name, case_spec, explicit.unwrap(), started_run);
        }
        None
    }

    fn assert_unowned_rejected(
        &self,
        mut caller: acdd_state::usecases::StateEngineConfig,
        name: &str,
        case_spec: &str,
        path: PathBuf,
        started_run: Option<&RunId>,
    ) {
        assert_eq!(
            Self::start(&self.shared, name, case_spec, Some(path.clone()))
                .unwrap_err()
                .code,
            ErrorCode::ExternalGitDrift,
            "{name}"
        );
        caller.worktree = self.primary.join(path);
        let engine = StateEngine::open(caller.clone(), self.provider.clone()).unwrap();
        assert_eq!(
            Self::start(&engine, name, case_spec, None)
                .unwrap_err()
                .code,
            ErrorCode::ExternalGitDrift,
            "{name}"
        );
        let run = started_run.unwrap();
        assert_eq!(
            engine.execute(Self::sync_cmd(run)).unwrap_err().code,
            ErrorCode::ExternalGitDrift,
            "{name}"
        );

        let mut graph = self.backend.load_run_graph(run).unwrap().unwrap();
        graph.run.run_id = RunId::new(format!("invalid-{name}")).unwrap();
        graph.run.run_name = RunName::new(format!("invalid-{name}")).unwrap();
        graph.run.worktree = Some(caller.worktree.display().to_string());
        graph.nodes.clear();
        self.backend
            .exec_tx(|tx| tx.insert_run_graph(&graph))
            .unwrap();
        assert_eq!(
            self.shared
                .execute(Self::sync_cmd(&graph.run.run_id))
                .unwrap_err()
                .code,
            ErrorCode::ExternalGitDrift,
            "{name}"
        );
        assert_eq!(
            self.backend
                .load_run_graph(&graph.run.run_id)
                .unwrap()
                .unwrap()
                .run
                .generation,
            graph.run.generation
        );
    }

    fn assert_state_db_confined(&self) {
        assert!(self.primary.join(".acdd/state.sqlite").is_file());
        assert!(!self.linked.join(".acdd/state.sqlite").exists());
    }
}

#[test]
fn seam_start_in_linked_checkout_resolves_specs_and_dependencies() {
    let fx = Checkout::new();
    fx.run_cases(&[
        "caller",
        "relative",
        "archive-task",
        "configured",
        "dependencies",
    ]);
    fx.assert_state_db_confined();
}

#[test]
fn seam_start_creates_owned_worktree_checkouts_and_rebinds_workflow() {
    let fx = Checkout::new();
    fx.run_cases(&[
        "create",
        "managed",
        "alias-case",
        "rebind-worktree",
        "lineage",
    ]);
    fx.assert_state_db_confined();
}

#[test]
fn seam_start_rejects_unresolvable_target_base_without_side_effects() {
    let fx = Checkout::new();
    fx.run_cases(&["archive-base", "base-missing"]);
}

#[test]
fn seam_start_and_sync_reject_unowned_checkout_destinations() {
    let fx = Checkout::new();
    fx.run_cases(&[
        "explicit",
        "unowned",
        "foreign",
        "subdirectory",
        "escape",
        "owned-symlink",
        "trailing-dot",
    ]);
    fx.assert_state_db_confined();
}

#[test]
fn seam_start_with_relative_cwd_inherits_linked_target_base() {
    if let (Some(primary), Some(linked), Some(head)) = (
        std::env::var_os("ACDD_TEST_RELATIVE_CWD_PRIMARY"),
        std::env::var_os("ACDD_TEST_RELATIVE_CWD_LINKED"),
        std::env::var_os("ACDD_TEST_RELATIVE_CWD_HEAD"),
    ) {
        let (primary, linked, head) = (
            PathBuf::from(primary),
            PathBuf::from(linked),
            head.to_string_lossy().into_owned(),
        );
        let mut caller = base_config(&primary);
        caller.worktree = linked.clone();
        let (_, provider) = build_provider_with_mock(&caller.modules);
        let engine = StateEngine::open(caller, provider).unwrap();
        let run = start_run(
            &engine,
            StartReq {
                spec_path: Some("work/AC-005.md".to_owned()),
                run_name: Some(RunName::new("relative-cwd").unwrap()),
                ..StartReq::default()
            },
        )
        .expect("relative-cwd")
        .run;
        assert_eq!(run.collection.as_deref(), Some("custom"));
        assert_eq!(run.profile_id.as_str(), ".acdd/workflows/default.yaml");
        assert_eq!(run.target_base.as_deref(), Some("linked"));
        assert_eq!(run.target_base_commit.as_ref().unwrap().as_str(), head);
        assert_eq!(run.worktree.as_deref(), linked.to_str());
        fs::write(primary.join("relative-cwd.run_id"), run.run_id.as_str()).unwrap();
        return;
    }

    let fx = Checkout::new();
    let (primary, linked) = (&fx.primary, &fx.linked);
    fs::write(
        linked.join("acdd.yaml"),
        "state_db: .acdd/foreign.sqlite\nworkflows_dirs: [workflows]\nspecs:\n  custom: {path: work}\n",
    )
    .unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .current_dir(linked)
        .env("ACDD_TEST_RELATIVE_CWD_PRIMARY", primary)
        .env("ACDD_TEST_RELATIVE_CWD_LINKED", linked)
        .env("ACDD_TEST_RELATIVE_CWD_HEAD", &fx.head)
        .args([
            "--exact",
            "state_integration::usecases_queries_lifecycle::lifecycle_and_verify::seam_start_with_relative_cwd_inherits_linked_target_base",
            "--nocapture",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "isolated relative-cwd child failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run_id_raw = fs::read_to_string(primary.join("relative-cwd.run_id")).unwrap();
    let run_id = RunId::new(run_id_raw.trim()).unwrap();
    fx.assert_producer_dependency(&run_id, "relative-cwd");
    assert!(matches!(
        fx.shared.execute(Checkout::sync_cmd(&run_id)).unwrap(),
        StateCommandOutput::Sync(output) if output.rebound_workflow
    ));
    clear_run(&fx.shared, run_id.as_str());
    fx.restore_linked_acdd_yaml();
    fx.assert_state_db_confined();
}

#[test]
fn seam_in_memory_lifecycle_subtask_blackboard_extend_scope_reopen_sync_clear() {
    let tmp = make_temp_dir("lifecycle");
    let cfg = base_config(tmp.path());
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let harness = RunHarness::in_memory().unwrap();
    let mut graph = build_rich_graph(tmp.path(), "run-life-001", IsolationMode::Worktree);

    if let Some(n) = graph
        .nodes
        .iter_mut()
        .find(|n| n.node_id.as_str() == "task:t2:build")
    {
        n.status = NodeStatus::InProgress;
        n.claim_revision = 1;
        n.worker_id = Some(WorkerId::new("worker-b").unwrap());
    }
    if let Some(n) = graph
        .nodes
        .iter_mut()
        .find(|n| n.node_id.as_str() == "task:t2")
    {
        n.status = NodeStatus::InProgress;
    }
    graph.claims.push(GateClaimRecord {
        claim_id: None,
        run_id: RunId::new("run-life-001").unwrap(),
        node_id: acdd_core::contracts::ids::NodeId::new("task:t2:build").unwrap(),
        claim_revision: 1,
        worker_id: WorkerId::new("worker-b").unwrap(),
        session_fingerprint: Some("host:1:1".to_owned()),
        worktree: tmp.path().display().to_string(),
        span_id: "0123456789abcdef".parse().expect("valid span id"),
        claim_tree: TreeOid::new("fedcba9876543210fedcba9876543210fedcba98").unwrap(),
        claimed_at: "2026-11-17T10:01:00.000Z".to_owned(),
        ended_at: None,
        outcome: ClaimOutcome::Active,
    });
    harness.seed_run(&graph).unwrap();

    assert_eq!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Subtask(SubtaskReq {
                    run: Some("run-life-001".to_owned()),
                    task_ref: TaskRef::new("t1").unwrap(),
                    subtask_ref: SubtaskRef::new("s1").unwrap(),
                    status: SubtaskStatus::Completed,
                    evidence: Some("   ".to_owned()),
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::WorkflowSchemaInvalid
    );
    assert!(matches!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Subtask(SubtaskReq {
                    run: Some("run-life-001".to_owned()),
                    task_ref: TaskRef::new("t1").unwrap(),
                    subtask_ref: SubtaskRef::new("s1").unwrap(),
                    status: SubtaskStatus::Completed,
                    evidence: Some("implemented in crates/a/src/lib.rs".to_owned()),
                })
            )
            .unwrap(),
        StateCommandOutput::Subtask(_)
    ));

    let bb_post_out = harness
        .execute(
            &cfg,
            &provider,
            StateCommand::BlackboardPost(BlackboardPostReq {
                run: Some("run-life-001".to_owned()),
                node: Some("t1.build".to_owned()),
                recipient_node: None,
                subtask_ref: None,
                gate: Some("build".to_owned()),
                author: "worker-a".to_owned(),
                topic: BlackboardTopic::Notes,
                payload: "shared note context".to_owned(),
            }),
        )
        .unwrap();
    assert_eq!(
        bb_post_out.into_untagged_json().unwrap()["entry"]["payload"],
        "shared note context"
    );

    for (author, payload, expected_field) in
        [(" ", "non-empty", "author"), ("worker-a", " ", "payload")]
    {
        let err = harness
            .execute(
                &cfg,
                &provider,
                StateCommand::BlackboardPost(BlackboardPostReq {
                    run: Some("run-life-001".to_owned()),
                    node: None,
                    recipient_node: None,
                    subtask_ref: None,
                    gate: None,
                    author: author.to_owned(),
                    topic: BlackboardTopic::Notes,
                    payload: payload.to_owned(),
                }),
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
        assert!(err.message.contains(expected_field));
    }
    let bb_query_out = queries::execute_query(
        &cfg,
        &harness,
        &provider,
        StateQuery::BlackboardRead(BlackboardReadReq {
            run: Some("run-life-001".to_owned()),
            topic: Some(BlackboardTopic::Notes),
            ..BlackboardReadReq::default()
        }),
    )
    .unwrap();
    assert_eq!(
        bb_query_out.clone().into_untagged_json().unwrap()["total"],
        1
    );
    match bb_query_out {
        StateQueryOutput::BlackboardRead(bb) => {
            assert_eq!(bb.items[0].payload, "shared note context")
        }
        other => panic!("unexpected BlackboardRead output: {other:?}"),
    }

    assert_eq!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::ExtendScope(ExtendScopeReq {
                    run: Some("run-life-001".to_owned()),
                    node: "t1".to_owned(),
                    paths: vec!["crates/b/src/main.rs".to_owned()],
                    reason: "needs sibling crate".to_owned(),
                    worker_id: None,
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::TaskScopeConflict
    );
    match harness
        .execute(
            &cfg,
            &provider,
            StateCommand::ExtendScope(ExtendScopeReq {
                run: Some("run-life-001".to_owned()),
                node: "t1".to_owned(),
                paths: vec!["crates/c/**".to_owned()],
                reason: "shared test helper".to_owned(),
                worker_id: None,
            }),
        )
        .unwrap()
    {
        StateCommandOutput::ExtendScope(e) => {
            assert_eq!(e.contract_revision, 2);
            assert!(e.admitted_scope.contains(&"crates/c/**".to_owned()));
        }
        other => panic!("unexpected ExtendScope output: {other:?}"),
    }

    // Spec `owners` confine extend_scope; an unreadable non-ephemeral run spec fails closed.
    let spec_file = tmp.path().join(graph.run.spec_path.as_deref().unwrap());
    let original_spec = fs::read_to_string(&spec_file).unwrap();
    let owned_spec = original_spec.replacen("---\n", "---\nowners: [crates/c]\n", 1);
    for (spec_body, path, expected) in [
        (Some(&owned_spec), "crates/c/extra.rs", None),
        (
            Some(&owned_spec),
            "crates/d/**",
            Some(ErrorCode::OutOfScopeChanges),
        ),
        (
            None,
            "crates/c/other.rs",
            Some(ErrorCode::SpecSchemaInvalid),
        ),
    ] {
        match spec_body {
            Some(body) => fs::write(&spec_file, body).unwrap(),
            None => fs::remove_file(&spec_file).unwrap(),
        }
        let outcome = harness.execute(
            &cfg,
            &provider,
            StateCommand::ExtendScope(ExtendScopeReq {
                run: Some("run-life-001".to_owned()),
                node: "t1".to_owned(),
                paths: vec![path.to_owned()],
                reason: "owners confinement".to_owned(),
                worker_id: None,
            }),
        );
        assert_eq!(outcome.err().map(|e| e.code), expected, "path {path}");
    }
    fs::write(&spec_file, &original_spec).unwrap();

    let snap = harness
        .load_run_graph(&RunId::new("run-life-001").unwrap())
        .unwrap()
        .unwrap();
    harness
        .exec_tx(|tx| {
            let t1_n = snap
                .nodes
                .iter()
                .find(|n| n.node_id.as_str() == "task:t1")
                .unwrap();
            let t1_b = snap
                .nodes
                .iter()
                .find(|n| n.node_id.as_str() == "task:t1:build")
                .unwrap();
            let tree = TreeOid::new("fedcba9876543210fedcba9876543210fedcba98").unwrap();
            let mut p1 = NodeStatusPatch::status_only("task:t1", NodeStatus::Completed);
            p1.accepted_tree = acdd_state::types::PatchField::Set(tree.clone());
            let mut p2 = NodeStatusPatch::status_only("task:t1:build", NodeStatus::Completed);
            p2.accepted_tree = acdd_state::types::PatchField::Set(tree);
            tx.apply_transition_plan(
                &snap.run.run_id,
                &TransitionPlan {
                    preconditions: StoragePreconditions {
                        expected_run_generation: snap.run.generation,
                        expected_node_versions: vec![
                            NodeVersionExpectation {
                                node_id: t1_n.node_id.clone(),
                                expected_version: t1_n.node_version,
                            },
                            NodeVersionExpectation {
                                node_id: t1_b.node_id.clone(),
                                expected_version: t1_b.node_version,
                            },
                        ],
                        expected_claim_revision: None,
                        expected_contract_revision: None,
                        expected_worker_id: None,
                        required_predecessor_trees: Vec::new(),
                    },
                    bump_run_generation: true,
                    new_run_status: None,
                    new_root_cycle_count: None,
                    completed_at: None,
                    node_patches: vec![p1, p2],
                    dependency_patches: Vec::new(),
                    claim_patches: Vec::new(),
                    new_artifacts: Vec::new(),
                    new_blackboard: Vec::new(),
                    blackboard_patches: Vec::new(),
                    new_subtasks: Vec::new(),
                },
            )
        })
        .unwrap();

    assert_eq!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Reopen(ReopenReq {
                    run: Some("run-life-001".to_owned()),
                    node: "t1.build".to_owned(),
                    cascade: false,
                    reason: Some("fix".to_owned()),
                })
            )
            .unwrap_err()
            .code,
        ErrorCode::DependentTaskCompleted
    );
    assert!(matches!(
        harness
            .execute(
                &cfg,
                &provider,
                StateCommand::Reopen(ReopenReq {
                    run: Some("run-life-001".to_owned()),
                    node: "t1.build".to_owned(),
                    cascade: true,
                    reason: Some("cascade".to_owned()),
                })
            )
            .unwrap(),
        StateCommandOutput::Reopen(_)
    ));

    fs::write(tmp.path().join("docs/milestones/AC-001-sample.md"), "---\nid: AC-001\ntitle: Sample Updated\nstatus: active\n---\n### task: t1\n```yaml\ntask_ref: t1\nscope: [crates/a/**]\nacceptance_criteria:\n  - One\n```\n### task: t2\n```yaml\ntask_ref: t2\nscope: [crates/b/**]\ndepends_on: [t1]\nacceptance_criteria:\n  - Two\n```\n### task: t3\n```yaml\ntask_ref: t3\nscope: [crates/d/**]\nacceptance_criteria:\n  - Three\n```\n").unwrap();
    match harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Sync(SyncReq {
                run: Some("run-life-001".to_owned()),
                rebind_workflow: false,
                rebind_base: false,
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Sync(s) => assert!(s.added_nodes >= 2),
        other => panic!("unexpected Sync output: {other:?}"),
    }
    let mut done_graph = harness
        .load_run_graph(&RunId::new("run-life-001").unwrap())
        .unwrap()
        .unwrap();
    let done_id = RunId::new("run-life-done").unwrap();
    done_graph.run.run_id = done_id.clone();
    done_graph.run.run_name = RunName::new("done-run").unwrap();
    done_graph.run.spec_id = Some(acdd_core::contracts::ids::SpecId::new("AC-DONE").unwrap());
    done_graph.run.worktree = None;
    done_graph.run.branch = None;
    for node in &mut done_graph.nodes {
        node.run_id = done_id.clone();
    }
    done_graph.dependencies.clear();
    done_graph.subtasks.clear();
    done_graph.claims.clear();
    done_graph.traces.clear();
    done_graph.artifacts.clear();

    match harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Clear(ClearReq {
                run: Some("run-life-001".to_owned()),
                reason: Some("cancelled".to_owned()),
                force: true,
                purge: false,
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Clear(c) => {
            assert_eq!(c.tombstone.terminal_status, TerminalStatus::Cleared);
            assert!(harness
                .load_run_graph(&RunId::new("run-life-001").unwrap())
                .unwrap()
                .is_none());
        }
        other => panic!("unexpected Clear output: {other:?}"),
    }

    // Purging a cleared tombstone removes only terminal_status='cleared' while rejecting non-cleared or missing selectors.
    let err_missing = harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Clear(ClearReq {
                run: Some("does-not-exist".to_owned()),
                purge: true,
                ..ClearReq::default()
            }),
        )
        .unwrap_err();
    assert_eq!(err_missing.code, ErrorCode::RunSelectorAmbiguous);

    let done_tomb = sample_tombstone(
        "run-life-done",
        "done-run",
        Some("AC-DONE"),
        TerminalStatus::Completed,
        None,
    );
    harness
        .exec_tx(|tx| {
            tx.insert_run_graph(&done_graph)?;
            tx.archive_and_prune_run(&empty_preconditions(done_graph.run.generation), &done_tomb)
        })
        .unwrap();
    let err_completed = harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Clear(ClearReq {
                run: Some("run-life-done".to_owned()),
                purge: true,
                ..ClearReq::default()
            }),
        )
        .unwrap_err();
    assert_eq!(err_completed.code, ErrorCode::BackendConflict);

    match harness
        .execute(
            &cfg,
            &provider,
            StateCommand::Clear(ClearReq {
                run: Some("run-life-001".to_owned()),
                purge: true,
                ..ClearReq::default()
            }),
        )
        .unwrap()
    {
        StateCommandOutput::Clear(c) => {
            assert_eq!(c.tombstone.run_id.as_str(), "run-life-001");
            assert_eq!(c.cleaned_items, vec!["tombstone:run-life-001".to_owned()]);
            assert!(harness
                .load_tombstone(&RunId::new("run-life-001").unwrap())
                .unwrap()
                .is_none());
            assert!(harness.load_tombstone(&done_id).unwrap().is_some());
        }
        other => panic!("unexpected purge Clear output: {other:?}"),
    }
}

#[test]
fn seam_mechanical_verify_failure_routing_matrix() {
    use acdd_core::ports::CompositeDomainProvider;
    use acdd_state::types::{FindingItem, FindingSeverity, RejectionFindings, SubmitAction};
    use acdd_state::usecases::dto::{RunReq, SubmitReq, VerifyReq};

    let tmp = make_temp_dir("mechanical-verify");
    let root = tmp.path();
    init_git_repo(root, "main");
    let cfg = base_config(root);
    let provider = CompositeDomainProvider::default();
    let profile = write_profile(
        root,
        "mechanical-verify.yaml",
        r#"version: 2
inherit: base
agents:
  builder: { mode: subagent }
commands:
  check: { command: "test -f .acdd/verify-ready" }
gates:
  - id: run_tests
    proof: command
    command: check
    pass: handoff
    fail: polish
  - id: polish
    proof: none
    agent: builder
    pass: run_tests
  - id: handoff
    proof: none
"#,
    );
    let seed = RunHarness::in_memory().unwrap();
    let StateCommandOutput::Start(started) = seed
        .execute(
            &cfg,
            &provider,
            StateCommand::Start(StartReq {
                goal: Some("Verify the repository".to_owned()),
                workflow: Some(profile),
                in_place: true,
                ..StartReq::default()
            }),
        )
        .unwrap()
    else {
        panic!("expected Start output");
    };
    let run_id = &started.run.run_id;
    let baseline = seed.load_run_graph(run_id).unwrap().unwrap();

    for (case, action) in [
        ("automated", None),
        ("interactive reject", Some(SubmitAction::Reject)),
        ("interactive retry", Some(SubmitAction::Pass)),
    ] {
        let harness = RunHarness::in_memory().unwrap();
        harness.seed_run(&baseline).unwrap();
        let execute = |cmd| harness.execute(&cfg, &provider, cmd);
        let worker = WorkerId::new("operator").unwrap();
        let run = Some(run_id.to_string());
        let node = "run_tests".to_owned();
        let revision = if action.is_some() {
            let StateCommandOutput::Claim(claim) = execute(StateCommand::Claim(ClaimReq {
                run: run.clone(),
                node: Some(node.clone()),
                worker_id: worker.clone(),
                session_fingerprint: None,
                force: false,
                steal_remote: false,
                worktree: None,
                detail: acdd_core::response::Detail::Compact,
            }))
            .unwrap() else {
                panic!("expected Claim output");
            };
            Some(claim.claim_revision)
        } else {
            None
        };
        let verify = VerifyReq {
            run: run.clone(),
            node: node.clone(),
            worker_id: Some(worker.clone()),
            test_target: None,
            claim_revision: revision,
            worktree: None,
        };
        let (command, expected_error) = if action.is_some() {
            (
                StateCommand::Verify(verify.clone()),
                ErrorCode::GateVerificationFailed,
            )
        } else {
            // The runner reaches polish, where a subagent role without a runner stops it before claiming.
            (
                StateCommand::Run(RunReq {
                    run: run.clone(),
                    ..RunReq::default()
                }),
                ErrorCode::WorkflowRunnerRequired,
            )
        };
        assert_eq!(execute(command).unwrap_err().code, expected_error, "{case}");
        let failed = harness.load_run_graph(run_id).unwrap().unwrap();
        let trace = harness
            .latest_trace(run_id, "root:run_tests", revision.unwrap_or(1))
            .unwrap()
            .unwrap();
        assert_eq!(
            (trace.status, trace.exit_code),
            (TraceStatus::Failed, Some(1)),
            "{case}"
        );
        assert_eq!(
            trace.claim_revision, failed.nodes[0].claim_revision,
            "{case}"
        );

        if let Some(action) = action {
            assert_eq!(failed.nodes[0].status, NodeStatus::InProgress, "{case}");
            assert_eq!(Some(failed.nodes[0].claim_revision), revision, "{case}");
            assert_eq!(failed.run.root_cycle_count, 0, "{case}");
            assert_eq!(failed.nodes[1].status, NodeStatus::Pending, "{case}");

            let rejection_findings = if action == SubmitAction::Reject {
                Some(RejectionFindings {
                    kind: Default::default(),
                    summary: "Repository check failed".to_owned(),
                    blackboard_message_id: None,
                    items: vec![FindingItem {
                        severity: FindingSeverity::High,
                        path: None,
                        message: "Repository is unready".to_owned(),
                        remediation: "Prepare the repository".to_owned(),
                    }],
                })
            } else {
                fs::write(root.join(".acdd/verify-ready"), "").unwrap();
                let StateCommandOutput::Verify(retry) =
                    execute(StateCommand::Verify(verify)).unwrap()
                else {
                    panic!("expected Verify output");
                };
                assert!(retry.passed);
                assert_eq!(retry.trace_status, TraceStatus::Passed);
                assert_eq!(Some(retry.claim_revision), revision);
                None
            };
            execute(StateCommand::Submit(Box::new(SubmitReq {
                run,
                node,
                action,
                worker_id: worker,
                claim_revision: revision,
                test_target: None,
                rejection_findings,
                custom_evidence: None,
                verified_invariants: Vec::new(),
                summary: None,
                allow_main: false,
                worktree: None,
            })))
            .unwrap();
        }

        let final_graph = harness.load_run_graph(run_id).unwrap().unwrap();
        let (run_tests, polish, cycles) = if action == Some(SubmitAction::Pass) {
            (NodeStatus::Completed, NodeStatus::Pending, 0)
        } else {
            (NodeStatus::Pending, NodeStatus::Ready, 1)
        };
        assert_eq!(final_graph.nodes[0].status, run_tests, "{case}");
        assert_eq!(final_graph.nodes[1].status, polish, "{case}");
        assert_eq!(final_graph.run.root_cycle_count, cycles, "{case}");
    }
}

#[test]
fn root_gate_lint_diff_changed_paths_matches_target_base_commit() {
    use acdd_core::contracts::ids::{CommitOid, TaskRef};
    use acdd_core::path_policy::WorkspacePathPolicy;
    use acdd_state::git_ops::snapshot::diff_scope_changed_paths;
    use acdd_state::harness::RunHarness;
    use acdd_state::types::IsolationMode;
    use acdd_state::usecases::submit::lint_diff_changed_paths;

    let tmp = make_temp_dir("lint-diff-target-base");
    let root = tmp.path();
    init_git_repo(root, "main");
    let base_oid = CommitOid::new(git_ok(root, &["rev-parse", "HEAD"])).unwrap();

    // Advance HEAD with a committed change; the worktree itself stays clean.
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/moved.rs"), "fn moved() {}\n").unwrap();
    git_ok(root, &["add", "src/moved.rs"]);
    git_ok(root, &["commit", "-m", "advance ahead of target_base"]);
    let head_oid = CommitOid::new(git_ok(root, &["rev-parse", "HEAD"])).unwrap();

    let root_str = root.to_str().unwrap();
    let mut graph =
        RunHarness::build_sample_graph("r-lint", "lint", root_str, Some(root_str), &["t1"])
            .unwrap();
    graph.run.target_base_commit = Some(base_oid);
    let policy = WorkspacePathPolicy::default();

    // Root gate with clean HEAD ahead of target_base:
    // - scope diff against node.baseline_commit (HEAD) is empty.
    // - lint diff against target_base_commit includes src/moved.rs.
    let mut root_node = graph.nodes[0].clone();
    root_node.task_ref = None;
    root_node.isolation = IsolationMode::Worktree;
    root_node.baseline_commit = Some(head_oid.clone());
    root_node.claim_tree = None;
    let scope_paths = diff_scope_changed_paths(
        root,
        root_node.isolation,
        root_node.baseline_commit.as_ref(),
        root_node.claim_tree.as_ref(),
        &policy,
    )
    .unwrap();
    assert!(
        scope_paths.is_empty(),
        "clean worktree scope diff must stay empty: {scope_paths:?}"
    );
    let root_lint_paths = lint_diff_changed_paths(&graph, &root_node, root, &policy).unwrap();
    assert_eq!(root_lint_paths, vec!["src/moved.rs".to_owned()]);

    // Task gate still diffs against node.baseline_commit (HEAD), not target_base_commit.
    let mut task_node = root_node;
    task_node.task_ref = Some(TaskRef::new("t1").unwrap());
    let task_lint_paths = lint_diff_changed_paths(&graph, &task_node, root, &policy).unwrap();
    assert!(
        task_lint_paths.is_empty(),
        "task gate lint diff must stay bound to node.baseline_commit: {task_lint_paths:?}"
    );
}
