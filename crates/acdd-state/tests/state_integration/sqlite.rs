use acdd_core::contracts::ids::{RunId, TaskRef};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::git::git_command;
use acdd_state::harness::RunHarness;
use acdd_state::machine::SyncPlan;
#[cfg(unix)]
use acdd_state::store::sqlite::write_exclusive_registration;
use acdd_state::store::sqlite::{
    load_run_graph_with_version, open_read_only_with_version, schema, SqliteBackendOptions,
    SqliteStateBackend, SqliteStateReader,
};
use acdd_state::store::traits::{exec_tx_with, StateBackend, StateReader, WaitTarget};
use acdd_state::types::{
    ListRunsReq, StoragePreconditions, TaskDependencyRecord, TerminalStatus, TransitionPlan,
};
use rusqlite::Connection;
use sha2::Digest;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use tempfile::TempDir;

#[test]
fn sqlite_v1_to_v2_migration_and_readonly_wal_without_shm() {
    let ws = TempDir::new().expect("tempdir");
    let db_dir = ws.path().join(".acdd");
    fs::create_dir_all(&db_dir).expect("create .acdd");
    let db_path = db_dir.join("state.sqlite");

    // 1. Seed a genuine schema v1 database without `runs.spec_id`, plus an active run row,
    //    and verify SqliteStateReader reads v1 cleanly without `no such column: spec_id`.
    {
        let mut conn = Connection::open(&db_path).expect("open v1 seed db");
        conn.execute_batch(schema::SCHEMA_V1_SQL)
            .expect("apply v1 sql");
        conn.execute(
            "INSERT INTO _sqlite_meta (id, schema_version, write_seq, last_backup_seq)
             VALUES (1, 1, 5, 0)",
            [],
        )
        .expect("seed meta v1");
        conn.execute(
            "INSERT INTO runs (
                run_id, run_name, workspace, profile_id, profile_json,
                spec_digest, is_ephemeral, isolation, worktree, trace_id, status, created_at
            ) VALUES (
                'run-v1-ro', 'run-v1-ro', '/tmp/ws', 'code', '{}',
                'digest-v1', 0, 'in_place', '/tmp/ws-v1', '0123456789abcdef0123456789abcdef', 'active', '2026-01-01T00:00:00Z'
            )",
            [],
        )
        .expect("seed v1 run row");
        let has_spec_id: bool = conn
            .prepare("PRAGMA table_info(runs)")
            .expect("pragma")
            .query_map([], |r| r.get::<_, String>(1))
            .expect("query")
            .filter_map(Result::ok)
            .any(|c| c == "spec_id");
        assert!(!has_spec_id, "v1 schema should not have runs.spec_id yet");
        let _ = &mut conn;
    }
    {
        let v1_reader = SqliteStateReader::new(&db_path);
        let v1_page = v1_reader
            .list_runs(&ListRunsReq {
                limit: 10,
                ..ListRunsReq::default()
            })
            .expect("v1 list_runs must succeed read-only");
        assert_eq!(v1_page.runs.len(), 1);
        assert_eq!(v1_page.runs[0].run_id.as_str(), "run-v1-ro");
        assert_eq!(v1_page.runs[0].spec_id, None);
        let v1_graph = v1_reader
            .load_run_graph(&RunId::new("run-v1-ro").expect("run_id"))
            .expect("v1 load_run_graph must succeed")
            .expect("v1 run present");
        assert_eq!(v1_graph.run.spec_id, None);
        let v1_by_wt = v1_reader
            .resolve_active_run_by_worktree("/tmp/ws-v1")
            .expect("v1 resolve_active_run_by_worktree must succeed")
            .expect("v1 run matched by worktree");
        assert_eq!(v1_by_wt.spec_id, None);

        // Clean up seeded v1 run row before v2 migration test below, and verify newer schema fails closed.
        let conn = Connection::open(&db_path).expect("reopen v1 seed");
        conn.execute("DELETE FROM runs WHERE run_id = 'run-v1-ro'", [])
            .expect("delete v1 seed row");
        conn.execute(
            "UPDATE _sqlite_meta SET schema_version = ?1 WHERE id = 1",
            [i64::from(schema::CURRENT_SCHEMA_VERSION + 1)],
        )
        .expect("bump schema_version to future");
        drop(conn);

        let future_err = v1_reader
            .list_runs(&ListRunsReq::default())
            .expect_err("future schema_version must fail closed on read-only open");
        assert_eq!(future_err.code, ErrorCode::StorageError);

        let conn = Connection::open(&db_path).expect("restore v1 version");
        conn.execute(
            "UPDATE _sqlite_meta SET schema_version = 1 WHERE id = 1",
            [],
        )
        .expect("reset schema_version to 1");
    }

    // 2. Open with SqliteStateBackend -> migrates v1 -> v3, persists and reads spec_id + attached_specs.
    {
        let backend = SqliteStateBackend::open(&db_path).expect("open backend migrates v1 -> v3");
        assert_eq!(
            backend.read_meta().expect("meta").schema_version,
            acdd_state::store::sqlite::schema::CURRENT_SCHEMA_VERSION
        );
        // Reopen is idempotent when schema is already at CURRENT_SCHEMA_VERSION.
        drop(backend);
        let backend = SqliteStateBackend::open(&db_path).expect("reopen idempotent v3");
        assert_eq!(
            backend.read_meta().expect("meta2").schema_version,
            acdd_state::store::sqlite::schema::CURRENT_SCHEMA_VERSION
        );

        backend
            .inspect_writer(|conn| {
                conn.execute(
                    "INSERT INTO runs (
                        run_id, run_name, workspace, profile_id, profile_json,
                        spec_digest, is_ephemeral, isolation, trace_id, status, created_at
                    ) VALUES (
                        'run-1', 'run-1', '/tmp/ws', 'code', '{}',
                        'digest-1', 0, 'in_place', '0123456789abcdef0123456789abcdef', 'active', '2026-01-01T00:00:00Z'
                    )",
                    [],
                )
                .map_err(|e| AcddError::new(ErrorCode::BackendConflict, e.to_string()))?;
                Ok(())
            })
            .expect("seed run row");

        exec_tx_with(&backend, |tx| {
            tx.update_run_spec_id(&RunId::new("run-1")?, Some("AC-V2-SPEC"))
        })
        .expect("update_run_spec_id");

        let loaded = backend
            .load_run_graph(&RunId::new("run-1").expect("run_id"))
            .expect("load_run_graph")
            .expect("run present");
        assert_eq!(
            loaded.run.spec_id.as_ref().map(|s| s.as_str()),
            Some("AC-V2-SPEC")
        );
    }

    // 3. Ensure SQLite is in WAL mode, remove any `-shm` sidecar, make path read-only on Unix,
    // and verify SqliteStateReader reads cleanly without mutating files or creating `-shm`.
    let shm_path = PathBuf::from(format!("{}-shm", db_path.display()));
    if shm_path.exists() {
        fs::remove_file(&shm_path).expect("remove shm");
    }
    assert!(!shm_path.exists());

    let reader = SqliteStateReader::new(&db_path);
    {
        #[cfg(unix)]
        let _perm_guard = {
            use std::os::unix::fs::PermissionsExt;
            struct PermGuard {
                dir: PathBuf,
                file: PathBuf,
            }
            impl Drop for PermGuard {
                #[expect(clippy::let_underscore_must_use, reason = "Drop cannot propagate")]
                fn drop(&mut self) {
                    let _ = fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o755));
                    let _ = fs::set_permissions(&self.file, fs::Permissions::from_mode(0o644));
                }
            }
            fs::set_permissions(&db_path, fs::Permissions::from_mode(0o444)).expect("ro file");
            fs::set_permissions(&db_dir, fs::Permissions::from_mode(0o555)).expect("ro dir");
            PermGuard {
                dir: db_dir.clone(),
                file: db_path.clone(),
            }
        };

        let before_bytes = fs::read(&db_path).expect("read db bytes before");
        let page = reader
            .list_runs(&ListRunsReq {
                limit: 10,
                ..ListRunsReq::default()
            })
            .expect("reader opens read-only WAL db without -shm");
        assert_eq!(page.runs.len(), 1);
        assert_eq!(
            page.runs[0].spec_id.as_ref().map(|s| s.as_str()),
            Some("AC-V2-SPEC")
        );
        assert!(!shm_path.exists(), "read-only path must not create -shm");
        assert_eq!(
            fs::read(&db_path).expect("read db bytes after"),
            before_bytes,
            "read-only open must not mutate db bytes"
        );
    }

    // 4. Non-empty `-wal` on a read-only path without `-shm` (where only `?immutable=1`
    //    would be possible) MUST fail closed instead of silently returning stale data.
    #[cfg(unix)]
    {
        let wal_path = PathBuf::from(format!("{}-wal", db_path.display()));
        fs::write(&wal_path, b"uncheckpointed-wal-frame-bytes").expect("write non-empty wal");

        use std::os::unix::fs::PermissionsExt;
        struct PermGuard {
            dir: PathBuf,
            file: PathBuf,
            wal: PathBuf,
        }
        impl Drop for PermGuard {
            #[expect(clippy::let_underscore_must_use, reason = "Drop cannot propagate")]
            fn drop(&mut self) {
                let _ = fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o755));
                let _ = fs::set_permissions(&self.file, fs::Permissions::from_mode(0o644));
                let _ = fs::remove_file(&self.wal);
            }
        }
        fs::set_permissions(&db_path, fs::Permissions::from_mode(0o444)).expect("ro file");
        fs::set_permissions(&db_dir, fs::Permissions::from_mode(0o555)).expect("ro dir");
        let _perm_guard_wal = PermGuard {
            dir: db_dir.clone(),
            file: db_path.clone(),
            wal: wal_path.clone(),
        };

        let wal_err = reader
            .list_runs(&ListRunsReq {
                limit: 10,
                ..ListRunsReq::default()
            })
            .expect_err("non-empty WAL on immutable read-only path must fail closed");
        assert_eq!(wal_err.code, ErrorCode::BackendConflict);
    }

    // 5. Writer open MUST reject a newer-schema DB (`PRAGMA user_version > CURRENT_SCHEMA_VERSION`)
    //    BEFORE issuing `PRAGMA journal_mode = WAL` or mutating the database file.
    {
        let future_db = db_dir.join("future-user-version.sqlite");
        {
            let seed = Connection::open(&future_db).expect("seed future db");
            seed.execute_batch(&format!(
                "PRAGMA journal_mode = DELETE; PRAGMA user_version = {};",
                schema::CURRENT_SCHEMA_VERSION + 1
            ))
            .expect("set future user_version");
            seed.execute("CREATE TABLE sentinel(x INTEGER)", [])
                .expect("create sentinel");
        }
        let bytes_before = fs::read(&future_db).expect("read future db before");
        let err = match SqliteStateBackend::open(&future_db) {
            Ok(_) => panic!("writer open on newer user_version must fail closed"),
            Err(err) => err,
        };
        assert_eq!(err.code, ErrorCode::BackendConflict);
        assert_eq!(
            fs::read(&future_db).expect("read future db after"),
            bytes_before,
            "writer open must not mutate newer-schema DB bytes before rejecting"
        );
        assert!(!PathBuf::from(format!("{}-wal", future_db.display())).exists());
        assert!(!PathBuf::from(format!("{}-shm", future_db.display())).exists());
    }

    // 6. #8 Backup restore reconciliation boundaries + #17/#18 apply_sync_plan + #21 atomic read tx.
    {
        let git_ws = ws.path().join("backup-scope-repo");
        fs::create_dir_all(git_ws.join("docs/milestones/archive")).unwrap();
        fs::create_dir_all(git_ws.join("docs/plans/archive")).unwrap();
        for args in [
            vec!["init"],
            vec!["config", "user.email", "test@example.com"],
            vec!["config", "user.name", "Test"],
        ] {
            assert!(git_command(&git_ws, &args).unwrap().status.success());
        }
        fs::write(
            git_ws.join("docs/plans/archive/AC-101.md"),
            "---\nid: AC-101\ntitle: Other Collection\nstatus: completed\n---\n",
        )
        .unwrap();
        fs::write(
            git_ws.join("docs/milestones/archive/AC-103.md"),
            "---\nid: AC-999\ntitle: Mismatched Spec ID\nstatus: completed\n---\n",
        )
        .unwrap();
        for args in [vec!["add", "."], vec!["commit", "-m", "seed head"]] {
            assert!(git_command(&git_ws, &args).unwrap().status.success());
        }
        // Uncommitted working-tree archive must NOT be trusted in a Git repo.
        fs::write(
            git_ws.join("docs/milestones/archive/AC-102.md"),
            "---\nid: AC-102\ntitle: Uncommitted Disk\nstatus: completed\n---\n",
        )
        .unwrap();
        // Branch-only committed archive on `milestone/AC-104` MUST reconcile when `row.branch` matches.
        assert!(
            git_command(&git_ws, &["checkout", "-b", "milestone/AC-104"])
                .unwrap()
                .status
                .success()
        );
        fs::write(
            git_ws.join("docs/milestones/archive/AC-104.md"),
            "---\nid: AC-104\ntitle: Branch Archive\nstatus: completed\n---\n",
        )
        .unwrap();
        assert!(
            git_command(&git_ws, &["add", "docs/milestones/archive/AC-104.md"])
                .unwrap()
                .status
                .success()
        );
        assert!(git_command(&git_ws, &["commit", "-m", "branch archive"])
            .unwrap()
            .status
            .success());
        assert!(git_command(&git_ws, &["checkout", "-"])
            .unwrap()
            .status
            .success());

        let b_db = git_ws.join(".acdd/state.sqlite");
        let b_bak = git_ws.join(".git/acdd");
        let b_opts = SqliteBackendOptions {
            db_path: b_db.clone(),
            backup_dir: Some(b_bak),
            workspace_root: Some(git_ws.clone()),
            spec_collection_paths: vec!["docs/milestones".to_owned(), "docs/plans".to_owned()],
            spec_collections: std::collections::BTreeMap::new(),
            is_custom_db: false,
        };
        let b_backend = SqliteStateBackend::open_with_options(b_opts.clone()).unwrap();
        let mut r101 = RunHarness::build_sample_graph(
            "run-101",
            "AC-101",
            git_ws.to_str().unwrap(),
            None,
            &["T1"],
        )
        .unwrap();
        r101.run.spec_path = Some("docs/milestones/AC-101.md".to_owned());
        r101.run.spec_id = Some(acdd_core::contracts::ids::SpecId::new("AC-101").unwrap());
        let mut r102 = RunHarness::build_sample_graph(
            "run-102",
            "AC-102",
            git_ws.to_str().unwrap(),
            None,
            &["T1"],
        )
        .unwrap();
        r102.run.spec_path = Some("docs/milestones/AC-102.md".to_owned());
        r102.run.spec_id = Some(acdd_core::contracts::ids::SpecId::new("AC-102").unwrap());
        let mut r103 = RunHarness::build_sample_graph(
            "run-103",
            "AC-103",
            git_ws.to_str().unwrap(),
            None,
            &["T1"],
        )
        .unwrap();
        r103.run.spec_path = Some("docs/milestones/AC-103.md".to_owned());
        r103.run.spec_id = Some(acdd_core::contracts::ids::SpecId::new("AC-103").unwrap());
        let mut r104 = RunHarness::build_sample_graph(
            "run-104",
            "AC-104",
            git_ws.to_str().unwrap(),
            None,
            &["T1"],
        )
        .unwrap();
        r104.run.spec_path = Some("docs/milestones/AC-104.md".to_owned());
        r104.run.spec_id = Some(acdd_core::contracts::ids::SpecId::new("AC-104").unwrap());
        r104.run.branch = Some("milestone/AC-104".to_owned());

        // Test #17/#18 apply_sync_plan removes dependencies and updates seq_order in SQLite.
        r101.dependencies.push(TaskDependencyRecord {
            run_id: r101.run.run_id.clone(),
            task_ref: TaskRef::new("T1").unwrap(),
            depends_on_workspace: "/ext".to_owned(),
            depends_on_run_id: RunId::new("ext-run").unwrap(),
            depends_on_ref: acdd_core::contracts::ids::DepTaskTarget::Task(
                TaskRef::new("E1").unwrap(),
            ),
            satisfied: false,
        });
        b_backend
            .exec_tx(|tx| {
                tx.insert_run_graph(&r101)?;
                tx.insert_run_graph(&r102)?;
                tx.insert_run_graph(&r103)?;
                tx.insert_run_graph(&r104)
            })
            .unwrap();

        let sync_plan = SyncPlan {
            transition: TransitionPlan {
                preconditions: StoragePreconditions {
                    expected_run_generation: 1,
                    expected_node_versions: Vec::new(),
                    expected_claim_revision: None,
                    expected_contract_revision: None,
                    expected_worker_id: None,
                    required_predecessor_trees: Vec::new(),
                },
                bump_run_generation: true,
                new_run_status: None,
                new_root_cycle_count: None,
                completed_at: None,
                node_patches: Vec::new(),
                dependency_patches: Vec::new(),
                claim_patches: Vec::new(),
                new_artifacts: Vec::new(),
                new_blackboard: Vec::new(),
                blackboard_patches: Vec::new(),
                new_subtasks: Vec::new(),
            },
            added_nodes: Vec::new(),
            added_dependencies: Vec::new(),
            removed_dependencies: r101.dependencies.clone(),
            seq_order_updates: vec![("task:T1".to_owned(), 9)],
            spec_digest: "synced-digest".to_owned(),
        };
        b_backend
            .exec_tx(|tx| tx.apply_sync_plan(&r101.run.run_id, &sync_plan, None))
            .unwrap();
        let r101_after = b_backend.load_run_graph(&r101.run.run_id).unwrap().unwrap();
        assert!(r101_after.dependencies.is_empty());
        assert_eq!(
            r101_after
                .nodes
                .iter()
                .find(|n| n.node_id.as_str() == "task:T1")
                .unwrap()
                .seq_order,
            9
        );

        // Verify #21 atomic BEGIN DEFERRED / ROLLBACK read snapshot under interleaved writer DELETE.
        {
            let (ro_conn, sv) = open_read_only_with_version(&b_db).unwrap().unwrap();
            let deleted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let deleted_hook = std::sync::Arc::clone(&deleted);
            let db_hook = b_db.clone();
            ro_conn.authorizer(Some(move |ctx: rusqlite::hooks::AuthContext<'_>| {
                if let rusqlite::hooks::AuthAction::Read { table_name, .. } = ctx.action {
                    if table_name == "gate_nodes"
                        && !deleted_hook.swap(true, std::sync::atomic::Ordering::SeqCst)
                    {
                        #[expect(
                            clippy::let_underscore_must_use,
                            reason = "outcome asserted below"
                        )]
                        if let Ok(wconn) = Connection::open(&db_hook) {
                            let _ = wconn.execute_batch(
                                "PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;",
                            );
                            let _ = wconn.execute("DELETE FROM runs WHERE run_id = 'run-101'", []);
                        }
                    }
                }
                rusqlite::hooks::Authorization::Allow
            }));
            let snap_during_delete =
                load_run_graph_with_version(&ro_conn, &RunId::new("run-101").unwrap(), sv)
                    .unwrap()
                    .expect("snapshot should remain atomic across interleaved DELETE");
            assert!(deleted.load(std::sync::atomic::Ordering::SeqCst));
            assert!(!snap_during_delete.nodes.is_empty());
            assert!(ro_conn.is_autocommit(), "read tx must roll back on exit");
            assert!(b_backend
                .load_run_graph(&r101.run.run_id)
                .unwrap()
                .is_none());
            // Re-insert r101 cleanly for restore test below.
            b_backend.exec_tx(|tx| tx.insert_run_graph(&r101)).unwrap();
        }

        b_backend.after_commit_maintenance().unwrap();
        drop(b_backend);

        let b_restored = reset_sqlite_and_reopen(&git_ws, &b_db, b_opts);
        assert!(b_restored
            .load_run_graph(&RunId::new("run-101").unwrap())
            .unwrap()
            .is_some());
        assert!(b_restored
            .load_run_graph(&RunId::new("run-102").unwrap())
            .unwrap()
            .is_some());
        assert!(b_restored
            .load_run_graph(&RunId::new("run-103").unwrap())
            .unwrap()
            .is_some());
        assert!(b_restored
            .load_run_graph(&RunId::new("run-104").unwrap())
            .unwrap()
            .is_none());
        let tomb_104 = b_restored
            .load_tombstone(&RunId::new("run-104").unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(tomb_104.terminal_status, TerminalStatus::Completed);
        assert!(tomb_104.closed_commit.is_some());
    }
}

#[test]
fn v5_to_v6_migration_fk_restore_and_readonly_compat() {
    use acdd_state::store::sqlite::migrations::{ensure_schema, migrate_up_to, read_meta};
    use acdd_state::types::NodeKind;
    use rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE as NO_CKPT;
    let q = |c: &Connection, sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    let ver = |c: &Connection| read_meta(c).unwrap().schema_version;
    let open_fk = |p: &std::path::Path| {
        let c = Connection::open(p).unwrap();
        c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        c
    };
    let seed = |p: &std::path::Path, bad: bool| {
        let mut c = open_fk(p);
        migrate_up_to(&mut c, 5).unwrap();
        let sql = r#"INSERT INTO runs (run_id,run_name,collection,workspace,profile_id,profile_json,spec_path,spec_digest,is_ephemeral,isolation,worktree,trace_id,status,generation,created_at) VALUES ('run-v5','v5',NULL,'/r','code','{}',NULL,'d',0,'worktree','/r/.wt','0123456789abcdef0123456789abcdef','active',1,'2026-01-01T00:00:00Z');
INSERT INTO gate_nodes (run_id,node_id,parent_id,kind,task_ref,gate_id,seq_order,status,isolation,max_attempts,claim_revision,worker_id,scope_json) VALUES ('run-v5','tasks#0',NULL,'container',NULL,'tasks',0,'in_progress','worktree',1,0,NULL,'[]'),('run-v5','task:t1','tasks#0','task','t1','__task__',1,'in_progress','worktree',3,0,NULL,'["src/**"]'),('run-v5','task:t1:build','task:t1','task_gate','t1','build',2,'completed','worktree',3,1,'w1','["src/**"]'),('run-v5','root:handoff',NULL,'root_gate',NULL,'handoff',3,'pending','in_place',1,0,NULL,'[]');
INSERT INTO subtasks VALUES ('run-v5','task:t1','s1',0,'step','completed','done','2026-01-01T00:00:00Z');
INSERT INTO gate_claims (run_id,node_id,claim_revision,worker_id,worktree,span_id,claim_tree,claimed_at,ended_at,outcome) VALUES ('run-v5','task:t1:build',1,'w1','/wt','0123456789abcdef','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','2026-01-01T00:00:00Z','2026-01-01T00:01:00Z','passed');
INSERT INTO gate_traces (run_id,node_id,claim_revision,contract_revision,execution_digest,command_id,status,candidate_tree_before,candidate_tree_after,log_relpath,started_at,finished_at) VALUES ('run-v5','task:t1:build',1,1,'dig','lint.fast','passed','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','l.log','2026-01-01T00:00:00Z','2026-01-01T00:00:30Z');
INSERT INTO gate_artifacts (run_id,node_id,claim_revision,kind,payload_json,snapshot_commit,created_at) VALUES ('run-v5','task:t1:build',1,'proof','{"ok":true}',NULL,'2026-01-01T00:01:00Z');"#;
        c.execute_batch(sql).unwrap();
        if bad {
            let b = "PRAGMA foreign_keys=OFF;INSERT INTO subtasks VALUES ('run-v5','x','b',0,'o','pending',NULL,'2026-01-01T00:00:00Z');PRAGMA foreign_keys=ON;";
            c.execute_batch(b).unwrap();
        }
    };
    let d = crate::state_integration::common::make_temp_dir("mig-v6");
    let p = |s| d.path().join(s);
    let (ro, mig_p, bad_p, wal_p) = (p("r"), p("m"), p("b"), p("r-wal"));
    seed(&ro, false);
    fs::copy(&ro, &mig_p).unwrap();
    seed(&bad_p, true);
    {
        let w = Connection::open(&ro).unwrap();
        let ws =
            "PRAGMA journal_mode=WAL;PRAGMA wal_autocheckpoint=0;UPDATE runs SET generation=2;";
        w.execute_batch(ws).unwrap();
        w.set_db_config(NO_CKPT, true).unwrap();
    }
    #[expect(clippy::let_underscore_must_use, reason = "SHM may be absent")]
    let _ = fs::remove_file(p("r-shm"));
    let (ro_b, wal_l) = (fs::read(&ro).unwrap(), fs::metadata(&wal_p).unwrap().len());
    assert!(wal_l > 0);
    let snap = SqliteStateReader::new(&ro)
        .load_run_graph(&RunId::new("run-v5").unwrap())
        .unwrap()
        .unwrap();
    let shards = snap.nodes.iter().filter(|n| n.is_shard_root()).count();
    let gates = snap
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Gate)
        .count();
    assert_eq!((snap.run.generation, shards, gates), (2, 1, 2));
    assert_eq!(
        snap.traces
            .first()
            .and_then(|t| t.command_id.as_ref().map(|c| c.as_str())),
        Some("lint.fast")
    );
    assert_eq!(fs::read(&ro).unwrap(), ro_b);
    assert_eq!(fs::metadata(&wal_p).unwrap().len(), wal_l);
    assert_eq!(ver(&Connection::open(&ro).unwrap()), 5);
    let mut mig = open_fk(&mig_p);
    ensure_schema(&mut mig).unwrap();
    assert_eq!((ver(&mig), q(&mig, "PRAGMA foreign_keys")), (6, 1));
    for t in ["subtasks", "gate_claims", "gate_traces", "gate_artifacts"] {
        assert_eq!(q(&mig, &format!("SELECT COUNT(*) FROM {t}")), 1, "{t}");
    }
    let ks = "SELECT kind FROM gate_nodes WHERE node_id='task:t1:build'";
    assert_eq!(
        mig.query_row(ks, [], |r| r.get::<_, String>(0)).unwrap(),
        "gate"
    );
    let mut bad = open_fk(&bad_p);
    let err = ensure_schema(&mut bad).unwrap_err();
    assert_eq!(
        (err.code, ver(&bad), q(&bad, "PRAGMA foreign_keys")),
        (ErrorCode::StorageError, 5, 1)
    );
}

fn commit_noop(backend: &SqliteStateBackend) {
    exec_tx_with(backend, |_tx| Ok(())).expect("noop commit");
}

fn subdirs(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    out.sort();
    out
}

#[cfg(unix)]
#[test]
fn waiters_confine_to_owning_db_reject_symlinks_and_publish_atomically() {
    let tmp = TempDir::new().expect("tempdir");
    let db_a = tmp.path().join("a.sqlite");
    let db_b = tmp.path().join("b.sqlite");
    let backend_a = SqliteStateBackend::open(&db_a).unwrap();
    let backend_b = SqliteStateBackend::open(&db_b).unwrap();

    let waiter_a = SqliteStateReader::new(&db_a).subscribe_wait(WaitTarget::AnyStateChange);
    let waiters_root = tmp.path().canonicalize().unwrap().join("waiters");
    let dir_a = subdirs(&waiters_root).pop().expect("waiter a registered");
    let waiter_b = SqliteStateReader::new(&db_b).subscribe_wait(WaitTarget::AnyStateChange);
    assert_eq!(
        subdirs(&waiters_root).len(),
        2,
        "distinct DBs in same dir must isolate waiters"
    );
    drop(waiter_b);

    // Unrelated commit on db_b must NOT signal db_a's waiter; a matching commit on db_a does.
    commit_noop(&backend_b);
    assert!(!waiter_a.wait(Duration::from_millis(20)));
    commit_noop(&backend_a);
    assert!(waiter_a.wait(Duration::from_millis(100)));
    drop(waiter_a);

    // Atomic publish: `.tmp-*.json` is never read/deleted as a live registration.
    let tmp_reg = dir_a.join(".tmp-999999-1.json");
    fs::write(&tmp_reg, b"{partial").unwrap();
    commit_noop(&backend_a);
    assert!(
        tmp_reg.exists(),
        "partial .tmp registration must not be deleted"
    );

    // Symlinked waiter dirs are refused: no registration is published through the link.
    let sym_dir = tmp.path().join("sym_parent");
    let real_target = tmp.path().join("real_target");
    fs::create_dir_all(&sym_dir).unwrap();
    fs::create_dir_all(&real_target).unwrap();
    std::os::unix::fs::symlink(&real_target, sym_dir.join("waiters")).unwrap();
    let db_sym = sym_dir.join("s.sqlite");
    let backend_sym = SqliteStateBackend::open(&db_sym).unwrap();
    let _sym_waiter = SqliteStateReader::new(&db_sym).subscribe_wait(WaitTarget::AnyStateChange);
    assert!(
        subdirs(&real_target).is_empty(),
        "waiter registration must not follow a symlinked waiters dir"
    );

    // Sender-side ancestor symlink rejection: a detached registration under a symlinked
    // `waiters` ancestor must neither be signaled nor deleted by a commit.
    let sym_key = db_sym.canonicalize().unwrap();
    let sym_hash = hex::encode(&sha2::Sha256::digest(sym_key.to_string_lossy().as_bytes())[..4]);
    let detached_db_dir = real_target.join(&sym_hash);
    fs::create_dir_all(&detached_db_dir).unwrap();
    let sock_path = PathBuf::from(format!(
        "/tmp/acdd-w-{sym_hash}-{}-symtest.sock",
        std::process::id()
    ));
    #[expect(clippy::let_underscore_must_use, reason = "socket may be absent")]
    let _ = fs::remove_file(&sock_path);
    let recv_sock = std::os::unix::net::UnixDatagram::bind(&sock_path).unwrap();
    recv_sock
        .set_read_timeout(Some(Duration::from_millis(30)))
        .unwrap();
    let stale_reg = detached_db_dir.join("999999-1.json");
    let reg_bytes = serde_json::to_vec(&serde_json::json!({
        "pid": std::process::id().saturating_add(1),
        "db_hash": sym_hash,
        "sock": sock_path,
        "target": WaitTarget::AnyStateChange,
    }))
    .unwrap();
    fs::write(&stale_reg, &reg_bytes).unwrap();
    commit_noop(&backend_sym);
    let mut buf = [0u8; 8];
    assert!(
        recv_sock.recv(&mut buf).is_err(),
        "commit must not follow symlinked waiters ancestor"
    );
    assert!(
        stale_reg.exists(),
        "commit must not delete files under symlinked waiters ancestor"
    );
    drop(recv_sock);
    fs::remove_file(&sock_path).unwrap();
}

#[cfg(unix)]
#[test]
fn exclusive_registration_refuses_preexisting_temp_symlink() {
    let tmp = TempDir::new().expect("tempdir");
    let dir = tmp.path();
    let trap_target = dir.join("trap.json");
    std::os::unix::fs::symlink(&trap_target, dir.join("excl.json")).unwrap();
    assert!(
        write_exclusive_registration(dir, "excl.json", b"{}").is_none(),
        "write_exclusive_registration must refuse preexisting final symlink"
    );
    assert!(!trap_target.exists());
}

#[cfg(unix)]
fn reset_sqlite_and_reopen(
    ws: &std::path::Path,
    db_path: &std::path::Path,
    opts: acdd_state::store::sqlite::SqliteBackendOptions,
) -> acdd_state::store::sqlite::SqliteStateBackend {
    fs::remove_file(db_path).unwrap();
    #[expect(clippy::let_underscore_must_use, reason = "WAL may be absent")]
    let _ = fs::remove_file(ws.join(".acdd/state.sqlite-wal"));
    #[expect(clippy::let_underscore_must_use, reason = "SHM may be absent")]
    let _ = fs::remove_file(ws.join(".acdd/state.sqlite-shm"));
    RunHarness::open_sqlite_with_archive_reconciler(opts).unwrap()
}

#[cfg(unix)]
#[test]
fn disk_security_read_only_zero_create_and_backup_reconciliation_matrix() {
    use acdd_state::types::{BlackboardRecord, BlackboardStatus, BlackboardTopic};
    use std::collections::BTreeMap;
    use std::os::unix::fs::symlink;

    let tmp = tempfile::Builder::new()
        .prefix("acdd-state-disk-matrix-")
        .tempdir()
        .unwrap();
    let tmp_path = tmp.path().to_path_buf();
    {
        let root = tmp.path();

        // 1. Read-only zero-create behavior (`modules.state: false` / read-only safety)
        let missing_db = root.join("never-created/.acdd/state.sqlite");
        let ro_missing = SqliteStateReader::new(&missing_db);
        assert!(ro_missing
            .load_run_graph(&RunId::new("run-1").unwrap())
            .unwrap()
            .is_none());
        assert_eq!(
            ro_missing
                .list_runs(&ListRunsReq::default())
                .unwrap()
                .total_runs,
            0
        );
        assert_eq!(ro_missing.observability_snapshot().unwrap().active_runs, 0);
        assert!(!missing_db.exists());
        assert!(!root.join("never-created").exists());

        // 2. SQLITE_OPEN_NOFOLLOW + symlink guard on file and ancestor dir
        let real_dir = root.join("real");
        fs::create_dir_all(&real_dir).unwrap();
        let real_db = real_dir.join("state.sqlite");
        let _seeded = SqliteStateBackend::open(&real_db).unwrap();

        let link_file = root.join("alias.sqlite");
        symlink(&real_db, &link_file).unwrap();
        assert!(SqliteStateReader::new(&link_file)
            .observability_snapshot()
            .is_err());
        assert!(SqliteStateBackend::open(&link_file).is_err());

        let link_dir = root.join("alias_dir");
        symlink(&real_dir, &link_dir).unwrap();
        assert!(SqliteStateReader::new(link_dir.join("state.sqlite"))
            .observability_snapshot()
            .is_err());
        assert!(SqliteStateBackend::open(link_dir.join("state.sqlite")).is_err());

        // 3. Git-backed workspace with backup + archive restore reconciliation
        let ws = root.join("repo");
        fs::create_dir_all(ws.join("docs/milestones/archive")).unwrap();
        assert!(git_command(&ws, &["init"]).unwrap().status.success());
        assert!(
            git_command(&ws, &["config", "user.email", "test@example.com"])
                .unwrap()
                .status
                .success()
        );
        assert!(git_command(&ws, &["config", "user.name", "Test"])
            .unwrap()
            .status
            .success());
        let archived_spec = "docs/milestones/archive/AC-010-done.md";
        fs::write(
            ws.join(archived_spec),
            "---\nid: AC-010\ntitle: Done Run\nstatus: completed\n---\n",
        )
        .unwrap();
        assert!(git_command(&ws, &["add", archived_spec])
            .unwrap()
            .status
            .success());
        assert!(git_command(&ws, &["commit", "-m", "commit archived spec"])
            .unwrap()
            .status
            .success());

        let db_path = ws.join(".acdd/state.sqlite");
        let backup_dir = ws.join(".git/acdd");
        let opts = SqliteBackendOptions {
            db_path: db_path.clone(),
            backup_dir: Some(backup_dir.clone()),
            workspace_root: Some(ws.clone()),
            spec_collection_paths: vec!["docs/milestones".to_owned()],
            spec_collections: BTreeMap::new(),
            is_custom_db: false,
        };

        let backend = SqliteStateBackend::open_with_options(opts.clone()).unwrap();
        // Verify PRAGMAs on both writer and read-only reader
        backend
            .inspect_writer(|conn| {
                let fk: i64 = conn
                    .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
                    .unwrap();
                let jm: String = conn
                    .query_row("PRAGMA journal_mode", [], |r| r.get(0))
                    .unwrap();
                let sync: i64 = conn
                    .query_row("PRAGMA synchronous", [], |r| r.get(0))
                    .unwrap();
                assert_eq!(fk, 1);
                assert_eq!(jm.to_ascii_lowercase(), "wal");
                assert_eq!(sync, 1); // NORMAL
                Ok(())
            })
            .unwrap();
        backend
            .inspect_read_only(|conn| {
                let qo: i64 = conn
                    .query_row("PRAGMA query_only", [], |r| r.get(0))
                    .unwrap();
                let fk: i64 = conn
                    .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
                    .unwrap();
                assert_eq!(qo, 1);
                assert_eq!(fk, 1);
                Ok(())
            })
            .unwrap();

        let mut g_done = RunHarness::build_sample_graph(
            "run-010",
            "AC-010-done",
            ws.to_str().unwrap(),
            None,
            &["T1"],
        )
        .unwrap();
        g_done.run.spec_path = Some("docs/milestones/AC-010-done.md".to_owned());

        let mut g_active = RunHarness::build_sample_graph(
            "run-011",
            "AC-011-live",
            ws.to_str().unwrap(),
            None,
            &["T1"],
        )
        .unwrap();
        g_active.run.spec_path = Some("docs/milestones/AC-011-live.md".to_owned());

        backend
            .exec_tx(|tx| {
                tx.insert_run_graph(&g_done)?;
                tx.insert_run_graph(&g_active)
            })
            .unwrap();
        backend.after_commit_maintenance().unwrap();
        let bak_path = backup_dir.join("state.bak.sqlite");
        assert!(bak_path.exists());
        assert!(backup_dir.join("backup.lock").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&db_path, &bak_path] {
                assert_eq!(
                    fs::metadata(p).unwrap().permissions().mode() & 0o777,
                    0o600,
                    "expected 0o600 on {}",
                    p.display()
                );
            }
        }
        let writer_trusted: i64 = backend
            .inspect_writer(|c| {
                c.query_row("PRAGMA trusted_schema", [], |r| r.get(0))
                    .map_err(|e| {
                        acdd_core::errors::AcddError::new(ErrorCode::StorageError, e.to_string())
                    })
            })
            .unwrap();
        assert_eq!(writer_trusted, 0);
        let meta_after_backup = backend.read_meta().unwrap();
        assert_eq!(meta_after_backup.write_seq, 2);
        assert_eq!(meta_after_backup.last_backup_seq, 2);

        // Non-significant trace write advances write_seq without forcing backup
        backend
            .exec_tx(|tx| {
                tx.insert_blackboard(&BlackboardRecord {
                    id: None,
                    run_id: RunId::new("run-011").unwrap(),
                    node_id: None,
                    recipient_node_id: None,
                    subtask_ref: None,
                    gate: None,
                    author: "tester".to_owned(),
                    topic: BlackboardTopic::Notes,
                    status: BlackboardStatus::Open,
                    payload: "ping".to_owned(),
                    created_at: "2026-11-17T10:04:00.000Z".to_owned(),
                    mentions: Vec::new(),
                    thread_id: None,
                    seq: 0,
                })?;
                Ok(())
            })
            .unwrap();
        backend.after_commit_maintenance().unwrap();
        let meta_after_note = backend.read_meta().unwrap();
        assert_eq!(meta_after_note.write_seq, 3);
        assert_eq!(meta_after_note.last_backup_seq, 2);

        // Significant TransitionPlan (bump_run_generation = true) must trigger SQLite backup
        backend
            .exec_tx(|tx| {
                tx.apply_transition_plan(
                    &RunId::new("run-011").unwrap(),
                    &TransitionPlan::new(StoragePreconditions {
                        expected_run_generation: g_active.run.generation,
                        expected_node_versions: Vec::new(),
                        expected_claim_revision: None,
                        expected_contract_revision: None,
                        expected_worker_id: None,
                        required_predecessor_trees: Vec::new(),
                    }),
                )
            })
            .unwrap();
        backend.after_commit_maintenance().unwrap();
        let meta_after_plan = backend.read_meta().unwrap();
        assert_eq!(meta_after_plan.write_seq, 4);
        assert_eq!(meta_after_plan.last_backup_seq, 4);
        let mut s = TransitionPlan::new(StoragePreconditions {
            expected_run_generation: g_active.run.generation + 1,
            expected_node_versions: Vec::new(),
            expected_claim_revision: None,
            expected_contract_revision: None,
            expected_worker_id: None,
            required_predecessor_trees: Vec::new(),
        });
        s.bump_run_generation = false;
        s.new_run_status = Some(acdd_state::types::RunStatus::Active);
        backend
            .exec_tx(|tx| tx.apply_transition_plan(&RunId::new("run-011").unwrap(), &s))
            .unwrap();
        backend.after_commit_maintenance().unwrap();
        assert_eq!(backend.read_meta().unwrap().last_backup_seq, 5);
        drop(backend);

        // Simulate state.sqlite loss (including WAL/SHM sidecars), reopen -> restore + archive reconciliation
        let restored = reset_sqlite_and_reopen(&ws, &db_path, opts);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&db_path).unwrap().permissions().mode() & 0o777,
                0o600,
                "expected 0o600 on restored state.sqlite"
            );
        }
        let restored_trusted: i64 = restored
            .inspect_writer(|c| {
                c.query_row("PRAGMA trusted_schema", [], |r| r.get(0))
                    .map_err(|e| {
                        acdd_core::errors::AcddError::new(ErrorCode::StorageError, e.to_string())
                    })
            })
            .unwrap();
        assert_eq!(restored_trusted, 0);
        let done_id = RunId::new("run-010").unwrap();
        let live_id = RunId::new("run-011").unwrap();
        assert!(restored.load_run_graph(&done_id).unwrap().is_none());
        let tomb = restored.load_tombstone(&done_id).unwrap().unwrap();
        assert_eq!(tomb.terminal_status, TerminalStatus::Completed);
        assert_eq!(tomb.archive_path.as_deref(), Some(archived_spec));
        assert!(restored.load_run_graph(&live_id).unwrap().is_some());
    }
    drop(tmp);
    assert!(
        !tmp_path.exists(),
        "scoped temp dir must be cleaned up: {}",
        tmp_path.display()
    );
}
