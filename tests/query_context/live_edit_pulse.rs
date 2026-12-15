use crate::common::Workspace;
use crate::{reader, writer};
use acdd_core::lint::{
    ArchRuleKind, ArchRuleSpec, ArchitectureConfig, AstPatternSpec, CommonSettings, LintSeverity,
    ZoneSelector,
};
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::platform::lock::acquire_exclusive_bounded;
use acdd_index::db::cache::exclusive_lock;
use acdd_index::db::lint::edit_pulse::types::EditPulseFinding;
use acdd_index::db::LockedCodeMapSession;
use acdd_index::db::{evaluate_edit_pulse, lint::EditPulseRequest};
use acdd_index::typed_facts::{decode_statement_skeleton_tuples, decode_statement_skeletons};
use rusqlite::Connection;
#[cfg(unix)]
use std::ffi::CString;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn encode_v1_skeletons_from_v2(v2_blob: &[u8]) -> Vec<u8> {
    let tuples = decode_statement_skeleton_tuples(v2_blob).expect("v2 skeleton blob");
    let mut out = Vec::from(b"ACDD-STMT-SKELETONS\0\x01".as_slice());
    out.extend_from_slice(&u32::try_from(tuples.len()).unwrap().to_le_bytes());
    for (node_id, stmts) in tuples {
        out.extend_from_slice(&u32::try_from(node_id.len()).unwrap().to_le_bytes());
        out.extend_from_slice(node_id.as_bytes());
        out.extend_from_slice(&u32::try_from(stmts.len()).unwrap().to_le_bytes());
        for s in stmts {
            out.extend_from_slice(&s.skeleton_hash.to_le_bytes());
        }
    }
    out
}

const OMITTED_LINT_KINDS: &[&str] = &[
    "dead_tails",
    "dangling_calls",
    "cycles",
    "forbid_cycles",
    "must_implement",
    "boundary_entry",
];

#[cfg(unix)]
struct PermissionGuard {
    path: PathBuf,
    prev_mode: u32,
}

#[cfg(unix)]
impl PermissionGuard {
    fn chmod(path: &Path, mode: u32) -> std::io::Result<Self> {
        let prev_mode = fs::metadata(path)?.permissions().mode();
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
        Ok(Self {
            path: path.to_path_buf(),
            prev_mode,
        })
    }
}

#[cfg(unix)]
impl Drop for PermissionGuard {
    fn drop(&mut self) {
        if let Err(error) =
            fs::set_permissions(&self.path, fs::Permissions::from_mode(self.prev_mode))
        {
            if !std::thread::panicking() {
                panic!("could not restore {}: {error}", self.path.display());
            }
        }
    }
}

#[cfg(unix)]
fn create_fifo(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    crate::common::remove_file_if_exists(path);
    let c_path = CString::new(path.to_str().expect("utf8 fifo path")).unwrap();
    let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    assert_eq!(rc, 0, "mkfifo failed for {}", path.display());
}

fn rule(
    id: &str,
    severity: LintSeverity,
    kind: ArchRuleKind,
    from: Option<ZoneSelector>,
    to: Option<ZoneSelector>,
) -> ArchRuleSpec {
    ArchRuleSpec {
        id: id.into(),
        common: CommonSettings {
            severity: Some(severity),
            ..Default::default()
        },
        kind,
        from,
        to,
        owner_paths: vec![],
        entrypoints: vec![],
        zones: vec![],
        depth: None,
        edge_kinds: vec![],
        confidences: vec![],
        ast_pattern: None,
        include_tests: false,
        message: Some(id.into()),
        fix: None,
        examples: None,
    }
}

fn zone_paths(paths: &[&str]) -> ZoneSelector {
    ZoneSelector {
        paths: paths.iter().map(|p| (*p).into()).collect(),
        ..Default::default()
    }
}

fn seeded_lib_workspace(extra_files: &[(&str, &str)]) -> Workspace {
    let ws = Workspace::new();
    let mut mod_decls = String::new();
    for i in 1..=14 {
        let name = format!("m{i:02}");
        mod_decls.push_str(&format!("pub mod {name};\n"));
        ws.write(
            format!("src/{name}.rs"),
            &format!("pub fn f_{name}(v: i32) -> i32 {{ v + {i} }}\n"),
        );
    }
    ws.write("src/lib.rs", &mod_decls);
    ws.write_all(extra_files);
    ws
}

fn assert_pulse_priority_and_omissions(findings: &[EditPulseFinding], lines: &[String]) {
    assert!(lines.len() <= 6, "pulse lines must cap at 6: {lines:?}");
    for w in findings.windows(2) {
        assert!(
            w[0].priority <= w[1].priority,
            "findings out of priority order: {:?} before {:?}",
            w[0],
            w[1]
        );
    }
    for f in findings {
        assert!(
            !OMITTED_LINT_KINDS.contains(&f.kind.as_str()),
            "unexpected global-only kind `{}` in edit pulse",
            f.kind
        );
    }
}

#[test]
fn live_edit_pulse_skeleton_fast_path_cold_fallback_and_timing() {
    let clone_body = "    let s1 = x + 1;\n    let s2 = s1 * 2;\n    let s3 = s2 + 3;\n    let s4 = s3 * 4;\n    let s5 = s4 + 5;\n    s5\n";
    let ws = seeded_lib_workspace(&[
        (
            "src/m01.rs",
            &format!(
                "pub fn owner_fn(x: i32) -> i32 {{\n{clone_body}}}\npub fn empty() {{}}\n"
            ),
        ),
        ("src/m02.rs", "pub fn probe_fn(x: i32) -> i32 { x }\n"),
        (
            "src/caller.rs",
            "pub fn use_probe() -> i32 { crate::m02::probe_fn(1) }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn covers_probe() { assert_eq!(super::use_probe(), 1); }\n}\n",
        ),
        ("src/empty_only.rs", "pub fn empty() {}\n"),
        ("README.md", "# Project\n\n## Intro\nHello.\n"),
        (
            "docs/guide.md",
            "# Guide\n\nSee [intro](../README.md#intro).\n",
        ),
    ]);
    ws.run_git(&["init", "-q"]).unwrap();
    ws.run_git(&["add", "."]).unwrap();
    ws.commit_git("seed representative workspace", None)
        .unwrap();
    ws.build();

    let conn = reader::open_strict_readonly_snapshot(&ws.db(), ws.root(), None)
        .expect("strict snapshot admission succeeds");
    let blob: Vec<u8> = conn
        .query_row(
            "SELECT skeleton_blob FROM statement_skeletons WHERE path = 'src/m01.rs'",
            [],
            |r| r.get(0),
        )
        .expect("v2 skeleton persisted");
    assert!(decode_statement_skeleton_tuples(&blob).is_some());
    assert!(decode_statement_skeletons(&blob).is_some());
    // F4: empty-callable file persists a valid 25-byte v2 zero-count header.
    let empty_blob: Vec<u8> = conn
        .query_row(
            "SELECT skeleton_blob FROM statement_skeletons WHERE path = 'src/empty_only.rs'",
            [],
            |r| r.get(0),
        )
        .expect("empty-callable v2 skeleton persisted");
    assert_eq!(empty_blob.len(), 25);
    assert_eq!(decode_statement_skeleton_tuples(&empty_blob), Some(vec![]));
    drop(conn);
    let codemap_session =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None)
            .expect("strict codemap snapshot admission succeeds");

    // Live edit all 3 files (m02.rs, empty_only.rs, guide.md) so 1, 2, and 3 dirty-file runs
    // all execute real baseline, rule, doc, and v2 clone work with local_facts denied.
    ws.write(
        "src/m02.rs",
        "pub fn probe_fn(x: i32, _y: i32) -> i32 {\n    let s1 = x + 9;\n    let s2 = s1 * 8;\n    let s3 = s2 + 7;\n    let s4 = s3 * 6;\n    let s5 = s4 + 5;\n    s5\n}\n",
    );
    ws.write(
        "src/empty_only.rs",
        "pub fn empty() {}\npub fn empty_two() {}\n",
    );
    ws.write(
        "docs/guide.md",
        "# Guide\n\nSee [intro](../README.md#intro) and updated note.\n",
    );
    let mut arch = ArchitectureConfig::default();
    arch.rules.push(rule(
        "forbid-m02-m01",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(zone_paths(&["src/m02.rs"])),
        Some(zone_paths(&["src/m01.rs"])),
    ));
    let mut ast_rule = rule(
        "no-unwrap",
        LintSeverity::Warn,
        ArchRuleKind::AstPattern,
        Some(zone_paths(&["src/*.rs"])),
        None,
    );
    ast_rule.ast_pattern = Some(AstPatternSpec::Pattern("$X.unwrap()".into()));
    arch.rules.push(ast_rule);

    let denied_reads = codemap_session
        .reader()
        .attach_table_read_counter(&["local_facts"], true);
    let policy = WorkspacePathPolicy::default();
    let all_dirty = [
        String::from("src/m02.rs"),
        String::from("src/empty_only.rs"),
        String::from("docs/guide.md"),
    ];
    let mut last_report = None;
    for dirty_count in [1usize, 2, 3] {
        let probe_paths = &all_dirty[..dirty_count];
        let mut samples = Vec::with_capacity(5);
        for _ in 0..5 {
            let started = Instant::now();
            let report = evaluate_edit_pulse(
                Some(codemap_session.reader()),
                &EditPulseRequest {
                    workspace_root: ws.root(),
                    paths: probe_paths,
                    architecture: Some(&arch),
                    policy: &policy,
                    git_baseline: Some("HEAD"),
                    adapter: None,
                    link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
                },
            )
            .expect("fast-path edit pulse succeeds");
            samples.push(started.elapsed());
            last_report = Some(report);
        }
        samples.sort();
        let median = samples[samples.len() / 2];
        let max_sample = *samples.last().unwrap();
        let (median_cap_ms, max_cap_ms) = if cfg!(debug_assertions) {
            (60, 100)
        } else {
            (25, 30)
        };
        assert!(
            median <= Duration::from_millis(median_cap_ms),
            "expected {dirty_count} dirty-file median latency <= {median_cap_ms}ms, took {median:?} (samples={samples:?})"
        );
        assert!(
            max_sample <= Duration::from_millis(max_cap_ms),
            "expected {dirty_count} dirty-file max latency <= {max_cap_ms}ms, took {max_sample:?} (samples={samples:?})"
        );
    }
    let report = last_report.unwrap();

    assert_eq!(
        denied_reads.load(Ordering::SeqCst),
        0,
        "v2 statement_skeletons (including empty callables) must bypass local_facts decode"
    );
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.kind == "clone" && f.path == "src/m02.rs" && f.message.contains("similar")),
        "expected literal-differing similar clone from v2 skeletons: {:?}",
        report.findings
    );
    drop(codemap_session);

    // Explicit v1 skeleton + local_facts fallback control: rewriting m01's skeleton row to legacy
    // v1 format forces local_facts decode while preserving literal-differing `similar` clones.
    let v1_blob = encode_v1_skeletons_from_v2(&blob);
    {
        let _excl = exclusive_lock(&ws.db()).unwrap();
        let rw = Connection::open(ws.db()).unwrap();
        rw.execute(
            "UPDATE statement_skeletons SET skeleton_blob = ?1 WHERE path = 'src/m01.rs'",
            [&v1_blob],
        )
        .unwrap();
    }
    let v1_conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
    let v1_reads = v1_conn
        .reader()
        .attach_table_read_counter(&["local_facts"], false);
    let v1_report = evaluate_edit_pulse(
        Some(v1_conn.reader()),
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[String::from("src/m02.rs")],
            architecture: None,
            policy: &policy,
            git_baseline: None,
            adapter: None,
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .expect("v1 local_facts fallback succeeds");
    assert!(
        v1_reads.load(Ordering::SeqCst) > 0,
        "expected local_facts read when statement_skeletons holds v1 blob"
    );
    assert!(
        v1_report
            .findings
            .iter()
            .any(|f| f.kind == "clone" && f.path == "src/m02.rs" && f.message.contains("similar")),
        "v1 + local_facts fallback must catch similar clone: {:?}",
        v1_report.findings
    );
    drop(v1_conn);

    // Deleting the statement_skeletons row entirely (cold DB without skeletons) also falls back
    // to local_facts and catches exact clones.
    {
        let _excl = exclusive_lock(&ws.db()).unwrap();
        let rw = Connection::open(ws.db()).unwrap();
        rw.execute(
            "DELETE FROM statement_skeletons WHERE path = 'src/m01.rs'",
            [],
        )
        .unwrap();
    }
    ws.write(
        "src/m02.rs",
        &format!("pub fn probe_fn(x: i32) -> i32 {{\n{clone_body}}}\n"),
    );
    let cold_conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
    let allowed_reads = cold_conn
        .reader()
        .attach_table_read_counter(&["local_facts"], false);
    let cold_report = evaluate_edit_pulse(
        Some(cold_conn.reader()),
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[String::from("src/m02.rs")],
            architecture: None,
            policy: &policy,
            git_baseline: None,
            adapter: None,
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .expect("cold local_facts fallback succeeds");
    assert!(
        allowed_reads.load(Ordering::SeqCst) > 0,
        "expected local_facts read when v2 skeleton row absent"
    );
    assert!(
        cold_report
            .findings
            .iter()
            .any(|f| f.kind == "clone" && f.path == "src/m02.rs" && f.message.contains("exact")),
        "cold local_facts fallback must catch exact clone: {:?}",
        cold_report.findings
    );
}

#[test]
fn strict_snapshot_admission_sidecars_fifos_locks_and_concurrency() {
    let ws = seeded_lib_workspace(&[("src/m01.rs", "pub fn ok(x: i32) -> i32 { x + 1 }\n")]);
    ws.build();
    let db_path = ws.db();
    let lock_path = ws.path(".acdd/code-map.sqlite.lock");
    let wal_path = ws.path(".acdd/code-map.sqlite-wal");
    let shm_path = ws.path(".acdd/code-map.sqlite-shm");

    // 1. Missing <db>.lock declines without creating .lock.
    if lock_path.exists() {
        fs::remove_file(&lock_path).unwrap();
    }
    assert!(reader::open_strict_readonly_snapshot(&db_path, ws.root(), None).is_err());
    assert!(!lock_path.exists());

    // 2. FIFO <db>.lock declines non-blockingly in < 200ms.
    #[cfg(unix)]
    {
        create_fifo(&lock_path);
        let started = Instant::now();
        assert!(reader::open_strict_readonly_snapshot(&db_path, ws.root(), None).is_err());
        assert!(started.elapsed() < Duration::from_millis(200));
        fs::remove_file(&lock_path).unwrap();
    }
    fs::write(&lock_path, b"").unwrap();

    // 3. Active exclusive generation lock + synchronized in-place DELETE-to-WAL transition.
    {
        let (tx_wal, rx_wal) = std::sync::mpsc::channel();
        let (tx_done, rx_done) = std::sync::mpsc::channel();
        let db_writer = db_path.clone();
        let writer_thread = std::thread::spawn(move || {
            let _excl = exclusive_lock(&db_writer).unwrap();
            let rw = Connection::open(&db_writer).unwrap();
            rw.pragma_update(None, "journal_mode", "WAL").unwrap();
            rw.execute(
                "INSERT OR REPLACE INTO metadata(key, value) VALUES ('pulse_test', '1')",
                [],
            )
            .unwrap();
            tx_wal.send(()).unwrap();
            rx_done
                .recv_timeout(Duration::from_secs(5))
                .expect("writer must receive cleanup signal within 5s");
            rw.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE;")
                .unwrap();
            drop(rw);
        });
        rx_wal
            .recv_timeout(Duration::from_secs(5))
            .expect("reader must observe WAL setup within 5s");
        assert!(
            wal_path.exists() && shm_path.exists(),
            "writer in WAL mode must have live -wal and -shm sidecars before reader attempt"
        );
        let wal_before = fs::read(&wal_path).expect("read -wal before reader");
        let shm_before = fs::read(&shm_path).expect("read -shm before reader");
        let started = Instant::now();
        let err = reader::open_strict_readonly_snapshot(&db_path, ws.root(), None)
            .err()
            .expect("active WAL writer must block strict snapshot via generation lock");
        assert_eq!(
            err.to_string(),
            "database writer holds exclusive generation lock",
            "expected exact exclusive generation-lock contention error"
        );
        assert!(started.elapsed() < Duration::from_millis(200));
        assert_eq!(
            fs::read(&wal_path).expect("read -wal after reader"),
            wal_before,
            "reader must not mutate WAL sidecar content while writer holds exclusive lock"
        );
        assert_eq!(
            fs::read(&shm_path).expect("read -shm after reader"),
            shm_before,
            "reader must not mutate SHM sidecar content while writer holds exclusive lock"
        );
        tx_done.send(()).unwrap();
        writer_thread.join().unwrap();
        assert!(
            !wal_path.exists() && !shm_path.exists(),
            "writer checkpoint + DELETE restore must clean WAL/SHM sidecars without reader cleanup"
        );
        let c = reader::open_strict_readonly_snapshot(&db_path, ws.root(), None)
            .expect("reader opens cleanly after writer restores DELETE");
        let val: String = c
            .query_row(
                "SELECT value FROM metadata WHERE key = 'pulse_test'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(val, "1");
    }

    // 4. Continuous shared lock lifetime blocks exclusive acquire until dropped.
    {
        let conn = reader::open_strict_readonly_snapshot(&db_path, ws.root(), None)
            .expect("valid snapshot opens");
        assert!(
            acquire_exclusive_bounded(&lock_path, Duration::ZERO, Duration::ZERO).is_err(),
            "shared snapshot lock must remain held continuously with LockedConnection"
        );
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
            .unwrap();
        assert!(count >= 14);
    }
    assert!(
        acquire_exclusive_bounded(&lock_path, Duration::ZERO, Duration::ZERO).is_ok(),
        "exclusive lock must succeed once LockedConnection drops"
    );

    // 5. Foreign workspace DB is rejected.
    let foreign = Workspace::new();
    assert!(reader::open_strict_readonly_snapshot(&db_path, foreign.root(), None).is_err());

    // 6. Writable-dir WAL-mode DB with absent -wal/-shm sidecars declines with zero sidecars created.
    let wal_ws = Workspace::new();
    wal_ws.write("src/lib.rs", "pub fn f() -> i32 { 1 }\n");
    wal_ws.build();
    let wal_db = wal_ws.db();
    {
        let _excl = exclusive_lock(&wal_db).unwrap();
        let rw = Connection::open(&wal_db).unwrap();
        rw.pragma_update(None, "journal_mode", "WAL").unwrap();
        rw.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
    }
    crate::common::remove_file_if_exists(wal_ws.path(".acdd/code-map.sqlite-wal"));
    crate::common::remove_file_if_exists(wal_ws.path(".acdd/code-map.sqlite-shm"));
    assert!(reader::open_strict_readonly_snapshot(&wal_db, wal_ws.root(), None).is_err());
    assert!(!wal_ws.path(".acdd/code-map.sqlite-wal").exists());
    assert!(!wal_ws.path(".acdd/code-map.sqlite-shm").exists());

    // 7. Independent permission & media cases (F5).
    #[cfg(unix)]
    if unsafe { libc::geteuid() != 0 } {
        // (a) Unreadable .lock (0o000) alone -> declines, zero sidecars.
        {
            let _lock_perm = PermissionGuard::chmod(&lock_path, 0o000).unwrap();
            assert!(reader::open_strict_readonly_snapshot(&db_path, ws.root(), None).is_err());
            assert!(!wal_path.exists() && !shm_path.exists());
        }
        // (b) Read-only .acdd (0o555) with usable .lock and clean DELETE DB -> succeeds, zero sidecars.
        {
            let _dir_perm = PermissionGuard::chmod(&ws.path(".acdd"), 0o555).unwrap();
            assert!(reader::open_strict_readonly_snapshot(&db_path, ws.root(), None).is_ok());
            assert!(!wal_path.exists() && !shm_path.exists());
        }
        // (c) Read-only .acdd (0o555) with usable .lock + WAL DB -> declines, zero sidecars, RAM fallback succeeds.
        {
            let _dir_perm = PermissionGuard::chmod(&wal_ws.path(".acdd"), 0o555).unwrap();
            assert!(reader::open_strict_readonly_snapshot(&wal_db, wal_ws.root(), None).is_err());
            assert!(!wal_ws.path(".acdd/code-map.sqlite-wal").exists());
            assert!(!wal_ws.path(".acdd/code-map.sqlite-shm").exists());
            let policy = WorkspacePathPolicy::default();
            let fallback = evaluate_edit_pulse(
                None,
                &EditPulseRequest {
                    workspace_root: wal_ws.root(),
                    paths: &[String::from("src/lib.rs")],
                    architecture: None,
                    policy: &policy,
                    git_baseline: None,
                    adapter: None,
                    link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
                },
            );
            assert!(
                fallback.is_ok(),
                "RAM fallback must handle declined snapshot"
            );
        }
        // (d) Writable dir with inaccessible (0o000) -wal sidecar -> declines, zero newly created sidecars.
        {
            fs::write(&wal_path, b"").unwrap();
            let _wal_perm = PermissionGuard::chmod(&wal_path, 0o000).unwrap();
            assert!(reader::open_strict_readonly_snapshot(&db_path, ws.root(), None).is_err());
            assert!(!shm_path.exists());
            drop(_wal_perm);
            fs::remove_file(&wal_path).unwrap();
        }
    }

    // 8. Deterministic identity-drift decline via atomic DB swap right before post-open FileIdentity check.
    {
        let swap_src = ws.path(".acdd/code-map.sqlite.swap");
        fs::copy(&db_path, &swap_src).unwrap();
        let hook_ran = AtomicBool::new(false);
        let err = reader::open_strict_readonly_snapshot(
            &db_path,
            ws.root(),
            Some(&|open_p: &Path| {
                hook_ran.store(true, Ordering::SeqCst);
                fs::rename(&swap_src, open_p).unwrap();
            }),
        )
        .err()
        .expect("atomic DB swap must fail identity-drift check");
        assert!(
            hook_ran.load(Ordering::SeqCst),
            "swap hook must have executed"
        );
        assert!(
            err.to_string()
                .contains("changed during strict read-only snapshot admission"),
            "expected identity-drift error, got: {err}"
        );
        assert!(!wal_path.exists() && !shm_path.exists());
    }

    // 9. Deterministic in-flight writer publication overlap via build_with_selection_and_guard.
    struct NotifyOnDrop(Option<std::sync::mpsc::Sender<()>>);
    impl Drop for NotifyOnDrop {
        fn drop(&mut self) {
            if let Some(tx) = self.0.take() {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "drop-time completion signal; the receiver may already be gone"
                )]
                let _ = tx.send(());
            }
        }
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    let initial_conn = reader::open_strict_readonly_snapshot(&db_path, ws.root(), None).unwrap();
    let initial_files: i64 = initial_conn
        .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
        .unwrap();
    let (tx_locked, rx_locked) = std::sync::mpsc::channel();
    let (tx_release, rx_release) = std::sync::mpsc::channel();
    let (tx_done, rx_done) = std::sync::mpsc::channel();
    let tx_locked = std::sync::Mutex::new(Some(tx_locked));
    let rx_release = std::sync::Mutex::new(rx_release);
    let writer_root = ws.root().to_path_buf();
    let writer_db = db_path.clone();
    let handle = std::thread::spawn(move || {
        let _guard = NotifyOnDrop(Some(tx_done));
        let p = writer_root.join("src/concurrent_0.rs");
        fs::write(&p, "pub fn c_0() -> i32 { 0 }\n").unwrap();
        let before_publish = || -> anyhow::Result<()> {
            if let Some(tx) = tx_locked.lock().unwrap().take() {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the test thread may already have stopped waiting for the lock signal"
                )]
                let _ = tx.send(());
            }
            rx_release
                .lock()
                .unwrap()
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|e| anyhow::anyhow!("reader release timed out: {e}"))?;
            Ok(())
        };
        writer::build_with_selection_and_guard(
            &writer_root,
            &writer_db,
            None,
            None,
            None,
            Some(&before_publish),
        )
        .expect("concurrent writer::build_with_selection_and_guard must succeed");
    });
    // Held snapshot remains readable before releasing the shared lock to the writer.
    let held_files: i64 = initial_conn
        .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
        .expect("held snapshot must remain readable before release");
    assert_eq!(held_files, initial_files);
    drop(initial_conn);
    // Wait until real writer publication has acquired the exclusive generation lock.
    rx_locked
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .expect(
            "writer must enter exclusive publication critical section within shared 15s deadline",
        );
    let err = reader::open_strict_readonly_snapshot(&db_path, ws.root(), None)
        .err()
        .expect("strict snapshot must decline while writer holds exclusive generation lock");
    assert_eq!(
        err.to_string(),
        "database writer holds exclusive generation lock",
        "expected exact exclusive generation-lock decline during in-flight writer publication"
    );
    tx_release.send(()).unwrap();
    rx_done
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .expect("writer thread must complete within shared 15s deadline");
    handle.join().expect("writer thread must not panic");
    let final_c = reader::open_strict_readonly_snapshot(&db_path, ws.root(), None)
        .expect("post-join snapshot must open cleanly");
    let final_files: i64 = final_c
        .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
        .unwrap();
    assert_eq!(final_files, initial_files + 1);
    assert!(!wal_path.exists() && !shm_path.exists());
}

#[test]
fn live_edit_pulse_priorities_reuse_hints_cfg_test_scope_and_syntax_recovery() {
    let body_clone = "    let a = x + 1;\n    let b = a * 2;\n    let c = b + 3;\n    let d = c * 4;\n    let e = d + 5;\n    e\n";
    let body_owner_template = |pfx: &str| {
        format!(
            "    {pfx}1(); {pfx}2(); {pfx}3(); {pfx}4(); {pfx}5();\n    {pfx}6(); {pfx}7(); {pfx}8(); 1\n"
        )
    };
    let ws = Workspace::with_files(&[
        (
            "src/lib.rs",
            "pub mod clean;\npub mod owner_clone;\npub mod was_clone;\npub mod owner_hi;\npub mod owner_mid;\npub mod owner_low;\npub mod callers;\npub mod probe;\npub mod sig;\n",
        ),
        ("src/clean.rs", "pub fn untouched(x: i32) -> i32 { x + 7 }\n"),
        (
            "src/owner_clone.rs",
            &format!("pub fn template(x: i32) -> i32 {{\n{body_clone}}}\n"),
        ),
        (
            "src/was_clone.rs",
            &format!("pub fn was_clone_fn(x: i32) -> i32 {{\n{body_clone}}}\n"),
        ),
        (
            "src/owner_hi.rs",
            &format!("pub fn hi1(){{}}\npub fn hi2(){{}}\npub fn hi3(){{}}\npub fn hi4(){{}}\npub fn hi5(){{}}\npub fn hi6(){{}}\npub fn hi7(){{}}\npub fn hi8(){{}}\npub fn owner_hi_fn() -> i32 {{\n{}}}", body_owner_template("hi")),
        ),
        (
            "src/owner_mid.rs",
            &format!("pub fn md1(){{}}\npub fn md2(){{}}\npub fn md3(){{}}\npub fn md4(){{}}\npub fn md5(){{}}\npub fn md6(){{}}\npub fn md7(){{}}\npub fn md8(){{}}\npub fn owner_mid_fn() -> i32 {{\n{}}}", body_owner_template("md")),
        ),
        (
            "src/owner_low.rs",
            &format!("pub fn lo1(){{}}\npub fn lo2(){{}}\npub fn lo3(){{}}\npub fn lo4(){{}}\npub fn lo5(){{}}\npub fn lo6(){{}}\npub fn lo7(){{}}\npub fn lo8(){{}}\npub fn owner_low_fn() -> i32 {{\n{}}}", body_owner_template("lo")),
        ),
        (
            "src/callers.rs",
            "use crate::owner_hi::owner_hi_fn;\nuse crate::owner_mid::owner_mid_fn;\npub fn c1() -> i32 { owner_hi_fn() + owner_mid_fn() }\npub fn c2() -> i32 { owner_hi_fn() }\npub fn c3() -> i32 { owner_hi_fn() }\n",
        ),
        ("src/probe.rs", "pub fn placeholder() -> i32 { 0 }\n"),
        ("src/sig.rs", "pub fn api_fn(a: i32) -> i32 { a }\n"),
        ("README.md", "# Root\n"),
        ("docs/guide.md", "# Guide\n"),
    ]);
    ws.seed_git().unwrap();
    ws.build();

    // Live modifications:
    // - clean.rs unchanged -> must be skipped cleanly
    // - was_clone.rs body replaced with `x` -> DB clone must NOT remain stale
    // - sig.rs signature changed -> priority 3 signature_changed
    // - docs/guide.md -> priority 5 doc_link
    // - probe.rs -> broken syntax (priority 0) + error rule (priority 0) + clone (priority 1) +
    //   warn rule (priority 2) + 3 reuse_hints ranked by callers (priority 4, capped at 2) +
    //   #[cfg(test)] block whose duplicate & pattern must be ignored.
    ws.write(
        "src/was_clone.rs",
        "pub fn was_clone_fn(x: i32) -> i32 { x }\n",
    );
    ws.write(
        "src/sig.rs",
        "pub fn api_fn(a: i32, b: i32) -> i32 { a + b }\n",
    );
    ws.write(
        "docs/guide.md",
        "# Guide\n\nSee [missing](../README.md#no-anchor).\n",
    );
    ws.write(
        "src/probe.rs",
        r#"
use crate::owner_hi::{hi1, hi2, hi3, hi4, hi5};
use crate::owner_mid::{md1, md2, md3, md4, md5};
use crate::owner_low::{lo1, lo2, lo3, lo4, lo5};
pub fn extra_x() {}
pub fn extra_y() {}

pub fn broken_sig( {

pub fn live_dup(x: i32) -> i32 {
    let a = x + 11;
    let b = a * 22;
    let c = b + 33;
    let d = c * 44;
    let e = d + 55;
    let _err = std::hint::black_box(e);
    e
}

pub fn hint_hi() -> i32 {
    hi1(); hi2(); hi3(); hi4(); hi5(); extra_x(); extra_y(); 1
}
pub fn hint_mid() -> i32 {
    md1(); md2(); md3(); md4(); md5(); extra_x(); extra_y(); 1
}
pub fn hint_low() -> i32 {
    lo1(); lo2(); lo3(); lo4(); lo5(); extra_x(); extra_y(); 1
}

#[cfg(test)]
mod tests {
    use super::*;
    fn test_dup_ignored(x: i32) -> i32 {
        let a = x + 11;
        let b = a * 22;
        let c = b + 33;
        let d = c * 44;
        let e = d + 55;
        let _warn_ignored = eprintln!("{}", e);
        let _err_ignored = std::hint::black_box(e);
        e
    }
}
"#,
    );
    ws.write(".acdd/ignored.rs", "pub fn ig() {}\n");

    let external_ws = Workspace::with_files(&[("outside.rs", "pub fn ext() {}\n")]);
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        external_ws.path("outside.rs"),
        ws.path("src/escape_link.rs"),
    )
    .unwrap();
    #[cfg(unix)]
    create_fifo(&ws.path("src/fifo.rs"));

    let mut arch = ArchitectureConfig::default();
    let mut err_pat = rule(
        "ERR-PAT",
        LintSeverity::Error,
        ArchRuleKind::AstPattern,
        Some(zone_paths(&["src/**"])),
        None,
    );
    err_pat.ast_pattern = Some(AstPatternSpec::Pattern("std::hint::black_box($P)".into()));
    let mut warn_pat = rule(
        "WARN-PAT",
        LintSeverity::Warn,
        ArchRuleKind::AstPattern,
        Some(zone_paths(&["src/**"])),
        None,
    );
    warn_pat.ast_pattern = Some(AstPatternSpec::Pattern("extra_x();".into()));
    let mut test_pat = rule(
        "TEST-IGN",
        LintSeverity::Warn,
        ArchRuleKind::AstPattern,
        Some(zone_paths(&["src/**"])),
        None,
    );
    test_pat.ast_pattern = Some(AstPatternSpec::Pattern("eprintln!($P)".into()));
    arch.rules.extend([err_pat, warn_pat, test_pat]);

    let conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
    let policy = WorkspacePathPolicy::default();
    let mut paths = vec![
        "src/clean.rs".into(),
        "src/was_clone.rs".into(),
        "src/probe.rs".into(),
        "src/sig.rs".into(),
        "docs/guide.md".into(),
        ".acdd/ignored.rs".into(),
        "../escape.rs".into(),
        "src/deleted.rs".into(),
    ];
    #[cfg(unix)]
    {
        paths.push("src/escape_link.rs".into());
        paths.push("src/fifo.rs".into());
    }

    let started = Instant::now();
    let report = evaluate_edit_pulse(
        Some(conn.reader()),
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &paths,
            architecture: Some(&arch),
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: None,
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .expect("edit pulse evaluates full scenario");
    assert!(started.elapsed() < Duration::from_millis(500));

    // Clean baseline file & replaced-body clone suppressed.
    assert!(!report.findings.iter().any(|f| f.path == "src/clean.rs"));
    assert!(
        !report
            .findings
            .iter()
            .any(|f| f.path == "src/was_clone.rs" && f.kind == "clone"),
        "replaced-body function must drop stale DB clone"
    );

    // Skipped paths cover all untrusted/missing/FIFO inputs.
    for expected in [".acdd/ignored.rs", "../escape.rs", "src/deleted.rs"] {
        assert!(
            report.skipped_paths.iter().any(|p| p == expected),
            "expected `{expected}` in {:?}",
            report.skipped_paths
        );
    }
    #[cfg(unix)]
    for expected in ["src/escape_link.rs", "src/fifo.rs"] {
        assert!(
            report.skipped_paths.iter().any(|p| p == expected),
            "expected unix `{expected}` in {:?}",
            report.skipped_paths
        );
    }

    // Syntax recovery emits syntax error AND still checks valid rules/clones after syntax error.
    assert!(report
        .findings
        .iter()
        .any(|f| f.kind == "syntax" && f.priority == 0));
    assert!(report
        .findings
        .iter()
        .any(|f| f.kind == "rule" && f.priority == 0 && f.message.contains("ERR-PAT")));
    assert!(report
        .findings
        .iter()
        .any(|f| f.kind == "clone" && f.priority == 1 && f.path == "src/probe.rs"));
    assert!(report
        .findings
        .iter()
        .any(|f| f.kind == "rule" && f.priority == 2 && f.message.contains("WARN-PAT")));
    assert!(report
        .findings
        .iter()
        .any(|f| f.kind == "signature_changed" && f.priority == 3));
    assert!(report
        .findings
        .iter()
        .any(|f| f.kind == "doc_link" && f.priority == 5));

    // #[cfg(test)] block isolation (both clone and TEST-IGN ignored).
    assert!(
        !report
            .findings
            .iter()
            .any(|f| f.message.contains("TEST-IGN") || f.message.contains("test_dup_ignored")),
        "cfg(test) items leaked into non-test edit pulse: {:?}",
        report.findings
    );

    // Top-2 reuse_hints ordered by inbound_callers descending (owner_hi first, owner_mid second, owner_low omitted).
    let hints: Vec<&EditPulseFinding> = report
        .findings
        .iter()
        .filter(|f| f.kind == "reuse_hint")
        .collect();
    assert_eq!(hints.len(), 2, "expected top-2 reuse hints: {hints:?}");
    assert!(hints[0].message.contains("owner_hi_fn") && hints[0].message.contains("3 callers"));
    assert!(hints[1].message.contains("owner_mid_fn") && hints[1].message.contains("1 callers"));

    assert_pulse_priority_and_omissions(&report.findings, &report.lines);

    // Resolved built-in settings apply on the snapshot and RAM paths alike; repository rules still run.
    // Disabled built-ins emit nothing; an error severity lifts clone/reuse advisories to the error rank.
    let disabled = "settings:\n  syntax.parse: {enabled: false}\n  duplicates.exact: {enabled: false}\n  duplicates.similar: {enabled: false}\n  duplicates.block: {enabled: false}\n  duplicates.reuse_hint: {enabled: false}\n";
    let errors = "settings:\n  duplicates.exact: {severity: error}\n  duplicates.similar: {severity: error}\n  duplicates.block: {severity: error}\n  duplicates.reuse_hint: {severity: error}\n";
    // A dirty clone owner gives the RAM path (no DB) a live clone pair as well.
    ws.write(
        "src/owner_clone.rs",
        &format!("pub fn template_live(x: i32) -> i32 {{\n{body_clone}}}\n"),
    );
    let resolved_paths: Vec<String> = paths
        .iter()
        .cloned()
        .chain(["src/owner_clone.rs".into()])
        .collect();
    for (yaml, advisory_priority) in [(disabled, None), (errors, Some(0u8))] {
        let mut resolved =
            acdd_core::config::lint_file::architecture_from_lint_yaml(&[("s.yaml", yaml)]).unwrap();
        resolved.rules = arch.rules.clone();
        for reader in [Some(conn.reader()), None] {
            let resolved_report = evaluate_edit_pulse(
                reader,
                &EditPulseRequest {
                    workspace_root: ws.root(),
                    paths: &resolved_paths,
                    architecture: Some(&resolved),
                    policy: &policy,
                    git_baseline: Some("HEAD"),
                    adapter: None,
                    link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
                },
            )
            .unwrap();
            let findings = &resolved_report.findings;
            let advisories: Vec<u8> = findings
                .iter()
                .filter(|f| matches!(f.kind.as_str(), "clone" | "reuse_hint"))
                .map(|f| f.priority)
                .collect();
            let ctx = format!("reader={} {yaml}: {findings:?}", reader.is_some());
            match advisory_priority {
                None => assert!(
                    advisories.is_empty() && !findings.iter().any(|f| f.kind == "syntax"),
                    "{ctx}"
                ),
                Some(p) => assert!(
                    !advisories.is_empty() && advisories.iter().all(|&a| a == p),
                    "{ctx}"
                ),
            }
            assert!(
                findings
                    .iter()
                    .any(|f| f.kind == "rule" && f.message.contains("ERR-PAT")),
                "{ctx}"
            );
        }
    }

    // F3: indexed-then-deleted clone owner is suppressed from stale DB clones, and
    // nested anchored .gitignore + custom Adapter spec/plan exclusions with broken syntax are
    // skipped with zero findings, while a scoped nonmatch outside src/ is admitted.
    ws.write(".gitignore", "src/excluded/\n");
    ws.write("src/excluded/.gitignore", "!/broken.rs\n");
    ws.write("src/excluded/broken.rs", "pub fn pruned_broken( {\n");
    ws.write("src/.gitignore", "/ignored_broken.rs\n");
    ws.write("src/ignored_broken.rs", "pub fn broken( {\n");
    ws.write(
        "other/ignored_broken.rs",
        "pub fn not_ignored() -> i32 { 1 }\n",
    );
    ws.write("custom_plans/broken.rs", "pub fn broken_plan( {\n");
    fs::remove_file(ws.path("src/owner_clone.rs")).unwrap();
    fs::remove_file(ws.path("src/was_clone.rs")).unwrap();
    let mut custom_adapter = acdd_index::scanner::Adapter::default();
    custom_adapter.plans.push("custom_plans".into());
    let scan_report = acdd_index::scanner::scan_with_adapter(ws.root(), &custom_adapter).unwrap();
    assert!(
        !scan_report
            .entries
            .iter()
            .any(|e| e.path == "src/excluded/broken.rs"),
        "canonical scanner must prune src/excluded/broken.rs despite nested !whitelist"
    );
    let f3_conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
    let f3_report = evaluate_edit_pulse(
        Some(f3_conn.reader()),
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[
                String::from("src/owner_clone.rs"),
                String::from("src/was_clone.rs"),
                String::from("src/probe.rs"),
                String::from("src/ignored_broken.rs"),
                String::from("src/excluded/broken.rs"),
                String::from("other/ignored_broken.rs"),
                String::from("custom_plans/broken.rs"),
            ],
            architecture: None,
            policy: &policy,
            git_baseline: None,
            adapter: Some(&custom_adapter),
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    assert!(
        f3_report
            .skipped_paths
            .iter()
            .any(|p| p == "src/ignored_broken.rs")
            && f3_report
                .skipped_paths
                .iter()
                .any(|p| p == "src/excluded/broken.rs")
            && f3_report
                .skipped_paths
                .iter()
                .any(|p| p == "custom_plans/broken.rs")
            && f3_report
                .checked_paths
                .iter()
                .any(|p| p == "other/ignored_broken.rs"),
        "expected nested src/.gitignore + custom plan skipped and other/ignored_broken.rs checked: skipped={:?} checked={:?}",
        f3_report.skipped_paths,
        f3_report.checked_paths
    );
    assert!(
        !f3_report
            .findings
            .iter()
            .any(|f| f.path == "src/ignored_broken.rs" || f.path == "custom_plans/broken.rs"),
        "ignored broken files must emit zero findings: {:?}",
        f3_report.findings
    );
    assert!(
        !f3_report
            .findings
            .iter()
            .any(|f| f.kind == "clone" && f.message.contains("live_dup")),
        "deleted indexed clone owner must be suppressed from stale DB clones: {:?}",
        f3_report.findings
    );
}

use acdd_core::contracts::facts::NodeDetailKey as TypedKey;
const TYPED_KEYS: [(TypedKey, &str); 3] = [
    (TypedKey::Bindings, "BINDINGS"),
    (TypedKey::Rebindings, "REBINDINGS"),
    (TypedKey::ParamTypes, "PARAM_TYPES"),
];
/// Findings a typed-key rule must produce: the wildcard caller carries only `param_types`.
fn typed_expected(key_name: &str, caller: &str) -> bool {
    caller == "shadow" || (caller == "wild" && key_name == "PARAM_TYPES")
}

#[test]
fn live_edit_pulse_arch_rules_ram_fallback_signatures_and_unborn_head() {
    // 1. Fresh git repo with unborn HEAD returns cleanly without signature findings.
    let unborn = Workspace::with_files(&[("src/lib.rs", "pub fn f() -> i32 { 1 }\n")]);
    unborn.run_git(&["init", "-q"]).unwrap();
    let policy = WorkspacePathPolicy::default();
    let unborn_report = evaluate_edit_pulse(
        None,
        &EditPulseRequest {
            workspace_root: unborn.root(),
            paths: &[String::from("src/lib.rs")],
            architecture: None,
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: None,
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .expect("unborn HEAD repo evaluates cleanly");
    assert!(!unborn_report
        .findings
        .iter()
        .any(|f| f.kind == "signature_changed"));

    // 2. Single-file arch rules (AstPattern, ForbidDependency, AllowOnlyDependencies, SingleOwner)
    //    in BOTH DB snapshot mode and RAM-only (conn: None) mode + signature_changed callers/tests.
    let ws = Workspace::with_files(&[
        (
            "Cargo.toml",
            "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "src/lib.rs",
            "pub mod core_mod;\npub mod ui_mod;\npub mod allowed;\npub mod store_owner;\npub mod api;\npub mod ext_caller_a;\npub mod ext_caller_b;\n",
        ),
        ("src/allowed.rs", "pub fn ok_dep() -> i32 { 1 }\n"),
        ("src/core_mod.rs", "pub fn pure_val() -> i32 { 42 }\n"),
        ("src/ui_mod.rs", "pub fn render() -> i32 { 1 }\n"),
        (
            "src/store_owner.rs",
            "pub fn save_secret() -> i32 { crate::allowed::ok_dep() }\n",
        ),
        (
            "src/api.rs",
            "pub fn compute(v: i32) -> i32 { v + 1 }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn covers_api_unit() {\n        let _ = super::compute(1);\n    }\n}\n",
        ),
        (
            "src/ext_caller_a.rs",
            "use crate::api::compute;\npub fn call_a() -> i32 { compute(2) }\n",
        ),
        (
            "src/ext_caller_b.rs",
            "pub fn call_b() -> i32 { crate::api::compute(3) }\n",
        ),
        (
            "tests/api_cov.rs",
            "#[test]\nfn covers_api() {\n    let _ = sample::api::compute(1);\n}\n",
        ),
    ]);
    ws.seed_git().unwrap();
    ws.build();

    ws.write(
        "src/core_mod.rs",
        "pub fn bad_core() {\n    let _ = std::fs::metadata(\"x\");\n}\n",
    );
    ws.write(
        "src/ui_mod.rs",
        "pub fn rogue_ui() -> i32 {\n    let _ = crate::allowed::ok_dep();\n    let _ = crate::store_owner::save_secret();\n    crate::core_mod::pure_val()\n}\n",
    );
    ws.write(
        "src/store_owner.rs",
        "pub fn save_secret() -> i32 {\n    let _ = crate::allowed::ok_dep();\n    std::hint::black_box(1)\n}\n",
    );
    ws.write(
        "src/api.rs",
        "pub fn compute(v: i32, delta: i32) -> i32 { v + delta }\n",
    );
    ws.write(
        "src/new_untracked.rs",
        "pub fn fresh_pub(x: i32) -> i32 { x }\n",
    );

    let mut forbid_ext = rule(
        "ARCH-CORE-PURE-NO-IO",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(zone_paths(&["src/core_mod.rs"])),
        Some(ZoneSelector {
            external_symbols: vec!["std::fs".into()],
            ..Default::default()
        }),
    );
    let mut allow_only = rule(
        "ALLOW-ONLY",
        LintSeverity::Warn,
        ArchRuleKind::AllowOnlyDependencies,
        Some(zone_paths(&["src/ui_mod.rs"])),
        Some(zone_paths(&["src/allowed.rs"])),
    );
    let mut single_owner = rule(
        "SINGLE-OWNER",
        LintSeverity::Error,
        ArchRuleKind::SingleOwner,
        None,
        Some(ZoneSelector {
            paths: vec!["src/store_owner.rs".into()],
            symbols: vec!["save_secret".into()],
            ..Default::default()
        }),
    );
    single_owner.owner_paths = vec!["src/store_owner.rs".into()];
    let mut ast_rule = rule(
        "NO-BLACK-BOX",
        LintSeverity::Warn,
        ArchRuleKind::AstPattern,
        Some(zone_paths(&["src/**"])),
        None,
    );
    ast_rule.ast_pattern = Some(AstPatternSpec::Pattern("std::hint::black_box($P)".into()));
    forbid_ext.message = Some("no std::fs in pure core".into());
    allow_only.message = Some("ui only depends on allowed".into());
    let arch = ArchitectureConfig {
        rules: vec![forbid_ext, allow_only, single_owner, ast_rule],
        ..Default::default()
    };

    let check_paths = vec![
        "src/core_mod.rs".into(),
        "src/ui_mod.rs".into(),
        "src/store_owner.rs".into(),
        "src/api.rs".into(),
        "src/new_untracked.rs".into(),
    ];

    // DB snapshot mode: all 4 arch rules + signature_changed with external_callers & covering_tests.
    let conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
    let db_report = evaluate_edit_pulse(
        Some(conn.reader()),
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &check_paths,
            architecture: Some(&arch),
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: None,
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    for rule_id in [
        "ARCH-CORE-PURE-NO-IO",
        "ALLOW-ONLY",
        "SINGLE-OWNER",
        "NO-BLACK-BOX",
    ] {
        assert!(
            db_report
                .findings
                .iter()
                .any(|f| f.kind == "rule" && f.message.contains(rule_id)),
            "expected `{rule_id}` in {:?}",
            db_report.findings
        );
    }
    let sig = db_report
        .findings
        .iter()
        .find(|f| f.kind == "signature_changed" && f.path == "src/api.rs")
        .expect("expected signature_changed for src/api.rs");
    assert!(
        !sig.external_callers.is_empty() && sig.external_callers.len() <= 5,
        "expected external_callers attached: {sig:?}"
    );
    assert!(
        !sig.covering_tests.is_empty() && sig.covering_tests.len() <= 3,
        "expected covering_tests attached: {sig:?}"
    );
    assert!(
        !db_report
            .findings
            .iter()
            .any(|f| f.kind == "signature_changed" && f.path == "src/new_untracked.rs"),
        "untracked new files must not emit signature_changed"
    );

    // Repository rule `enabled: false` is honored by the DB-backed and the RAM-only pulse alike.
    let mut disabled_arch = arch.clone();
    disabled_arch.rules[3].common.enabled = Some(false);
    for reader in [Some(conn.reader()), None] {
        let report = evaluate_edit_pulse(
            reader,
            &EditPulseRequest {
                workspace_root: ws.root(),
                paths: &check_paths,
                architecture: Some(&disabled_arch),
                policy: &policy,
                git_baseline: Some("HEAD"),
                adapter: None,
                link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
            },
        )
        .unwrap();
        let fired = |id: &str| {
            report
                .findings
                .iter()
                .any(|f| f.kind == "rule" && f.message.contains(id))
        };
        assert!(!fired("NO-BLACK-BOX"), "disabled rule fired: {report:?}");
        assert!(
            fired("SINGLE-OWNER"),
            "enabled rule must still fire: {report:?}"
        );
    }

    // RAM-only fallback (conn: None): single-file rules still run cleanly without SQLite.
    let ram_report = evaluate_edit_pulse(
        None,
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &check_paths,
            architecture: Some(&arch),
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: None,
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    for rule_id in [
        "ARCH-CORE-PURE-NO-IO",
        "ALLOW-ONLY",
        "SINGLE-OWNER",
        "NO-BLACK-BOX",
    ] {
        assert!(
            ram_report
                .findings
                .iter()
                .any(|f| f.kind == "rule" && f.message.contains(rule_id)),
            "expected RAM-only `{rule_id}` in {:?}",
            ram_report.findings
        );
    }

    // F1: equivalent qualified and aliased calls with ForbidDependency edge_kinds=[calls]
    // in both DB snapshot and RAM-only modes.
    let alias_ws = Workspace::with_files(&[
        ("src/lib.rs", "pub mod owner;\npub mod caller;\n"),
        ("src/owner.rs", "pub fn target(x: i32) -> i32 { x + 1 }\n"),
        ("src/caller.rs", "pub fn run() -> i32 { 0 }\n"),
    ]);
    alias_ws.build();
    let mut alias_arch = ArchitectureConfig::default();
    let mut forbid_calls = rule(
        "FORBID-OWNER-CALLS",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(zone_paths(&["src/caller.rs"])),
        Some(zone_paths(&["src/owner.rs"])),
    );
    forbid_calls.edge_kinds = vec![acdd_core::contracts::facts::EdgeKind::Calls];
    alias_arch.rules.push(forbid_calls);

    let alias_conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&alias_ws.db(), alias_ws.root(), None)
            .unwrap();
    for (label, body) in [
        (
            "qualified",
            "pub fn run() -> i32 { crate::owner::target(2) }\n",
        ),
        (
            "aliased",
            "use crate::owner::target as alias;\npub fn run() -> i32 { alias(2) }\n",
        ),
    ] {
        alias_ws.write("src/caller.rs", body);
        for (mode, conn_opt) in [("db", Some(alias_conn.reader())), ("ram", None)] {
            let rep = evaluate_edit_pulse(
                conn_opt,
                &EditPulseRequest {
                    workspace_root: alias_ws.root(),
                    paths: &[String::from("src/caller.rs")],
                    architecture: Some(&alias_arch),
                    policy: &policy,
                    git_baseline: None,
                    adapter: None,
                    link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
                },
            )
            .unwrap();
            assert!(
                rep.findings
                    .iter()
                    .any(|f| f.kind == "rule" && f.message.contains("FORBID-OWNER-CALLS")),
                "expected FORBID-OWNER-CALLS for {label} call in {mode} mode: {:?}",
                rep.findings
            );
        }
    }

    // F1 selector parity: discriminating default-excluded edge kind (`mutates`),
    // enclosing-symbol external selector, and explicit confidence filter across
    // persisted run_lint_with_diff and live SQLite/RAM evaluate_edit_pulse.
    let parity_ws = Workspace::with_files(&[
        ("src/lib.rs", "pub mod owner;\npub mod ext_sel;\npub mod typed;\npub mod raw;\n"),
        (
            "src/raw.rs",
            "pub fn raw_null() {}\npub fn raw_empty_str() {}\npub fn raw_empty_list() {}\npub fn raw_empty_map() {}\npub fn raw_value() {}\n",
        ),
        (
            "src/typed.rs",
            "pub fn sink() {}\npub fn wild(_: i32) { sink(); }\npub fn shadow(x: i32) { let x = x + 1; sink(); let _ = x; }\npub fn plain() { sink(); }\npub fn raw_user() {\n    crate::raw::raw_null();\n    crate::raw::raw_empty_str();\n    crate::raw::raw_empty_list();\n    crate::raw::raw_empty_map();\n    crate::raw::raw_value();\n}\n",
        ),
        ("src/owner.rs", "pub fn target(x: i32) -> i32 { x + 1 }\n"),
        (
            "src/ext_sel.rs",
            "pub fn selected_fn() -> std::io::Result<String> {\n    let _ = crate::owner::target(1);\n    std::fs::read_to_string(\"a\")\n}\npub fn unselected_fn() -> std::io::Result<String> {\n    std::fs::read_to_string(\"b\")\n}\n",
        ),
        (
            "app.py",
            "class Box:\n    count = 0\n    def update(self):\n        self.count = 1\nclass TargetA:\n    def maybe_target(self):\n        return 1\nclass TargetB:\n    def maybe_target(self):\n        return 2\ndef dispatch(obj: TargetA | TargetB):\n    return obj.maybe_target()\nasync def go():\n    return dispatch(None)\n",
        ),
    ]);
    parity_ws.build();
    let mut parity_arch = ArchitectureConfig::default();
    let mut sel_ext_from = zone_paths(&["src/ext_sel.rs"]);
    sel_ext_from.symbols = vec!["selected_fn".into()];
    let sel_ext_to = ZoneSelector {
        external_symbols: vec!["std::fs".into()],
        ..Default::default()
    };
    parity_arch.rules.push(rule(
        "EXT-SELECTED-ONLY",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(sel_ext_from),
        Some(sel_ext_to),
    ));
    let mut possible_only = rule(
        "POSSIBLE-CONF-ONLY",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(zone_paths(&["src/ext_sel.rs"])),
        Some(zone_paths(&["src/owner.rs"])),
    );
    possible_only.confidences = vec![acdd_core::contracts::facts::EdgeConfidence::Possible];
    parity_arch.rules.push(possible_only);
    let mut mut_from = zone_paths(&["app.py"]);
    mut_from.symbols = vec!["update".into()];
    let mut mut_to = zone_paths(&["app.py"]);
    mut_to.symbols = vec!["count".into()];
    parity_arch.rules.push(rule(
        "DEFAULT-EDGE-EXCLUDES-MUTATES",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(mut_from.clone()),
        Some(mut_to.clone()),
    ));
    let mut explicit_mutates = rule(
        "EXPLICIT-MUTATES-ONLY",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(mut_from),
        Some(mut_to),
    );
    explicit_mutates.edge_kinds = vec![acdd_core::contracts::facts::EdgeKind::Mutates];
    parity_arch.rules.push(explicit_mutates);
    let mut poss_from = zone_paths(&["app.py"]);
    poss_from.symbols = vec!["dispatch".into()];
    let mut poss_to = zone_paths(&["app.py"]);
    poss_to.symbols = vec!["maybe_target".into()];
    parity_arch.rules.push(rule(
        "DEFAULT-ADMITS-POSSIBLE-CALLS",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(poss_from.clone()),
        Some(poss_to.clone()),
    ));
    let mut exact_excludes_possible = rule(
        "EXACT-EXCLUDES-POSSIBLE-CALLS",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(poss_from.clone()),
        Some(poss_to.clone()),
    );
    exact_excludes_possible.confidences = vec![acdd_core::contracts::facts::EdgeConfidence::Exact];
    parity_arch.rules.push(exact_excludes_possible);
    let mut explicit_possible_union = rule(
        "EXPLICIT-POSSIBLE-ADMITS-UNION",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(poss_from),
        Some(poss_to),
    );
    explicit_possible_union.confidences =
        vec![acdd_core::contracts::facts::EdgeConfidence::Possible];
    parity_arch.rules.push(explicit_possible_union);
    parity_arch.rules.push(rule(
        "DEFAULT-ADMITS-EXACT-CALL",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(zone_paths(&["src/ext_sel.rs"])),
        Some(zone_paths(&["src/owner.rs"])),
    ));
    let mut explicit_exact_call = rule(
        "EXPLICIT-EXACT-ADMITS-CALL",
        LintSeverity::Error,
        ArchRuleKind::ForbidDependency,
        Some(zone_paths(&["src/ext_sel.rs"])),
        Some(zone_paths(&["src/owner.rs"])),
    );
    explicit_exact_call.confidences = vec![acdd_core::contracts::facts::EdgeConfidence::Exact];
    parity_arch.rules.push(explicit_exact_call);
    for (id, kind) in [
        (
            "NODE-KIND-FUNCTION-ADMITS",
            acdd_core::contracts::facts::NodeKind::Function,
        ),
        (
            "NODE-KIND-METHOD-EXCLUDES",
            acdd_core::contracts::facts::NodeKind::Method,
        ),
    ] {
        let mut from = zone_paths(&["app.py"]);
        from.node_kinds = vec![kind];
        let mut to = zone_paths(&["app.py"]);
        to.symbols = vec!["maybe_target".into()];
        parity_arch.rules.push(rule(
            id,
            LintSeverity::Error,
            ArchRuleKind::ForbidDependency,
            Some(from),
            Some(to),
        ));
    }
    // details_keys: a persisted key selects, a key Python never emits matches nothing, on every surface.
    for (id, key) in [
        (
            "DETAILS-KEY-ASYNC-ADMITS",
            acdd_core::contracts::facts::NodeDetailKey::Async,
        ),
        (
            "DETAILS-KEY-IMPL-TRAIT-EXCLUDES",
            acdd_core::contracts::facts::NodeDetailKey::ImplTrait,
        ),
    ] {
        let mut from = zone_paths(&["app.py"]);
        from.details_keys = vec![key];
        let mut to = zone_paths(&["app.py"]);
        to.symbols = vec!["dispatch".into()];
        parity_arch.rules.push(rule(
            id,
            LintSeverity::Error,
            ArchRuleKind::ForbidDependency,
            Some(from),
            Some(to),
        ));
    }
    // Typed semantic keys: a wildcard caller stores only `param_types` (empty bindings/rebindings are absent),
    // a typed shadowing caller stores all three.
    for (key, key_name) in TYPED_KEYS {
        for caller in ["wild", "shadow", "plain"] {
            let mut from = zone_paths(&["src/typed.rs"]);
            from.symbols = vec![caller.into()];
            from.details_keys = vec![key];
            let mut to = zone_paths(&["src/typed.rs"]);
            to.symbols = vec!["sink".into()];
            parity_arch.rules.push(rule(
                &format!("TYPED-{key_name}-{caller}"),
                LintSeverity::Error,
                ArchRuleKind::ForbidDependency,
                Some(from),
                Some(to),
            ));
        }
    }

    let parity_conn = LockedCodeMapSession::open_strict_readonly_snapshot(
        &parity_ws.db(),
        parity_ws.root(),
        None,
    )
    .unwrap();
    let page = acdd_core::response::QueryOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        Some(100),
        0,
        None,
        None,
    )
    .unwrap();
    let persisted = parity_conn
        .reader()
        .run_lint_with_diff(
            &acdd_index::db::lint::LintRequest {
                target: None,
                paths: None,
                categories: Some(&[acdd_core::lint::LintCategory::Arch]),
                rule_ids: None,
                minimum_severity: Some(acdd_core::lint::LintSeverity::Warn),
                architecture: Some(&parity_arch),
                workspace_root: Some(parity_ws.root()),
                page: &page,
            },
            None,
        )
        .unwrap();
    let persisted_violations = persisted["items"].as_array().unwrap();
    let persisted_ext: Vec<u64> = persisted_violations
        .iter()
        .filter(|v| v["rule_id"].as_str() == Some("EXT-SELECTED-ONLY"))
        .filter_map(|v| v["line"].as_u64())
        .collect();
    assert_eq!(
        persisted_ext,
        vec![3],
        "persisted lint must flag only selected_fn line 3"
    );
    assert!(
        !persisted_violations
            .iter()
            .any(|v| v["rule_id"].as_str() == Some("POSSIBLE-CONF-ONLY")),
        "exact call must not match explicit confidences=[possible] in persisted lint"
    );
    assert!(
        !persisted_violations
            .iter()
            .any(|v| v["rule_id"].as_str() == Some("DEFAULT-EDGE-EXCLUDES-MUTATES")),
        "default omitted edge_kinds must exclude mutates in persisted lint"
    );
    assert!(
        persisted_violations
            .iter()
            .any(|v| v["rule_id"].as_str() == Some("EXPLICIT-MUTATES-ONLY")),
        "explicit edge_kinds=[mutates] must match mutates edge in persisted lint"
    );
    let persisted_count = |rule_id: &str| {
        persisted_violations
            .iter()
            .filter(|v| v["rule_id"].as_str() == Some(rule_id))
            .count()
    };
    let persisted_target_count = |rule_id: &str, needle: &str| {
        persisted_violations
            .iter()
            .filter(|v| {
                v["rule_id"].as_str() == Some(rule_id)
                    && (v["target"].as_str().is_some_and(|t| t.contains(needle))
                        || v["message"].as_str().is_some_and(|m| m.contains(needle)))
            })
            .count()
    };
    for rule_id in [
        "DEFAULT-ADMITS-POSSIBLE-CALLS",
        "EXPLICIT-POSSIBLE-ADMITS-UNION",
    ] {
        assert_eq!(
            persisted_count(rule_id),
            2,
            "{rule_id} must admit both union possible_calls targets in persisted lint"
        );
        assert_eq!(
            persisted_target_count(rule_id, "TargetA.maybe_target"),
            1,
            "{rule_id} must include TargetA.maybe_target once in persisted lint"
        );
        assert_eq!(
            persisted_target_count(rule_id, "TargetB.maybe_target"),
            1,
            "{rule_id} must include TargetB.maybe_target once in persisted lint"
        );
    }
    assert_eq!(
        persisted_count("EXACT-EXCLUDES-POSSIBLE-CALLS"),
        0,
        "explicit confidences=[exact] must exclude possible_calls in persisted lint"
    );
    assert_eq!(
        persisted_count("DEFAULT-ADMITS-EXACT-CALL"),
        1,
        "default omitted confidences must admit exact call control in persisted lint"
    );
    assert_eq!(
        persisted_count("EXPLICIT-EXACT-ADMITS-CALL"),
        1,
        "explicit confidences=[exact] must admit exact call control in persisted lint"
    );
    assert_eq!(
        (
            persisted_count("NODE-KIND-FUNCTION-ADMITS"),
            persisted_count("NODE-KIND-METHOD-EXCLUDES")
        ),
        (2, 0),
        "node_kinds must select the function caller only in persisted lint"
    );
    assert_eq!(
        (
            persisted_count("DETAILS-KEY-ASYNC-ADMITS"),
            persisted_count("DETAILS-KEY-IMPL-TRAIT-EXCLUDES")
        ),
        (1, 0),
        "details_keys must select only nodes carrying the persisted key"
    );
    for (_, key_name) in TYPED_KEYS {
        for caller in ["wild", "shadow", "plain"] {
            assert_eq!(
                persisted_count(&format!("TYPED-{key_name}-{caller}")) > 0,
                typed_expected(key_name, caller),
                "persisted typed {key_name} on {caller}"
            );
        }
    }
    // Stored blank typed values (null, "", [], {}) are absent and a populated control is present, on persisted lint
    // and on the SQLite-live pulse reading the unmodified tracked `src/raw.rs` nodes. Real extractors cannot emit
    // these raw values, so they are written to a copy of the index that the strict snapshot never sees.
    let raw_db = parity_ws.root().join(".acdd/raw-details.sqlite");
    fs::copy(parity_ws.db(), &raw_db).unwrap();
    let raw_conn = Connection::open(&raw_db).unwrap();
    let populated = r#"{"bindings":["v"],"rebindings":["v"],"param_types":{"x":"u32"}}"#;
    let mut raw_arch = ArchitectureConfig::default();
    for (name, blank) in [
        ("raw_null", "null"),
        ("raw_empty_str", "\"\""),
        ("raw_empty_list", "[]"),
        ("raw_empty_map", "{}"),
        ("raw_value", ""),
    ] {
        let details = if blank.is_empty() {
            populated.to_owned()
        } else {
            format!(r#"{{"bindings":{blank},"rebindings":{blank},"param_types":{blank}}}"#)
        };
        raw_conn
            .execute(
                "UPDATE nodes SET details=?1 WHERE name=?2",
                [details.as_str(), name],
            )
            .unwrap();
        for (key, key_name) in TYPED_KEYS {
            let mut from = zone_paths(&["src/typed.rs"]);
            from.symbols = vec!["raw_user".into()];
            let mut to = zone_paths(&["src/raw.rs"]);
            to.symbols = vec![name.into()];
            to.details_keys = vec![key];
            raw_arch.rules.push(rule(
                &format!("RAW-{key_name}-{name}"),
                LintSeverity::Error,
                ArchRuleKind::ForbidDependency,
                Some(from),
                Some(to),
            ));
        }
    }
    drop(raw_conn);
    let raw_reader = acdd_index::db::CodeMapReader::open_raw_confined_readonly(&raw_db).unwrap();
    let raw_lint = raw_reader
        .run_lint_with_diff(
            &acdd_index::db::lint::LintRequest {
                target: None,
                paths: None,
                categories: Some(&[acdd_core::lint::LintCategory::Arch]),
                rule_ids: None,
                minimum_severity: Some(acdd_core::lint::LintSeverity::Warn),
                architecture: Some(&raw_arch),
                workspace_root: Some(parity_ws.root()),
                page: &page,
            },
            None,
        )
        .unwrap();
    let raw_live = evaluate_edit_pulse(
        Some(&raw_reader),
        &EditPulseRequest {
            workspace_root: parity_ws.root(),
            paths: &[String::from("src/typed.rs")],
            architecture: Some(&raw_arch),
            policy: &policy,
            git_baseline: None,
            adapter: None,
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    let persisted_raw: Vec<&str> = raw_lint["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["rule_id"].as_str())
        .filter(|id| id.starts_with("RAW-"))
        .collect();
    for (_, key_name) in TYPED_KEYS {
        for name in [
            "raw_null",
            "raw_empty_str",
            "raw_empty_list",
            "raw_empty_map",
            "raw_value",
        ] {
            let id = format!("RAW-{key_name}-{name}");
            let expected = name == "raw_value";
            assert_eq!(
                persisted_raw.contains(&id.as_str()),
                expected,
                "persisted {id}"
            );
            let live = raw_live.findings.iter().any(|f| f.message.contains(&id));
            assert_eq!(live, expected, "sqlite-live {id}: {:?}", raw_live.findings);
        }
    }
    for (mode, conn_opt) in [("db", Some(parity_conn.reader())), ("ram", None)] {
        let rep = evaluate_edit_pulse(
            conn_opt,
            &EditPulseRequest {
                workspace_root: parity_ws.root(),
                paths: &[
                    String::from("src/ext_sel.rs"),
                    String::from("app.py"),
                    String::from("src/typed.rs"),
                ],
                architecture: Some(&parity_arch),
                policy: &policy,
                git_baseline: None,
                adapter: None,
                link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
            },
        )
        .unwrap();
        let live_ext: Vec<usize> = rep
            .findings
            .iter()
            .filter(|f| f.message.contains("EXT-SELECTED-ONLY"))
            .map(|f| f.line)
            .collect();
        assert_eq!(
            live_ext,
            vec![3],
            "{mode} live pulse must match persisted lint (only selected_fn line 3): {:?}",
            rep.findings
        );
        let live_count = |id: &str| {
            rep.findings
                .iter()
                .filter(|f| f.message.contains(id))
                .count()
        };
        assert!(
            live_count("NODE-KIND-FUNCTION-ADMITS") > 0
                && live_count("NODE-KIND-METHOD-EXCLUDES") == 0,
            "{mode} live pulse must apply node_kinds like persisted lint: {:?}",
            rep.findings
        );
        assert!(
            live_count("DETAILS-KEY-ASYNC-ADMITS") > 0
                && live_count("DETAILS-KEY-IMPL-TRAIT-EXCLUDES") == 0,
            "{mode} live pulse must apply details_keys like persisted lint: {:?}",
            rep.findings
        );
        for (_, key_name) in TYPED_KEYS {
            for caller in ["wild", "shadow", "plain"] {
                assert_eq!(
                    live_count(&format!("TYPED-{key_name}-{caller}")) > 0,
                    typed_expected(key_name, caller),
                    "{mode} live pulse typed {key_name} on {caller}: {:?}",
                    rep.findings
                );
            }
        }
        assert!(
            !rep.findings
                .iter()
                .any(|f| f.message.contains("POSSIBLE-CONF-ONLY")),
            "{mode} live pulse must respect explicit confidences=[possible]: {:?}",
            rep.findings
        );
        assert!(
            !rep.findings
                .iter()
                .any(|f| f.message.contains("DEFAULT-EDGE-EXCLUDES-MUTATES")),
            "{mode} live pulse must exclude mutates when edge_kinds is omitted: {:?}",
            rep.findings
        );
        assert!(
            rep.findings
                .iter()
                .any(|f| f.message.contains("EXPLICIT-MUTATES-ONLY")),
            "{mode} live pulse must match mutates when edge_kinds=[mutates]: {:?}",
            rep.findings
        );
        let live_count = |rule_id: &str| {
            rep.findings
                .iter()
                .filter(|f| f.message.contains(rule_id))
                .count()
        };
        let live_target_count = |rule_id: &str, needle: &str| {
            rep.findings
                .iter()
                .filter(|f| f.message.contains(rule_id) && f.message.contains(needle))
                .count()
        };
        for rule_id in [
            "DEFAULT-ADMITS-POSSIBLE-CALLS",
            "EXPLICIT-POSSIBLE-ADMITS-UNION",
        ] {
            assert_eq!(
                live_count(rule_id),
                2,
                "{mode} live pulse {rule_id} must admit both union possible_calls targets: {:?}",
                rep.findings
            );
            assert_eq!(
                live_target_count(rule_id, "TargetA.maybe_target"),
                1,
                "{mode} live pulse {rule_id} must include TargetA.maybe_target once: {:?}",
                rep.findings
            );
            assert_eq!(
                live_target_count(rule_id, "TargetB.maybe_target"),
                1,
                "{mode} live pulse {rule_id} must include TargetB.maybe_target once: {:?}",
                rep.findings
            );
        }
        assert_eq!(
            live_count("EXACT-EXCLUDES-POSSIBLE-CALLS"),
            0,
            "{mode} live pulse must exclude possible_calls when confidences=[exact]: {:?}",
            rep.findings
        );
        assert_eq!(
            live_count("DEFAULT-ADMITS-EXACT-CALL"),
            1,
            "{mode} live pulse must admit exact call control under default confidences: {:?}",
            rep.findings
        );
        assert_eq!(
            live_count("EXPLICIT-EXACT-ADMITS-CALL"),
            1,
            "{mode} live pulse must admit exact call control under confidences=[exact]: {:?}",
            rep.findings
        );
    }

    // F2: shifting a modified public declaration (`compute`) below a newly added #[cfg(test)]
    // module covering its baseline line must preserve signature_changed at its new line with
    // external_callers and covering_tests.
    ws.write(
        "src/api.rs",
        "#[cfg(test)]\nmod shifted_tests {\n    #[test]\n    fn dummy() { assert_eq!(1, 1); }\n}\npub fn compute(x: i32, _shifted: bool) -> i32 { x + 1 }\n",
    );
    let f2_conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
    let f2_report = evaluate_edit_pulse(
        Some(f2_conn.reader()),
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[String::from("src/api.rs")],
            architecture: None,
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: None,
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    let shifted_sig = f2_report
        .findings
        .iter()
        .find(|f| f.kind == "signature_changed" && f.path == "src/api.rs")
        .expect("shifted public signature must still emit signature_changed");
    assert!(
        shifted_sig.message.contains("compute") && shifted_sig.line >= 6,
        "expected shifted `compute` at new line >= 6, got: {shifted_sig:?}"
    );
    assert!(
        !shifted_sig.external_callers.is_empty(),
        "shifted signature must retain external_callers: {shifted_sig:?}"
    );
    assert!(
        !shifted_sig.covering_tests.is_empty(),
        "shifted signature must retain covering_tests: {shifted_sig:?}"
    );
}

#[test]
fn live_edit_pulse_markdown_links_anchors_claims_and_broken_doc_edges() {
    let ws = Workspace::with_files(&[
        ("README.md", "# Project\n\n## Overview\nDetails.\n"),
        (
            "src/lib.rs",
            "pub mod governed;\npub fn existing_sym() -> i32 { 1 }\n",
        ),
        ("src/governed.rs", "pub fn governed_api() -> i32 { 7 }\n"),
        (
            "docs/arch.md",
            "# Architecture\n\nGoverns [`governed_api`](../src/governed.rs).\n\n## INV-GOV-1\nRule for [`governed_api`](../src/governed.rs).\n",
        ),
        (
            "docs/guide.md",
            "# Guide\n\nSee [valid](../README.md#overview) and [`existing_sym`](../src/lib.rs#L2-L2) and [web](https://example.com).\n",
        ),
    ]);
    ws.build();

    // Edit docs/guide.md with broken anchor, missing local anchor, and broken symbol claim;
    // simultaneously rename governed_api in src/governed.rs without touching docs/arch.md.
    ws.write(
        "docs/guide.md",
        "# Guide\n\n\
         Valid [readme](../README.md#overview) and [`existing_sym`](../src/lib.rs#L2-L2) and [ext](https://example.com).\n\
         Broken [anchor](../README.md#no-such-anchor).\n\
         Broken [local](#missing).\n\
         Broken [`missing_sym`](../src/lib.rs).\n",
    );
    ws.write(
        "src/governed.rs",
        "pub fn governed_api_renamed() -> i32 { 7 }\n",
    );

    let conn =
        LockedCodeMapSession::open_strict_readonly_snapshot(&ws.db(), ws.root(), None).unwrap();
    let policy = WorkspacePathPolicy::default();
    let report = evaluate_edit_pulse(
        Some(conn.reader()),
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[
                String::from("docs/guide.md"),
                String::from("src/governed.rs"),
            ],
            architecture: None,
            policy: &policy,
            git_baseline: None,
            adapter: None,
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();

    let doc_msgs: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.kind == "doc_link")
        .map(|f| f.message.as_str())
        .collect();
    assert!(
        doc_msgs.iter().any(|m| m.contains("no-such-anchor")),
        "expected broken external doc anchor in {doc_msgs:?}"
    );
    assert!(
        doc_msgs.iter().any(|m| m.contains("#missing")),
        "expected broken local anchor in {doc_msgs:?}"
    );
    assert!(
        doc_msgs.iter().any(|m| m.contains("missing_sym")),
        "expected broken symbol claim in {doc_msgs:?}"
    );
    assert!(
        !doc_msgs.iter().any(|m| m.contains("existing_sym")
            || m.contains("#overview")
            || m.contains("example.com")),
        "valid doc references falsely flagged: {doc_msgs:?}"
    );
    assert!(
        report.findings.iter().any(|f| {
            f.kind == "doc_link"
                && f.path == "src/governed.rs"
                && f.message.contains("governed_api")
                && f.message.contains("docs/arch.md")
        }),
        "expected broken incoming documents/governs edge finding on rename: {:?}",
        report.findings
    );

    // Verify dropped Workspace removes its temp root even after PermissionGuard cleanup.
    let dropped_root = {
        let tmp = Workspace::with_files(&[("src/a.rs", "pub fn a() {}\n")]);
        tmp.root().to_path_buf()
    };
    assert!(
        !dropped_root.exists(),
        "dropped Workspace left behind temp dir: {}",
        dropped_root.display()
    );
}

#[test]
fn live_edit_ast_pattern_combinators_and_node_scope_match_persisted_semantics_and_degrade_non_strict(
) {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        "src/m.rs",
        "fn target() {\n    foo(); bar();\n    foo(bar());\n}\nfn other() {\n    foo();\n}\n#[cfg(test)]\nmod tests {\n    fn target() {\n        foo();\n    }\n}\n",
    );
    ws.write("src/big.rs", &"fn big() { bar(); }\n".repeat(70));
    let yaml = "rules:
  - id: SCOPED
    kind: ast_pattern
    from: { paths: [\"src/m.rs\"], languages: [rust], symbols: [target] }
    ast_pattern: { any_of: ['foo($$$)', 'bar($$$)'], not: 'bar($$$)' }
  - id: BAD-LEAF
    kind: ast_pattern
    from: { paths: [\"src/m.rs\"], languages: [rust] }
    ast_pattern: { any_of: ['foo($$$)', '((('] }
  - id: LIMITED
    kind: ast_pattern
    from: { paths: [\"src/big.rs\"], languages: [rust] }
    ast_pattern: { pattern: 'foo($$$)', not: 'bar($$$)' }
";
    let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
    let report = evaluate_edit_pulse(
        None,
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[String::from("src/m.rs"), String::from("src/big.rs")],
            architecture: Some(&arch),
            policy: &WorkspacePathPolicy::default(),
            git_baseline: None,
            adapter: None,
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .expect("non-strict live pulse degrades instead of failing on match limits");
    let mut hits: Vec<(usize, &str)> = report
        .findings
        .iter()
        .filter(|f| f.kind == "rule" && f.message.contains("[SCOPED]"))
        .map(|f| (f.line, f.message.rsplit('`').nth(1).unwrap()))
        .collect();
    hits.sort();
    assert_eq!(
        hits,
        [(2, "foo()"), (3, "foo(bar())")],
        "{:?}",
        report.findings
    );
}

#[cfg(feature = "lang-typescript")]
#[test]
fn live_edit_ast_pattern_compile_failures_isolate_to_the_rule_and_grammar_pair() {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("src/a.ts", "foo(1);\n");
    ws.write("src/b.tsx", "foo(1);\n");
    let yaml = "rules:
  - id: TS-BAD
    kind: ast_pattern
    from: { paths: [\"src/*\"], languages: [typescript] }
    ast_pattern: { any_of: ['foo($$$)', '<Foo>bar'] }
  - id: TS-OK
    kind: ast_pattern
    from: { paths: [\"src/*\"], languages: [typescript] }
    ast_pattern: 'foo($$$)'
";
    let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
    let report = evaluate_edit_pulse(
        None,
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[String::from("src/a.ts"), String::from("src/b.tsx")],
            architecture: Some(&arch),
            policy: &WorkspacePathPolicy::default(),
            git_baseline: None,
            adapter: None,
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .expect("a grammar-specific compile failure must not abort the pulse");
    let hit = |rule: &str, path: &str| {
        report
            .findings
            .iter()
            .any(|f| f.path == path && f.message.contains(&format!("[{rule}]")))
    };
    assert!(
        hit("TS-OK", "src/a.ts") && hit("TS-OK", "src/b.tsx"),
        "{:?}",
        report.findings
    );
    assert!(
        hit("TS-BAD", "src/a.ts") && !hit("TS-BAD", "src/b.tsx"),
        "{:?}",
        report.findings
    );
}

/// Edit pulse and the host signature-scope check share this one diff: overloads stay distinct
/// and test-only callables (span or file role) never count as public surface.
#[cfg(all(feature = "lang-java", feature = "lang-rust"))]
#[test]
fn public_signature_diff_keeps_overloads_and_skips_test_surface() {
    use acdd_index::db::lint::changed_public_signatures;
    let java = |first: &str, last: &str| {
        format!("public class A {{\n    public void run({first}) {{}}\n    public void run({last}) {{}}\n}}\n")
    };
    let rust = |arg: &str| {
        format!("pub fn api({arg}) {{}}\n#[cfg(test)]\nmod tests {{\n    pub fn helper({arg}) {{}}\n}}\n")
    };
    for (path, language, base, live, expected) in [
        (
            "A.java",
            "java",
            java("int a", "String s"),
            java("int a", "String s"),
            vec![],
        ),
        (
            "A.java",
            "java",
            java("int a", "String s"),
            java("long a", "String s"),
            vec![("A.A.run", 2)],
        ),
        (
            "A.java",
            "java",
            java("int a", "String s"),
            java("int a", "char s"),
            vec![("A.A.run", 3)],
        ),
        (
            "A.java",
            "java",
            java("int a", "CharSequence s"),
            java("long a", "String s"),
            vec![("A.A.run", 2), ("A.A.run", 3)],
        ),
        // The replacement moves onto the removed overload's former line: both keep a line.
        (
            "A.java",
            "java",
            java("int a", "CharSequence s"),
            "public class A {\n\n    public void run(long a) {}\n}\n".to_owned(),
            vec![("A.A.run", 2), ("A.A.run", 3)],
        ),
        (
            "src/lib.rs",
            "rust",
            rust("a: u8"),
            rust("a: u16"),
            vec![("src.lib.api", 1)],
        ),
        (
            "tests/api.rs",
            "rust",
            rust("a: u8"),
            rust("a: u16"),
            vec![],
        ),
    ] {
        let base_typed = acdd_index::ast::extract_typed(path, language, &base).unwrap();
        let live_typed = acdd_index::ast::extract_typed(path, language, &live).unwrap();
        let changed: Vec<_> = changed_public_signatures(&base_typed, &live_typed)
            .into_iter()
            .map(|(node, line)| (node.qualname.as_str(), line))
            .collect();
        assert_eq!(changed, expected, "{path}: {live}");
    }
}

#[test]
fn live_signature_diff_follows_configured_file_roles() {
    let encoder = "src/protocol/test/encoder.rs";
    let control = "src/protocol/core/control.rs";
    let source = |ty: &str| format!("pub fn encode(a: {ty}) -> {ty} {{ a }}\n");
    let ws = Workspace::with_files(&[
        (
            "acdd.yaml",
            &format!("roots: [src]\nfile_roles:\n  production: [{encoder}]\n  test: [{control}]\n"),
        ),
        (encoder, &source("u8")),
        (control, &source("u8")),
    ]);
    ws.run_git(&["init", "-q"]).unwrap();
    ws.run_git(&["add", "."]).unwrap();
    ws.commit_git("baseline", None).unwrap();
    ws.write(encoder, &source("u16"));
    ws.write(control, &source("u16"));
    let adapter = acdd_core::config::load_checkout_adapter(ws.root()).unwrap();
    let policy = WorkspacePathPolicy::default();
    let report = evaluate_edit_pulse(
        None,
        &EditPulseRequest {
            workspace_root: ws.root(),
            paths: &[encoder.to_owned(), control.to_owned()],
            architecture: None,
            policy: &policy,
            git_baseline: Some("HEAD"),
            adapter: Some(&adapter),
            link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
        },
    )
    .unwrap();
    let changed: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.kind == "signature_changed")
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(
        changed,
        [encoder],
        "configured production path is signature-checked, configured test path is not: {:?}",
        report.findings
    );
}
