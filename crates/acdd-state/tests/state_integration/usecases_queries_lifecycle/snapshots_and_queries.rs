use super::*;

#[cfg(unix)]
mod snapshots {
    use super::*;
    use acdd_state::context::ClaimResp;
    use acdd_state::usecases::{SnapshotAction, SnapshotAction::*, SnapshotReq};
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::path::{Path, PathBuf};

    const SNAPSHOT_SPEC: &str = "docs/milestones/AC-SNAPSHOT.md";

    fn snap_req(
        rid: &RunId,
        action: SnapshotAction,
        task_ref: Option<&str>,
        all: bool,
        revision: Option<u32>,
    ) -> SnapshotReq {
        SnapshotReq {
            run: Some(rid.to_string()),
            action,
            task_ref: task_ref.map(|t| TaskRef::new(t).unwrap()),
            all,
            revision,
            name: None,
            worktree: None,
            older_than: None,
        }
    }

    fn snapshot_on(
        engine: &StateEngine,
        rid: &RunId,
        action: SnapshotAction,
        task_ref: Option<&str>,
    ) -> Result<StateCommandOutput, acdd_core::errors::AcddError> {
        engine.execute(StateCommand::Snapshot(snap_req(
            rid, action, task_ref, false, None,
        )))
    }

    fn snapshot_refs(out: StateCommandOutput) -> Vec<String> {
        let StateCommandOutput::Snapshot(out) = out else {
            panic!("expected snapshot output")
        };
        out.refs
    }

    /// Git repository with a manual-worktree checkpoint workflow and a two-task spec.
    struct SnapFx {
        _tmp: tempfile::TempDir,
        repo: PathBuf,
        head: acdd_core::contracts::ids::CommitOid,
        task: PathBuf,
        profile: String,
        cfg: acdd_state::usecases::StateEngineConfig,
        provider: std::sync::Arc<acdd_core::ports::CompositeDomainProvider>,
        engine: StateEngine,
    }

    impl SnapFx {
        fn new() -> Self {
            let tmp = make_temp_dir("snapshots");
            let repo = tmp.path().to_path_buf();
            let head = init_git_repo(&repo, "main");
            let task = repo.join(".worktrees/checkpoint");
            git_ok(
                &repo,
                &["worktree", "add", "--detach", task.to_str().unwrap()],
            );
            let profile = write_profile(
                &repo,
                "checkpoints.yaml",
                r#"
version: 2
inherit: none
git: { isolation: worktree, worktrees: manual }
gates:
  - id: tasks
    swarm:
      over: spec.tasks
      gates:
        - id: checkpoint
          proof: none
          save: snapshot
          pass: deliver
        - id: deliver
          proof: none
          need: [checkpoint]
          save: none
  - id: handoff
    proof: none
    save:
      handoff: { commit_scope: false, prune: true }
"#,
            );
            fs::create_dir_all(repo.join("docs/milestones")).unwrap();
            fs::write(
                repo.join(SNAPSHOT_SPEC),
                r#"---
id: AC-SNAPSHOT
title: Checkpoints
status: planned
---
### task: t1
```yaml
task_ref: t1
scope: [src/*.txt, src/z/f?le]
```
### task: t2
```yaml
task_ref: t2
scope: [src/lib.rs]
```
"#,
            )
            .unwrap();
            let cfg = base_config(&repo);
            let (_, provider) = build_provider_with_mock(&cfg.modules);
            let engine = StateEngine::open(cfg.clone(), provider.clone()).unwrap();
            Self {
                _tmp: tmp,
                repo,
                head,
                task,
                profile,
                cfg,
                provider,
                engine,
            }
        }

        fn start(engine: &StateEngine, workflow: &str) -> RunId {
            let started = start_run(
                engine,
                StartReq {
                    spec_path: Some(SNAPSHOT_SPEC.to_owned()),
                    workflow: Some(workflow.to_owned()),
                    ..StartReq::default()
                },
            )
            .unwrap();
            assert!(!started.gate_plan.is_empty());
            started.run.run_id
        }

        /// Claims `node` in `override_worktree`, submits a pass, and returns the claim revision.
        fn pass(&self, rid: &RunId, node: &str, override_worktree: Option<PathBuf>) -> u32 {
            let claim = claim_node(
                &self.engine,
                rid.as_str(),
                node,
                "worker",
                None,
                false,
                false,
                override_worktree,
            )
            .unwrap();
            assert!(
                claim
                    .guidance
                    .iter()
                    .all(|g| !g.as_str().unwrap_or_default().starts_with("[role:")),
                "role.guidance belongs to coordinator dispatch plan, not worker ClaimResp: {:?}",
                claim.guidance
            );
            submit_req(
                &self.engine,
                pass_req(
                    rid.as_str(),
                    node,
                    "worker",
                    Some(claim.claim_revision),
                    false,
                ),
            )
            .unwrap_or_else(|err| panic!("{node}: {err}"));
            claim.claim_revision
        }

        fn snapshot(
            &self,
            rid: &RunId,
            action: SnapshotAction,
            task_ref: Option<&str>,
            all: bool,
            revision: Option<u32>,
        ) -> Result<StateCommandOutput, acdd_core::errors::AcddError> {
            self.engine.execute(StateCommand::Snapshot(snap_req(
                rid, action, task_ref, all, revision,
            )))
        }

        fn prefix(rid: &RunId) -> String {
            format!("refs/acdd/snapshots/{rid}")
        }

        fn refs(&self, rid: &RunId) -> String {
            git_ok(
                &self.repo,
                &["for-each-ref", "--format=%(refname)", &Self::prefix(rid)],
            )
        }

        /// Saved task files plus a passed `t1.checkpoint`; returns its claim revision.
        fn checkpoint_t1(&self, rid: &RunId) -> u32 {
            fs::create_dir_all(self.task.join("src/z")).unwrap();
            fs::write(self.task.join("src/a.txt"), "saved").unwrap();
            fs::write(self.task.join("src/z/file"), "saved").unwrap();
            self.pass(rid, "t1.checkpoint", Some(self.task.clone()))
        }
    }

    #[test]
    fn seam_snapshot_restore_confines_writes_to_task_worktree() {
        let fx = SnapFx::new();
        let (repo, task) = (&fx.repo, &fx.task);
        let rid = SnapFx::start(&fx.engine, &fx.profile);
        let index = git_ok(
            task,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        );
        let index_before = fs::read(&index).unwrap();
        let rev = fx.checkpoint_t1(&rid);
        let prefix = SnapFx::prefix(&rid);
        let sibling = repo.join(".worktrees/sibling");
        git_ok(
            repo,
            &["worktree", "add", "--detach", sibling.to_str().unwrap()],
        );
        let mismatch = fx
            .engine
            .execute(StateCommand::Snapshot(SnapshotReq {
                worktree: Some(sibling),
                ..snap_req(&rid, Save, Some("t1"), false, None)
            }))
            .unwrap_err();
        assert_eq!(mismatch.code, ErrorCode::ExternalGitDrift);
        assert_eq!(
            mismatch.message,
            "explicit worktree does not match assigned task worktree"
        );
        let auto_ref = format!("{prefix}/t1/r{rev}");
        assert_eq!(fx.refs(&rid), auto_ref);
        assert!(git_ok(repo, &["show", "-s", "--format=%P", &auto_ref]).is_empty());
        fs::write(task.join("src/a.txt"), "manual").unwrap();
        fx.snapshot(&rid, Save, Some("t1"), false, Some(10))
            .unwrap();

        let outside = repo.join("src/z");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("file"), "outside").unwrap();
        fs::write(repo.join("src/a.txt"), "primary").unwrap();
        fs::write(task.join("README.md"), "task sentinel").unwrap();
        fs::create_dir_all(task.join(".acdd")).unwrap();
        fs::write(task.join(".acdd/sentinel"), "runtime").unwrap();

        let nested = task.join("src/z");
        let leaf = nested.join("file");
        let cases = [
            "symlink ancestor",
            "symlink leaf",
            "file ancestor",
            "directory leaf",
            "nested repository",
            "checkout failure",
            "deletion failure",
            "regular restore",
        ];
        for case in cases {
            fs::remove_dir_all(&nested).unwrap();
            fs::write(task.join("src/a.txt"), "dirty").unwrap();
            fs::write(task.join("src/extra.txt"), "delete me").unwrap();
            match case {
                "symlink ancestor" => symlink(&outside, &nested).unwrap(),
                "symlink leaf" => {
                    fs::create_dir(&nested).unwrap();
                    symlink(outside.join("file"), &leaf).unwrap();
                }
                "file ancestor" => fs::write(&nested, "collision").unwrap(),
                "directory leaf" => {
                    fs::create_dir_all(&leaf).unwrap();
                    fs::write(leaf.join("unrelated"), "keep").unwrap();
                }
                "nested repository" => {
                    fs::create_dir(&nested).unwrap();
                    git_ok(&nested, &["init"]);
                }
                "checkout failure" | "deletion failure" => {
                    fs::create_dir(&nested).unwrap();
                    let contents = if case == "checkout failure" {
                        "dirty"
                    } else {
                        "saved"
                    };
                    fs::write(&leaf, contents).unwrap();
                    fs::write(nested.join("fale"), "keep").unwrap();
                    fs::set_permissions(&nested, fs::Permissions::from_mode(0o555)).unwrap();
                }
                _ => {
                    fs::create_dir(&nested).unwrap();
                    fs::write(&leaf, "dirty").unwrap();
                }
            }
            let restored = fx.snapshot(&rid, Restore, Some("t1"), false, None);
            if matches!(case, "checkout failure" | "deletion failure") {
                fs::set_permissions(&nested, fs::Permissions::from_mode(0o755)).unwrap();
                let error = restored.as_ref().unwrap_err();
                assert!(!error.message.contains("Rollback"), "{error}");
                let expected = if case == "checkout failure" {
                    "checkout-index"
                } else {
                    "fale"
                };
                assert!(error.message.contains(expected), "{error}");
                assert_eq!(fs::read_to_string(nested.join("fale")).unwrap(), "keep");
            }
            if case == "regular restore" {
                assert_eq!(
                    snapshot_refs(restored.unwrap()),
                    [format!("{prefix}/t1/r10")]
                );
                assert_eq!(
                    fs::read_to_string(task.join("src/a.txt")).unwrap(),
                    "manual"
                );
                assert_eq!(fs::read_to_string(&leaf).unwrap(), "saved");
                assert!(!task.join("src/extra.txt").exists());
            } else {
                assert_eq!(
                    restored.unwrap_err().code,
                    ErrorCode::ExternalGitDrift,
                    "{case}"
                );
                assert_eq!(
                    fs::read_to_string(task.join("src/a.txt")).unwrap(),
                    "dirty",
                    "{case}"
                );
                assert!(task.join("src/extra.txt").exists(), "{case}");
                if case == "nested repository" {
                    assert!(!leaf.exists() && nested.join(".git").is_dir());
                }
            }
            assert_eq!(fs::read_to_string(outside.join("file")).unwrap(), "outside");
            assert_eq!(
                fs::read_to_string(repo.join("src/a.txt")).unwrap(),
                "primary"
            );
            assert_eq!(
                fs::read_to_string(task.join("README.md")).unwrap(),
                "task sentinel"
            );
            assert_eq!(
                fs::read_to_string(task.join(".acdd/sentinel")).unwrap(),
                "runtime"
            );
            match case {
                "symlink ancestor" | "file ancestor" => {
                    fs::remove_file(&nested).unwrap();
                    fs::create_dir(&nested).unwrap();
                }
                "directory leaf" => {
                    assert_eq!(fs::read_to_string(leaf.join("unrelated")).unwrap(), "keep")
                }
                _ => {}
            }
        }
        fx.snapshot(&rid, Restore, Some("t1"), false, Some(rev))
            .unwrap();
        assert_eq!(fs::read_to_string(task.join("src/a.txt")).unwrap(), "saved");
        assert_eq!(fs::read(&index).unwrap(), index_before);
        assert_eq!(git_ok(task, &["rev-parse", "HEAD"]), fx.head.as_str());
    }

    #[test]
    fn seam_snapshot_clear_prunes_scoped_refs_and_handoff_drops_checkpoints() {
        let fx = SnapFx::new();
        let (repo, task) = (&fx.repo, &fx.task);
        let rid = SnapFx::start(&fx.engine, &fx.profile);
        let rev = fx.checkpoint_t1(&rid);
        fx.snapshot(&rid, Save, Some("t1"), false, Some(10))
            .unwrap();
        let second_rev = fx.pass(&rid, "t2.checkpoint", Some(repo.to_path_buf()));
        let second_ref = format!("{}/t2/r{second_rev}", SnapFx::prefix(&rid));
        fx.snapshot(&rid, Clear, Some("t1"), false, None).unwrap();
        assert_eq!(fx.refs(&rid), second_ref);
        let adhoc_ref = "refs/acdd/snapshots/_adhoc/unrelated/r1";
        git_ok(repo, &["update-ref", adhoc_ref, fx.head.as_str()]);
        let pruned = fx
            .snapshot(&rid, Clear, None, false, Some(second_rev))
            .unwrap();
        assert_eq!(snapshot_refs(pruned), [second_ref]);
        assert!(fx.refs(&rid).is_empty() && !git_ok(repo, &["for-each-ref", adhoc_ref]).is_empty());
        fx.snapshot(&rid, Clear, None, true, None).unwrap();
        assert!(fx.refs(&rid).is_empty());
        fx.snapshot(&rid, Save, Some("t1"), false, Some(rev))
            .unwrap();
        fx.pass(&rid, "t1.deliver", Some(task.clone()));
        fx.pass(&rid, "t2.deliver", Some(repo.to_path_buf()));

        fx.snapshot(&rid, Save, Some("t1"), false, Some(rev))
            .unwrap();
        fx.pass(&rid, "handoff", None);
        let tomb = reader_for(&fx.cfg).load_tombstone(&rid).unwrap().unwrap();
        assert!(
            tomb.cleanup_manifest.is_empty() && !tomb.cleanup_pending && fx.refs(&rid).is_empty()
        );
    }

    /// Commit-save workflow run with a snapshot-capable `foreign` checkout and a linked-engine setup.
    struct LinkedFx {
        fx: SnapFx,
        rid: RunId,
        foreign: PathBuf,
        delivery_repo: PathBuf,
        delivery_head: acdd_core::contracts::ids::CommitOid,
        linked_config: acdd_state::usecases::StateEngineConfig,
        linked: StateEngine,
        _non_git: tempfile::TempDir,
    }

    impl LinkedFx {
        fn new() -> Self {
            let fx = SnapFx::new();
            let repo = &fx.repo;
            let commit_profile = write_profile(
                repo,
                "checkpoint-commit.yaml",
                &fs::read_to_string(repo.join(&fx.profile))
                    .unwrap()
                    .replace("          save: none", "          save: commit"),
            );
            let rid = SnapFx::start(&fx.engine, &commit_profile);
            let foreign = repo.join(".worktrees/foreign");
            init_git_repo(&foreign, "main");
            fs::write(foreign.join("src/a.txt"), "candidate").unwrap();
            let non_git = make_temp_dir("non-git-linked");
            let delivery_repo = repo.join(".worktrees/delivery");
            let delivery_head = init_git_repo(&delivery_repo, "main");
            git_ok(&delivery_repo, &["checkout", "-b", "delivery"]);
            fs::write(delivery_repo.join("src/a.txt"), "candidate").unwrap();
            let mut linked_config = fx.cfg.clone();
            linked_config.linked_workspaces.extend([
                ("checkpoint".to_owned(), foreign.clone()),
                ("alias".to_owned(), foreign.clone()),
                ("delivery".to_owned(), delivery_repo.clone()),
                ("non-git".to_owned(), non_git.path().to_path_buf()),
            ]);
            let linked = StateEngine::open(linked_config.clone(), fx.provider.clone()).unwrap();
            Self {
                fx,
                rid,
                foreign,
                delivery_repo,
                delivery_head,
                linked_config,
                linked,
                _non_git: non_git,
            }
        }

        fn claim(&self, engine: &StateEngine, node: &str, wt: &Path) -> ClaimResp {
            claim_node(
                engine,
                self.rid.as_str(),
                node,
                "worker",
                None,
                false,
                false,
                Some(wt.to_path_buf()),
            )
            .unwrap()
        }

        fn submit(
            &self,
            engine: &StateEngine,
            node: &str,
            claim: &ClaimResp,
        ) -> Result<acdd_state::usecases::dto::SubmitResp, acdd_core::errors::AcddError> {
            submit_req(
                engine,
                pass_req(
                    self.rid.as_str(),
                    node,
                    "worker",
                    Some(claim.claim_revision),
                    false,
                ),
            )
        }

        /// Claims `t1.checkpoint` in `foreign` and submits it through the linked engine.
        fn submit_linked_checkpoint(&self) -> (ClaimResp, String, String) {
            let claim = self.claim(&self.fx.engine, "t1.checkpoint", &self.foreign);
            self.submit(&self.linked, "t1.checkpoint", &claim).unwrap();
            let linked_ref = format!(
                "refs/acdd/snapshots/{}/t1/r{}",
                self.rid, claim.claim_revision
            );
            assert_eq!(
                git_ok(
                    &self.foreign,
                    &["for-each-ref", "--format=%(refname)", &linked_ref]
                ),
                linked_ref
            );
            let checkpoint = git_ok(&self.foreign, &["rev-parse", &linked_ref]);
            (claim, linked_ref, checkpoint)
        }
    }

    #[test]
    fn seam_snapshot_rejects_checkpoint_outside_owning_repositories() {
        let lx = LinkedFx::new();
        let claim = lx.claim(&lx.fx.engine, "t1.checkpoint", &lx.foreign);
        for action in [Save, Restore] {
            let error = snapshot_on(&lx.fx.engine, &lx.rid, action, Some("t1")).unwrap_err();
            assert_eq!(error.code, ErrorCode::ExternalGitDrift);
            assert!(error.message.contains("outside the owning repositories"));
        }
        let rejected = lx
            .submit(&lx.fx.engine, "t1.checkpoint", &claim)
            .unwrap_err();
        assert_eq!(rejected.code, ErrorCode::ExternalGitDrift);
        assert!(git_ok(&lx.foreign, &["for-each-ref", "refs/acdd/snapshots"]).is_empty());
    }

    #[test]
    fn seam_snapshot_linked_checkpoint_refs_survive_lock_contention_until_delivery() {
        let lx = LinkedFx::new();
        let (foreign, delivery_repo) = (&lx.foreign, &lx.delivery_repo);
        let delivery_head = lx.delivery_head.as_str();
        let (_, linked_ref, checkpoint) = lx.submit_linked_checkpoint();
        let deliver = lx.claim(&lx.linked, "t1.deliver", delivery_repo);
        assert_eq!(
            deliver.worktree,
            acdd_core::fs::path_identity::canonicalize_macos_var(delivery_repo)
        );
        git_ok(delivery_repo, &["update-ref", &linked_ref, delivery_head]);
        snapshot_on(&lx.linked, &lx.rid, Clear, Some("t1")).unwrap();
        assert!(git_ok(foreign, &["for-each-ref", &linked_ref]).is_empty());
        assert!(git_ok(delivery_repo, &["for-each-ref", &linked_ref]).is_empty());
        git_ok(foreign, &["update-ref", &linked_ref, &checkpoint]);
        let linked_lock = foreign.join(".git/acdd/repo.lock");
        let held = acdd_core::platform::lock::acquire_exclusive(&linked_lock).unwrap();
        assert_eq!(
            snapshot_on(&lx.linked, &lx.rid, List, Some("t1"))
                .unwrap_err()
                .code,
            ErrorCode::BackendConflict
        );
        let all = lx
            .linked
            .execute(StateCommand::Snapshot(snap_req(
                &lx.rid, Clear, None, true, None,
            )))
            .unwrap_err();
        assert_eq!(all.code, ErrorCode::BackendConflict);
        assert_eq!(git_ok(foreign, &["rev-parse", &linked_ref]), checkpoint);
        let blocked = lx.submit(&lx.linked, "t1.deliver", &deliver).unwrap_err();
        assert_eq!(blocked.code, ErrorCode::BackendConflict);
        assert_eq!(git_ok(delivery_repo, &["rev-parse", "HEAD"]), delivery_head);
        assert_eq!(git_ok(foreign, &["rev-parse", &linked_ref]), checkpoint);
        drop(held);
        let ref_lock = foreign.join(format!(".git/{linked_ref}.lock"));
        fs::write(&ref_lock, "").unwrap();
        let blocked = lx.submit(&lx.linked, "t1.deliver", &deliver).unwrap_err();
        assert_eq!(blocked.code, ErrorCode::ExternalGitDrift);
        let committed_head = git_ok(delivery_repo, &["rev-parse", "HEAD"]);
        assert_ne!(committed_head, delivery_head);
        assert_eq!(
            git_ok(delivery_repo, &["show", "HEAD:src/a.txt"]),
            "candidate"
        );
        assert_eq!(git_ok(foreign, &["rev-parse", &linked_ref]), checkpoint);
        fs::remove_file(ref_lock).unwrap();
        let delivered = lx.submit(&lx.linked, "t1.deliver", &deliver).unwrap();
        assert!(delivered.receipt.is_some());
        assert_eq!(
            git_ok(delivery_repo, &["rev-parse", "HEAD"]),
            committed_head
        );
        assert!(git_ok(foreign, &["for-each-ref", &linked_ref]).is_empty());
    }

    #[test]
    fn seam_snapshot_clear_prunes_refs_of_removed_linked_worktree() {
        let lx = LinkedFx::new();
        let foreign = &lx.foreign;
        let linked_worktree = lx.fx.repo.join(".worktrees/transient");
        git_ok(
            foreign,
            &[
                "worktree",
                "add",
                "--detach",
                linked_worktree.to_str().unwrap(),
            ],
        );
        let transient = lx.claim(&lx.linked, "t2.checkpoint", &linked_worktree);
        lx.submit(&lx.linked, "t2.checkpoint", &transient).unwrap();
        let transient_ref = format!(
            "refs/acdd/snapshots/{}/t2/r{}",
            lx.rid, transient.claim_revision
        );
        assert!(!git_ok(foreign, &["for-each-ref", &transient_ref]).is_empty());
        let listed = snapshot_on(&lx.linked, &lx.rid, List, Some("t2")).unwrap();
        assert_eq!(snapshot_refs(listed), vec![transient_ref.clone()]);
        git_ok(
            foreign,
            &["worktree", "remove", linked_worktree.to_str().unwrap()],
        );
        snapshot_on(&lx.linked, &lx.rid, Clear, Some("t2")).unwrap();
        assert!(git_ok(foreign, &["for-each-ref", &transient_ref]).is_empty());
    }

    #[test]
    fn seam_snapshot_clear_run_defers_locked_ref_cleanup_and_recovers_after_state_loss() {
        let lx = LinkedFx::new();
        let (foreign, repo, rid) = (lx.foreign.clone(), lx.fx.repo.clone(), lx.rid.clone());
        let head = lx.fx.head.as_str().to_owned();
        let (foreign, repo, rid, head) = (&foreign, &repo, &rid, head.as_str());
        let (_, linked_ref, checkpoint) = lx.submit_linked_checkpoint();
        let linked_lock = foreign.join(".git/acdd/repo.lock");
        let held = acdd_core::platform::lock::acquire_exclusive(&linked_lock).unwrap();
        let reference = format!("refs/acdd/snapshots/{rid}/t1/r1");
        git_ok(repo, &["update-ref", &reference, head]);
        let lock = repo.join(format!(".git/{reference}.lock"));
        fs::write(&lock, "").unwrap();
        let cleared = lx
            .linked
            .execute(StateCommand::Clear(ClearReq {
                run: Some(rid.to_string()),
                reason: None,
                force: false,
                purge: false,
            }))
            .unwrap();
        let StateCommandOutput::Clear(cleared) = cleared else {
            panic!("expected clear")
        };
        assert!(cleared.tombstone.cleanup_pending);
        assert_eq!(git_ok(repo, &["rev-parse", &reference]), head);
        fs::remove_file(lock).unwrap();
        assert!(start_run(
            &lx.linked,
            StartReq {
                spec_path: Some("docs/milestones/missing.md".to_owned()),
                ..StartReq::default()
            }
        )
        .is_err());
        assert!(
            reader_for(&lx.linked_config)
                .load_tombstone(rid)
                .unwrap()
                .unwrap()
                .cleanup_pending
        );
        assert_eq!(git_ok(foreign, &["rev-parse", &linked_ref]), checkpoint);
        assert_eq!(git_ok(repo, &["rev-parse", &reference]), head);
        drop(held);
        let next = SnapFx::start(&lx.linked, &lx.fx.profile);
        assert!(
            !reader_for(&lx.fx.cfg)
                .load_tombstone(rid)
                .unwrap()
                .unwrap()
                .cleanup_pending
        );
        assert!(git_ok(foreign, &["for-each-ref", &linked_ref]).is_empty());
        assert!(git_ok(repo, &["for-each-ref", "--format=%(refname)", &reference]).is_empty());
        let LinkedFx { fx, linked, .. } = lx;
        drop(linked);
        let archive_dir = repo.join("docs/milestones/archive");
        fs::create_dir_all(&archive_dir).unwrap();
        let completed = fs::read_to_string(repo.join(SNAPSHOT_SPEC))
            .unwrap()
            .replace("status: planned", "status: completed");
        fs::write(archive_dir.join("AC-SNAPSHOT.md"), completed).unwrap();
        let reconcile_ref = format!("refs/acdd/snapshots/{next}/t1/r1");
        git_ok(repo, &["update-ref", &reconcile_ref, head]);
        git_ok(repo, &["add", "docs/milestones/archive"]);
        git_ok(repo, &["commit", "-m", "Archive before state recovery"]);
        let planned = fs::read(repo.join(SNAPSHOT_SPEC)).unwrap();
        fs::remove_file(repo.join(SNAPSHOT_SPEC)).unwrap();
        let SnapFx {
            cfg,
            provider,
            engine,
            profile,
            ..
        } = fx;
        drop(engine);
        fs::remove_file(cfg.resolved_state_db_path().0).unwrap();
        let recovered = StateEngine::open(cfg.clone(), provider).unwrap();
        let tomb = reader_for(&cfg).load_tombstone(&next).unwrap().unwrap();
        assert!(tomb.cleanup_manifest.is_empty() && tomb.cleanup_pending);
        fs::write(repo.join(SNAPSHOT_SPEC), planned).unwrap();
        let restarted = start_run(
            &recovered,
            StartReq {
                spec_path: Some(SNAPSHOT_SPEC.to_owned()),
                workflow: Some(profile),
                ..StartReq::default()
            },
        )
        .unwrap();
        assert!(
            !reader_for(&cfg)
                .load_tombstone(&next)
                .unwrap()
                .unwrap()
                .cleanup_pending
        );
        assert!(git_ok(repo, &["for-each-ref", &reconcile_ref]).is_empty());
        clear_run(&recovered, restarted.run.run_id.as_str());
    }

    #[test]
    fn seam_snapshot_idle_locked_sibling_skipped_and_transient_lock_retried() {
        let lx = LinkedFx::new();
        let (foreign, delivery_repo) = (&lx.foreign, &lx.delivery_repo);
        let foreign_ref = format!("refs/acdd/snapshots/{}/t1/r1", lx.rid);
        let other_ref = "refs/acdd/snapshots/other-run/t1/r1";
        let foreign_head = git_ok(foreign, &["rev-parse", "HEAD"]);
        git_ok(foreign, &["update-ref", other_ref, &foreign_head]);
        let lock_path = foreign.join(".git/acdd/repo.lock");
        let primary_lock = lx.fx.repo.join(".git/acdd/repo.lock");
        let held = acdd_core::platform::lock::acquire_exclusive(&lock_path).unwrap();
        let foreign_cp = lx.claim(&lx.linked, "t1.checkpoint", foreign);
        assert_eq!(
            lx.submit(&lx.linked, "t1.checkpoint", &foreign_cp)
                .unwrap_err()
                .code,
            ErrorCode::BackendConflict
        );
        assert!(git_ok(
            foreign,
            &["for-each-ref", &format!("refs/acdd/snapshots/{}", lx.rid)]
        )
        .is_empty());
        drop(held);
        lx.submit(&lx.linked, "t1.checkpoint", &foreign_cp).unwrap();
        assert!(!git_ok(foreign, &["for-each-ref", &foreign_ref]).is_empty());
        let transient = acdd_core::platform::lock::acquire_exclusive(&lock_path).unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let releaser = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            while started.elapsed() < std::time::Duration::from_secs(2) {
                match acdd_core::platform::lock::acquire_exclusive_bounded(
                    &primary_lock,
                    std::time::Duration::ZERO,
                    std::time::Duration::ZERO,
                ) {
                    Ok(_) => std::thread::yield_now(),
                    Err(_) => break,
                }
            }
            assert_eq!(
                rx.recv_timeout(std::time::Duration::from_millis(150)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            );
            drop(transient);
        });
        snapshot_on(&lx.linked, &lx.rid, Clear, Some("t1")).unwrap();
        drop(tx);
        releaser.join().unwrap();
        assert!(git_ok(foreign, &["for-each-ref", &foreign_ref]).is_empty());
        let held = acdd_core::platform::lock::acquire_exclusive(&lock_path).unwrap();
        let deliver = lx.claim(&lx.linked, "t1.deliver", delivery_repo);
        snapshot_on(&lx.linked, &lx.rid, Clear, Some("t1")).unwrap();
        lx.submit(&lx.linked, "t1.deliver", &deliver).unwrap();
        let cleared = lx
            .linked
            .execute(StateCommand::Clear(ClearReq {
                run: Some(lx.rid.to_string()),
                reason: None,
                force: false,
                purge: false,
            }))
            .unwrap();
        let StateCommandOutput::Clear(cleared) = cleared else {
            panic!("expected clear")
        };
        assert!(!cleared.tombstone.cleanup_pending);
        assert!(!git_ok(foreign, &["for-each-ref", other_ref]).is_empty());
        drop(held);
    }

    /// Git repository with two active runs in a custom state DB, addressed by ad-hoc snapshot name.
    struct Adhoc {
        _tmp: tempfile::TempDir,
        repo: PathBuf,
        cfg: acdd_state::usecases::StateEngineConfig,
    }

    fn snap_in(
        cfg: &acdd_state::usecases::StateEngineConfig,
        worktree: &Path,
        action: SnapshotAction,
        name: Option<&str>,
        revision: Option<u32>,
    ) -> Result<StateCommandOutput, acdd_core::errors::AcddError> {
        acdd_state::usecases::execute_snapshot_readonly(
            cfg,
            SnapshotReq {
                run: None,
                action,
                task_ref: None,
                all: false,
                revision,
                name: name.map(str::to_owned),
                worktree: Some(worktree.to_path_buf()),
                older_than: None,
            },
        )
    }

    impl Adhoc {
        fn new() -> Self {
            let tmp = make_temp_dir("adhoc-snap");
            let repo = tmp.path().to_path_buf();
            init_git_repo(&repo, "main");
            fs::write(repo.join("src/a.txt"), "one").unwrap();
            let mut cfg = base_config(&repo);
            cfg.state_db_override = Some(repo.join("runs.sqlite"));
            let backend = backend_for(&cfg);
            for id in ["amb-a", "amb-b"] {
                let mut graph = build_rich_graph(&repo, id, IsolationMode::InPlace);
                graph.run.run_name = RunName::new(id).unwrap();
                graph.run.worktree = None;
                backend.exec_tx(|tx| tx.insert_run_graph(&graph)).unwrap();
            }
            Self {
                _tmp: tmp,
                repo,
                cfg,
            }
        }

        fn snap(
            &self,
            action: SnapshotAction,
            name: Option<&str>,
            revision: Option<u32>,
            all: bool,
            older_than: Option<&str>,
        ) -> Result<StateCommandOutput, acdd_core::errors::AcddError> {
            acdd_state::usecases::execute_snapshot_readonly(
                &self.cfg,
                SnapshotReq {
                    run: None,
                    action,
                    task_ref: None,
                    all,
                    revision,
                    name: name.map(str::to_owned),
                    worktree: Some(self.repo.clone()),
                    older_than: older_than.map(str::to_owned),
                },
            )
        }

        fn adhoc_refs(&self) -> String {
            git_ok(&self.repo, &["for-each-ref", "refs/acdd/snapshots/_adhoc"])
        }
    }

    #[test]
    fn seam_adhoc_snapshot_rejects_symlinked_git_dir() {
        let bare = make_temp_dir("adhoc-snap");
        init_git_repo(bare.path(), "main");
        let symlinked = make_temp_dir("adhoc-snapshot-git-symlink");
        let symlinked_repo = symlinked.path();
        init_git_repo(symlinked_repo, "main");
        fs::rename(
            symlinked_repo.join(".git"),
            symlinked_repo.join(".git.real"),
        )
        .unwrap();
        symlink(".git.real", symlinked_repo.join(".git")).unwrap();
        let symlinked_error = snap_in(
            &base_config(bare.path()),
            symlinked_repo,
            Save,
            Some("note"),
            None,
        )
        .unwrap_err();
        assert_eq!(symlinked_error.code, ErrorCode::ExternalGitDrift);
    }

    #[test]
    fn seam_adhoc_snapshot_named_actions_ignore_ambiguous_active_runs() {
        let fx = Adhoc::new();
        for action in [Save, List, Restore, Clear] {
            let out = fx
                .snap(
                    action,
                    Some("amb"),
                    (action == Restore).then_some(1),
                    false,
                    None,
                )
                .unwrap();
            let refs = snapshot_refs(out);
            assert!(
                refs.iter().any(|r| r.contains("_adhoc/amb/")),
                "{action:?} {refs:?}"
            );
        }
    }

    #[test]
    fn seam_adhoc_snapshot_lifecycle_and_clear_retention() {
        let fx = Adhoc::new();
        let bare_repo = &fx.repo;
        let snap = |action, name, revision, all, older_than| {
            fx.snap(action, name, revision, all, older_than)
        };
        let saved = snap(Save, Some("note"), Some(1), false, None).unwrap();
        assert_eq!(
            snapshot_refs(saved),
            ["refs/acdd/snapshots/_adhoc/note/r1".to_owned()]
        );
        assert!(!bare_repo.join(".acdd").exists());
        fs::write(bare_repo.join("src/a.txt"), "two").unwrap();
        let tree = git_ok(bare_repo, &["write-tree"]);
        let oid = std::process::Command::new("git")
            .current_dir(bare_repo)
            .env("GIT_AUTHOR_DATE", "1000000000 +0000")
            .env("GIT_COMMITTER_DATE", "1000000000 +0000")
            .args(["commit-tree", &tree, "-m", "backdated"])
            .output()
            .unwrap();
        assert!(
            oid.status.success(),
            "{}",
            String::from_utf8_lossy(&oid.stderr)
        );
        git_ok(
            bare_repo,
            &[
                "update-ref",
                "refs/acdd/snapshots/_adhoc/note/r2",
                String::from_utf8(oid.stdout).unwrap().trim(),
            ],
        );
        let listed = snapshot_refs(snap(List, Some("note"), None, false, None).unwrap());
        assert!(
            listed.iter().any(|r| r.ends_with("/r2")) && listed.iter().any(|r| r.ends_with("/r1"))
        );
        let listed_rev1 = snapshot_refs(snap(List, Some("note"), Some(1), false, None).unwrap());
        assert_eq!(
            listed_rev1,
            ["refs/acdd/snapshots/_adhoc/note/r1".to_owned()]
        );
        fs::write(bare_repo.join("src/a.txt"), "dirty").unwrap();
        snap(Restore, Some("note"), Some(1), false, None).unwrap();
        assert_eq!(
            fs::read_to_string(bare_repo.join("src/a.txt")).unwrap(),
            "one"
        );
        let checkpoint = git_ok(
            bare_repo,
            &["rev-parse", "refs/acdd/snapshots/_adhoc/note/r1"],
        );
        let extra = "refs/acdd/snapshots/_adhoc/note/r1_extra";
        git_ok(bare_repo, &["update-ref", extra, &checkpoint]);
        snap(Clear, Some("note"), Some(1), false, None).unwrap();
        assert!(git_ok(
            bare_repo,
            &["for-each-ref", "refs/acdd/snapshots/_adhoc/note/r1"]
        )
        .is_empty());
        assert!(!git_ok(bare_repo, &["for-each-ref", extra]).is_empty());
        let child = "refs/acdd/snapshots/_adhoc/note/r1/child";
        git_ok(bare_repo, &["update-ref", child, &checkpoint]);
        snap(Clear, Some("note"), Some(1), false, None).unwrap();
        assert!(!git_ok(bare_repo, &["for-each-ref", child]).is_empty());
        snap(Save, Some("note"), Some(3), false, None).unwrap();
        snap(Clear, None, None, false, Some("1d")).unwrap();
        let left = fx.adhoc_refs();
        assert!(
            left.contains("/note/r3") && !left.contains("/note/r2"),
            "{left}"
        );
        snap(Clear, None, None, true, None).unwrap();
        let refs = fx.adhoc_refs();
        assert!(refs.contains(extra) && refs.contains(child), "{refs}");
        for malformed in [
            "refs/acdd/snapshots/_adhoc/note/pre",
            "refs/acdd/snapshots/_adhoc/note+other/r1",
        ] {
            git_ok(bare_repo, &["update-ref", malformed, &checkpoint]);
        }
        snap(Clear, None, None, true, None).unwrap();
        let refs = fx.adhoc_refs();
        assert!(
            refs.contains("/note/pre") && refs.contains("/note+other/r1"),
            "{refs}"
        );
    }

    #[test]
    fn seam_adhoc_snapshot_validates_names_and_prunes_revisions_across_names() {
        let fx = Adhoc::new();
        let bare_repo = &fx.repo;
        let snap = |action, name, revision, all, older_than| {
            fx.snap(action, name, revision, all, older_than)
        };
        assert!(snap(Save, Some("_adhoc"), Some(1), false, None).is_err());
        assert!(snap(Clear, Some(""), Some(1), false, None).is_err());
        assert_eq!(
            snap(Save, Some("note.lock"), Some(1), false, None)
                .unwrap_err()
                .code,
            ErrorCode::WorkflowSchemaInvalid
        );
        for rev in ["r1", "r2"] {
            let auto = snapshot_refs(snap(Save, Some("auto"), None, false, None).unwrap());
            assert_eq!(auto, [format!("refs/acdd/snapshots/_adhoc/auto/{rev}")]);
        }
        snap(Save, Some("other"), Some(1), false, None).unwrap();
        let pruned = snapshot_refs(snap(Clear, None, Some(1), false, None).unwrap());
        assert!(
            pruned.iter().any(|r| r.ends_with("/auto/r1"))
                && pruned.iter().any(|r| r.ends_with("/other/r1"))
        );
        assert!(git_ok(
            bare_repo,
            &["for-each-ref", "refs/acdd/snapshots/_adhoc/auto/r2"]
        )
        .contains("/r2"));
        let refs = fx.adhoc_refs();
        assert!(
            !refs.contains("/auto/r1") && !refs.contains("/other/r1"),
            "{refs}"
        );
        for raw in ["1д", "9999999999w"] {
            assert_eq!(
                snap(Clear, None, None, false, Some(raw)).unwrap_err().code,
                ErrorCode::WorkflowSchemaInvalid,
                "{raw}"
            );
        }
    }

    #[test]
    fn seam_adhoc_snapshot_target_worktree_ignores_primary_repo_lock() {
        let fx = Adhoc::new();
        let target_dir = make_temp_dir("adhoc-snap-target-lock");
        let target_repo = target_dir.path();
        init_git_repo(target_repo, "main");
        let held_primary =
            acdd_core::platform::lock::acquire_exclusive(&fx.repo.join(".git/acdd/repo.lock"))
                .unwrap();
        for action in [Save, List, Restore, Clear] {
            snap_in(&fx.cfg, target_repo, action, Some("target"), None).unwrap();
        }
        drop(held_primary);
    }

    #[test]
    fn seam_adhoc_snapshot_supports_sha256_repositories() {
        let sha256 = make_temp_dir("adhoc-snap-sha256");
        let sha256_repo = sha256.path();
        git_ok(
            sha256_repo,
            &["init", "--object-format=sha256", "-b", "main"],
        );
        git_ok(
            sha256_repo,
            &["config", "user.email", "test@contextunity.local"],
        );
        git_ok(sha256_repo, &["config", "user.name", "ACDD Test"]);
        fs::write(sha256_repo.join("file"), "sha256").unwrap();
        git_ok(sha256_repo, &["add", "file"]);
        git_ok(sha256_repo, &["commit", "-m", "initial"]);
        let saved = snapshot_refs(
            snap_in(
                &base_config(sha256_repo),
                sha256_repo,
                Save,
                Some("sha256"),
                None,
            )
            .unwrap(),
        );
        assert_eq!(saved, ["refs/acdd/snapshots/_adhoc/sha256/r1".to_owned()]);
        assert_eq!(git_ok(sha256_repo, &["rev-parse", &saved[0]]).len(), 64);
    }
}

#[test]
fn seam_readonly_queries_matrix_and_zero_db_creation() {
    let empty_tmp = make_temp_dir("empty-ro");
    let cfg = base_config(empty_tmp.path());
    let (_, provider) = build_provider_with_mock(&cfg.modules);
    let ro = StateQueryEngine::open_read_only(cfg, provider.clone()).unwrap();

    let empty_cases = [
        (StateQuery::Status(StatusReq::default()), false),
        (StateQuery::List(ListReq::default()), false),
        (
            StateQuery::Show(ShowReq {
                run: None,
                node: None,
                ..Default::default()
            }),
            true,
        ),
        (StateQuery::Context(ContextReq::default()), true),
        (StateQuery::Next(NextReq::default()), false),
        (
            StateQuery::BlackboardRead(BlackboardReadReq::default()),
            true,
        ),
        (
            StateQuery::Observability(ObservabilityReq {
                include_prometheus: true,
            }),
            false,
        ),
    ];
    for (idx, (query, expect_ambiguous)) in empty_cases.into_iter().enumerate() {
        let res = ro.query(query);
        if expect_ambiguous {
            assert_eq!(
                res.unwrap_err().code,
                ErrorCode::RunSelectorAmbiguous,
                "query #{idx}"
            );
        } else {
            assert!(res.is_ok(), "query #{idx} failed: {res:?}");
        }
    }
    assert!(!empty_tmp.path().join(".acdd/state.sqlite").exists());
    assert!(!empty_tmp.path().join(".acdd/state.bak.sqlite").exists());

    let harness = RunHarness::on_disk(vec!["docs/milestones".to_owned()]).unwrap();
    let ws = harness.workspace_root().unwrap().to_path_buf();
    let mut cfg_pop = base_config(&ws);
    cfg_pop.state_db_override = Some(harness.db_path().unwrap().to_path_buf());
    harness
        .seed_run(&build_rich_graph(&ws, "run-ro-001", IsolationMode::InPlace))
        .unwrap();

    let ro_pop = StateQueryEngine::open_read_only(cfg_pop, provider).unwrap();
    match ro_pop
        .query(StateQuery::Status(StatusReq::default()))
        .unwrap()
    {
        StateQueryOutput::Status(s) => {
            assert_eq!(s.run.unwrap().run_id.as_str(), "run-ro-001");
            assert!(s.ready_nodes.contains(&"t1.build".to_owned()));
        }
        other => panic!("unexpected Status output: {other:?}"),
    }
    match ro_pop.query(StateQuery::Next(NextReq::default())).unwrap() {
        StateQueryOutput::Next(n) => {
            assert_eq!(n.ready_cursors, vec!["t1.build".to_owned()]);
            assert_eq!(n.waves, vec![vec!["t1".to_owned()], vec!["t2".to_owned()]]);
            assert_eq!(n.ready_gates.len(), 1);
            assert_eq!(n.ready_gates[0].cursor, "t1.build");
            assert_eq!(n.ready_gates[0].agent.as_deref(), Some("builder"));
            assert_eq!(
                n.ready_gates[0].mode,
                Some(acdd_state::workflow::RoleExecutionMode::Subagent)
            );
            assert_eq!(
                n.ready_gates[0].reuse.as_ref().map(|r| r.policy),
                Some(acdd_core::AgentReuseMode::OnReject)
            );
            assert!(n.ready_gates[0].guidance.is_some());
        }
        other => panic!("unexpected Next output: {other:?}"),
    }
    match ro_pop
        .query(StateQuery::Show(ShowReq {
            run: Some("run-ro-001".to_owned()),
            node: Some("t1.build".to_owned()),
            ..Default::default()
        }))
        .unwrap()
    {
        StateQueryOutput::Show(s) => {
            assert_eq!(s.run.run_id.as_str(), "run-ro-001");
            assert_eq!(s.node.unwrap().node_id.as_str(), "task:t1:build");
            assert!(s.context_preview.is_some());
        }
        other => panic!("unexpected Show output: {other:?}"),
    }
    match ro_pop
        .query(StateQuery::Observability(ObservabilityReq {
            include_prometheus: true,
        }))
        .unwrap()
    {
        StateQueryOutput::Observability(o) => {
            assert_eq!(o.snapshot.active_runs, 1);
            assert!(o
                .prometheus_text
                .as_deref()
                .is_some_and(|t| t.contains("acdd_runs_active 1")));
        }
        other => panic!("unexpected Observability output: {other:?}"),
    }
    let graph_before = harness
        .load_run_graph(&RunId::new("run-ro-001").unwrap())
        .unwrap()
        .unwrap();
    let rev_before = graph_before
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "task:t1:build")
        .map(|n| n.claim_revision)
        .unwrap_or(0);
    match ro_pop
        .query(StateQuery::Context(ContextReq {
            run: Some("run-ro-001".to_owned()),
            node: Some("t1.build".to_owned()),
            worker_id: None,
            detail: None,
        }))
        .unwrap()
    {
        StateQueryOutput::Context(c) => {
            assert_eq!(c.node_cursor.to_string(), "t1.build");
            assert!(!c.guidance.is_empty());
            assert!(c.contract.get("scope").is_some());
        }
        other => panic!("unexpected Context output: {other:?}"),
    }
    let graph_after = harness
        .load_run_graph(&RunId::new("run-ro-001").unwrap())
        .unwrap()
        .unwrap();
    let rev_after = graph_after
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == "task:t1:build")
        .map(|n| n.claim_revision)
        .unwrap_or(0);
    assert_eq!(rev_before, rev_after);
}
