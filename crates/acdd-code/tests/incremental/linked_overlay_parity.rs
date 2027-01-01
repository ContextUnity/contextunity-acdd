#![cfg(feature = "lang-python")]

use acdd_code::pipeline::CodeMapStore;
use acdd_code::{reader::codemap::CodeMapReader, store::facade::overlay};
use std::fs;
use std::path::{Path, PathBuf};

fn git(dir: &Path, args: &[&str]) {
    let mut full_args = vec![
        "-c",
        "commit.gpgsign=false",
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
    ];
    full_args.extend_from_slice(args);
    let out = acdd_core::git::git_command(dir, &full_args).expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn query_ids(reader: &CodeMapReader, sql: &str) -> Vec<String> {
    let page = acdd_core::response::QueryOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        Some(100),
        0,
        None,
        None,
    )
    .unwrap();
    let out = serde_json::to_value(
        reader
            .query_with_path_options(
                "sql",
                Some(sql),
                None,
                &acdd_code::spectrum::traversal::GraphQueryOptions {
                    lint: None,
                    depth: 1,
                    direction: acdd_code::spectrum::traversal::ImpactDirection::Inbound,
                    coverage: acdd_core::response::CoverageOptions::default(),
                    page: &page,
                },
            )
            .unwrap(),
    )
    .unwrap();
    out["data"]["rows"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("unexpected sql response shape: {out}"))
        .iter()
        .map(|row| match row {
            serde_json::Value::Array(arr) => arr[0].as_str().expect("string cell").to_owned(),
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Object(obj) => obj
                .values()
                .next()
                .and_then(serde_json::Value::as_str)
                .expect("string cell")
                .to_owned(),
            other => other.to_string(),
        })
        .collect()
}

fn assert_custom_db_preserves_composed_staging(
    primary_root: &Path,
    primary_db: &Path,
    overlay_path: &Path,
    base_app_py: &str,
) {
    let overlays_dir = overlay_path.parent().unwrap();
    let composed_path = PathBuf::from(format!("{}.composed.sqlite", overlay_path.display()));
    let composed_staging = overlays_dir.join(format!(
        ".{}.composed.sqlite.tmp-99999-0",
        overlay_path.file_name().unwrap().to_str().unwrap()
    ));
    fs::write(&composed_staging, b"active-composed-staging").unwrap();
    let primary_lock_path = PathBuf::from(format!("{}.lock", primary_db.display()));
    let primary_shared = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&primary_lock_path)
        .unwrap();
    primary_shared.lock_shared().unwrap();
    let composed_exclusive = acdd_code::store::cache::exclusive_lock(&composed_path).unwrap();
    let custom_db = primary_root.join(".acdd/custom-isolated.sqlite");
    CodeMapStore::new(primary_root, &custom_db)
        .build(None)
        .unwrap();
    assert!(
        composed_staging.is_file(),
        "custom cold build must not prune active composed staging file under non-canonical lock"
    );
    fs::write(
        primary_root.join("src/app.py"),
        "def app_main():\n    return 3\n",
    )
    .unwrap();
    CodeMapStore::new(primary_root, &custom_db)
        .delta(&[PathBuf::from("src/app.py")], None)
        .unwrap();
    assert!(
        composed_staging.is_file(),
        "custom delta build must not prune active composed staging file under non-canonical lock"
    );
    fs::write(primary_root.join("src/app.py"), base_app_py).unwrap();
    drop(composed_exclusive);
    drop(primary_shared);
    for sidecar in [
        custom_db.clone(),
        PathBuf::from(format!("{}.verified.json", custom_db.display())),
        PathBuf::from(format!("{}.lock", custom_db.display())),
    ] {
        if sidecar.exists() {
            fs::remove_file(sidecar).unwrap();
        }
    }
    // Subsequent canonical primary build acquires canonical primary lock and prunes the now-stale staging file.
    CodeMapStore::new(primary_root, primary_db)
        .build(None)
        .unwrap();
    assert!(
        !composed_staging.exists(),
        "canonical primary build must prune stale composed staging file once locks are released"
    );
}

#[test]
fn linked_worktree_overlay_parity_and_policy_drift_matrix() {
    let container = acdd_core::fs::temp::ScopedTempDir::create("acdd-ov-parity").unwrap();
    let primary_root = container.path().join("primary");
    let sibling_root = container.path().join("sibling");
    let other_sibling_root = container.path().join("other_sibling");
    fs::create_dir_all(primary_root.join("src")).unwrap();
    fs::create_dir_all(sibling_root.join("src")).unwrap();
    fs::create_dir_all(other_sibling_root.join("src")).unwrap();

    let base_acdd_yaml = "roots:\n  - src\nlinked_workspaces:\n  - name: sibling\n    path: \"../sibling\"\n    roots:\n      - src\n";
    let base_app_py = "def app_main():\n    return 1\n";
    fs::write(primary_root.join("acdd.yaml"), base_acdd_yaml).unwrap();
    fs::write(primary_root.join("src/app.py"), base_app_py).unwrap();
    fs::write(
        sibling_root.join("src/lib.py"),
        "def sibling_helper():\n    return 42\n",
    )
    .unwrap();
    fs::write(
        other_sibling_root.join("src/extra.py"),
        "def extra_helper():\n    return 99\n",
    )
    .unwrap();

    git(&primary_root, &["init", "-b", "main"]);
    git(&primary_root, &["add", "-A"]);
    git(&primary_root, &["commit", "-m", "initial"]);

    // Place the linked worktree under primary/.worktrees so checkout-relative ../sibling does NOT exist.
    let wt_dir = primary_root.join(".worktrees/wt-linked");
    fs::create_dir_all(wt_dir.parent().unwrap()).unwrap();
    git(
        &primary_root,
        &[
            "worktree",
            "add",
            "-b",
            "wt-linked",
            wt_dir.to_str().unwrap(),
            "HEAD",
        ],
    );
    assert!(
        !wt_dir.join("../sibling").exists(),
        "checkout-relative ../sibling must not exist from linked worktree"
    );

    let primary_db = primary_root.join(".acdd/code-map.sqlite");
    let wt_db = wt_dir.join(".acdd/code-map.sqlite");
    let overlay_path = overlay::overlay_path_for_worktree(&primary_root, &wt_dir).unwrap();

    // Missing primary code-map fails closed without creating a per-worktree DB.
    fs::write(wt_dir.join("src/app.py"), "def app_main():\n    return 2\n").unwrap();
    let missing_err = CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[PathBuf::from("src/app.py")], None)
        .unwrap_err();
    assert!(
        missing_err.to_string().contains("PRIMARY_INDEX_MISSING"),
        "unexpected err: {missing_err}"
    );
    assert!(!wt_db.exists());

    // Build primary index with the sibling linked workspace.
    CodeMapStore::new(&primary_root, &primary_db)
        .build(None)
        .unwrap();

    // Unchanged worktree (0 modified files) leaves overlay absent with zero drift.
    fs::write(wt_dir.join("src/app.py"), base_app_py).unwrap();
    CodeMapStore::new(&wt_dir, &wt_db).delta(&[], None).unwrap();
    assert!(
        !wt_db.exists(),
        "linked worktree must never create a per-worktree code-map.sqlite"
    );
    assert!(
        !overlay_path.exists(),
        "unchanged worktree delta should leave overlay absent"
    );

    // One modified worktree file writes overlay under primary/.acdd/overlays/ and preserves sibling symbols.
    fs::write(wt_dir.join("src/app.py"), "def app_main():\n    return 2\n").unwrap();
    CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[PathBuf::from("src/app.py")], None)
        .unwrap();
    assert!(!wt_db.exists());
    assert!(
        overlay_path.is_file(),
        "overlay sqlite should exist at {}",
        overlay_path.display()
    );
    assert!(
        overlay_path.starts_with(primary_root.canonicalize().unwrap().join(".acdd/overlays")),
        "overlay must live under primary/.acdd/overlays: {}",
        overlay_path.display()
    );

    let composed = CodeMapReader::open_with_overlay(&primary_db, &overlay_path).unwrap();
    let sibling_ids = query_ids(
        &composed,
        "SELECT id FROM nodes WHERE name='sibling_helper' ORDER BY id",
    );
    assert!(
        sibling_ids
            .iter()
            .any(|id| id.contains("[sibling]/src/lib.py") && id.contains("sibling_helper")),
        "composed overlay reader must expose sibling linked symbol: {sibling_ids:?}"
    );
    let primary_files = query_ids(&composed, "SELECT path FROM files ORDER BY path");
    assert!(
        primary_files.contains(&"src/app.py".to_owned()),
        "composed overlay reader must retain modified primary file: {primary_files:?}"
    );
    drop(composed);

    // F5: persistent stdio-serve over linked overlay sees overlay-only symbol without creating wt_db
    fs::write(
        wt_dir.join("src/app.py"),
        "def app_main():\n    return 2\n\ndef overlay_rpc_only():\n    return 77\n",
    )
    .unwrap();
    let f5_resps = run_stdio_serve(
        &wt_dir,
        &[
            serde_json::to_string(&acdd_core::ports::code_client::CodeRequest::Delta {
                modified: vec!["src/app.py".to_owned()],
                adapter: None,
            })
            .unwrap(),
            serde_json::to_string(&acdd_core::ports::code_client::CodeRequest::OverlayMeta {})
                .unwrap(),
            serde_json::to_string(&acdd_core::ports::code_client::CodeRequest::Search {
                query: "overlay_rpc_only".to_owned(),
                scope: acdd_core::ports::code_client::CodeSearchScope::Code,
                path: None,
                kind: None,
                limit: None,
                exact: false,
                offset: None,
                generation: None,
                detail: None,
                scope_name: None,
                include_preview: false,
                classification: None,
                include_pulse: false,
                include_excerpt: false,
                doc_type: None,
            })
            .unwrap(),
            serde_json::to_string(&acdd_core::ports::code_client::CodeRequest::Read {
                path: None,
                selector: Some("overlay_rpc_only".to_owned()),
                mode: acdd_core::ports::code_client::CodeReadMode::Snippet,
                start_line: None,
                line_count: None,
                pattern: None,
                regex: false,
                context: None,
                baseline: None,
                paths: vec![],
                include_hints: false,
                leading_lines: None,
                max_body_lines: None,
                source_offset: None,
                limit: None,
                offset: None,
                generation: None,
                detail: None,
                active_node_run: None,
                active_node_scope: None,
                active_node_baseline: None,
                active_node_claim_tree: None,
                active_node_in_place: false,
                active_node_has_command: false,
                admitted_scope: vec![],
                protected_paths: vec![],
            })
            .unwrap(),
        ],
    );
    assert_eq!(f5_resps.len(), 4);
    assert!(matches!(
        &f5_resps[0],
        acdd_core::ports::code_client::CodeResponse::Delta {
            report: acdd_core::ports::code_client::DeltaReport::Overlay {
                base_tree_anchor,
                modified_files: 1,
                ..
            },
        } if !base_tree_anchor.is_empty()
    ));
    assert!(matches!(
        &f5_resps[1],
        acdd_core::ports::code_client::CodeResponse::OverlayMeta { meta: Some(_) }
    ));
    assert!(matches!(
        &f5_resps[2],
        acdd_core::ports::code_client::CodeResponse::Search(s) if s.total >= 1 && s.matches.iter().any(|m| m.name == "overlay_rpc_only")
    ));
    assert!(matches!(
        &f5_resps[3],
        acdd_core::ports::code_client::CodeResponse::Read(r)
            if r.source.as_deref().unwrap_or(&r.content).contains("def overlay_rpc_only()")
    ));
    assert!(!wt_db.exists(), "linked overlay RPC must not create wt_db");

    // Custom DB cold/delta builds must NOT prune canonical `.acdd/overlays/` while canonical
    // shared lock + composed exclusive lock are held (protects active composed staging files).
    assert_custom_db_preserves_composed_staging(
        &primary_root,
        &primary_db,
        &overlay_path,
        base_app_py,
    );
    let overlays_dir = overlay_path.parent().unwrap();

    // Orphan overlay artifact pruning via primary cold build: preserve live overlay sidecars,
    // actively locked `.lock` files, and symlinks; unlink orphan tmp/journal/wal/shm/lint-report/unlocked-lock.
    let live_wal = PathBuf::from(format!("{}-wal", overlay_path.display()));
    let live_lint = PathBuf::from(format!(
        "{}.composed.sqlite.lint-report-0.json",
        overlay_path.display()
    ));
    let live_lock = PathBuf::from(format!("{}.composed.sqlite.lock", overlay_path.display()));
    fs::write(&live_wal, b"live").unwrap();
    fs::write(&live_lint, b"{}").unwrap();
    fs::write(&live_lock, b"").unwrap();
    let orphans = [
        overlays_dir.join(".dead.sqlite.tmp-99999-0"),
        overlays_dir.join("dead.sqlite-journal"),
        overlays_dir.join("dead.sqlite-wal"),
        overlays_dir.join("dead.sqlite-shm"),
        overlays_dir.join("dead.sqlite.composed.sqlite-wal"),
        overlays_dir.join("dead.sqlite.lint-report-0.json"),
        overlays_dir.join("dead.sqlite.composed.sqlite.lint-report-superset.json"),
        overlays_dir.join("dead.sqlite.composed.sqlite.lock"),
    ];
    for p in &orphans {
        fs::write(p, b"orphan").unwrap();
    }
    let active_lock_path = overlays_dir.join("active.sqlite.composed.sqlite.lock");
    let active_lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&active_lock_path)
        .unwrap();
    active_lock.lock().unwrap();
    let stale_primary = overlays_dir.join("stale.sqlite");
    fs::write(&stale_primary, b"not a valid overlay").unwrap();
    let stale_lock_path = overlays_dir.join("stale.sqlite.composed.sqlite.lock");
    let stale_lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&stale_lock_path)
        .unwrap();
    stale_lock.lock().unwrap();
    #[cfg(unix)]
    let (symlink_target, symlink_lock, stale_journal_symlink) = {
        let target = container.path().join("outside-lock-target.txt");
        fs::write(&target, b"keep").unwrap();
        let link = overlays_dir.join("sym.sqlite.lock");
        let stale_journal = overlays_dir.join("stale.sqlite-journal");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        std::os::unix::fs::symlink(&target, &stale_journal).unwrap();
        (target, link, stale_journal)
    };
    CodeMapStore::new(&primary_root, &primary_db)
        .build(None)
        .unwrap();
    assert!(
        overlay_path.is_file() && live_wal.is_file() && live_lint.is_file() && live_lock.is_file(),
        "live worktree overlay and sidecars must survive primary build pruning"
    );
    assert!(
        active_lock_path.is_file() && stale_lock_path.is_file(),
        "actively flock-held .lock files (orphan and stale-primary) must not be unlinked"
    );
    assert!(
        !stale_primary.exists(),
        "stale primary overlay must be pruned"
    );
    #[cfg(unix)]
    {
        assert!(
            symlink_target.is_file(),
            "symlink target must not be touched"
        );
        assert!(
            fs::symlink_metadata(&symlink_lock).is_ok()
                && fs::symlink_metadata(&stale_journal_symlink).is_ok(),
            "symlink entries (standalone and stale-bundle sidecar) must not be followed or unlinked"
        );
        fs::remove_file(&symlink_lock).unwrap();
        fs::remove_file(&stale_journal_symlink).unwrap();
    }
    for p in &orphans {
        assert!(
            !p.exists(),
            "orphan artifact must be pruned: {}",
            p.display()
        );
    }
    drop(active_lock);
    drop(stale_lock);
    CodeMapStore::new(&primary_root, &primary_db)
        .build(None)
        .unwrap();
    assert!(
        !active_lock_path.exists() && !stale_lock_path.exists(),
        "unlocked dead .lock files must be pruned once locks are released"
    );
    fs::remove_file(&live_wal).unwrap();
    fs::remove_file(&live_lint).unwrap();

    // Non-git workspace with empty or temp-only `.acdd/overlays/` skips `git worktree list`.
    let non_git = container.path().join("non_git_workspace");
    fs::create_dir_all(non_git.join(".acdd/overlays")).unwrap();
    fs::write(non_git.join("acdd.yaml"), "roots:\n  - src\n").unwrap();
    fs::create_dir_all(non_git.join("src")).unwrap();
    fs::write(non_git.join("src/a.py"), "def f():\n    return 1\n").unwrap();
    let non_git_tmp = non_git.join(".acdd/overlays/.orphan.sqlite.tmp-1-0");
    fs::write(&non_git_tmp, b"tmp").unwrap();
    CodeMapStore::new(&non_git, &non_git.join(".acdd/code-map.sqlite"))
        .build(None)
        .unwrap();
    assert!(
        !non_git_tmp.exists(),
        "orphan tmp pruned without git worktree list"
    );

    // Policy drift matrix: add, remove, and repoint auto-fall back to a local standalone index
    // and clear the stale overlay bundle instead of failing with OVERLAY_POLICY_DRIFT.
    let drift_cases = [
        (
            "add",
            "roots:\n  - src\nlinked_workspaces:\n  - name: sibling\n    path: \"../sibling\"\n    roots:\n      - src\n  - name: other\n    path: \"../other_sibling\"\n    roots:\n      - src\n",
        ),
        ("remove", "roots:\n  - src\n"),
        (
            "repoint",
            "roots:\n  - src\nlinked_workspaces:\n  - name: sibling\n    path: \"../other_sibling\"\n    roots:\n      - src\n",
        ),
    ];
    for (case, yaml) in drift_cases {
        // Re-seed a real overlay bundle before each row so cleanup is verified per case.
        fs::write(wt_dir.join("acdd.yaml"), base_acdd_yaml).unwrap();
        CodeMapStore::new(&wt_dir, &wt_db)
            .delta(&[PathBuf::from("src/app.py")], None)
            .unwrap();
        assert!(
            overlay_path.is_file(),
            "case {case} must start with live overlay"
        );

        let verified = PathBuf::from(format!("{}.verified.json", overlay_path.display()));
        fs::write(&verified, "{}").unwrap();
        assert!(verified.is_file());
        fs::write(wt_dir.join("acdd.yaml"), yaml).unwrap();
        CodeMapStore::new(&wt_dir, &wt_db)
            .delta(&[PathBuf::from("src/app.py")], None)
            .unwrap_or_else(|err| {
                panic!("drift case {case} must fall back to local standalone build: {err}")
            });
        assert!(wt_db.is_file(), "drift case {case} must build local DB");
        assert!(
            !overlay_path.exists() && !verified.exists(),
            "drift case {case} must remove stale overlay and verified sidecar"
        );
        // Subsequent delta routes cleanly to the standalone local DB.
        CodeMapStore::new(&wt_dir, &wt_db)
            .delta(&[PathBuf::from("src/app.py")], None)
            .unwrap_or_else(|err| panic!("follow-up delta after {case} fallback failed: {err}"));
        fs::remove_file(&wt_db).unwrap();
    }
    fs::write(wt_dir.join("acdd.yaml"), base_acdd_yaml).unwrap();

    // Manifest-only drift: re-seed overlay, add a dependency manifest, verify auto-fallback.
    CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[PathBuf::from("src/app.py")], None)
        .unwrap();
    assert!(overlay_path.is_file());
    fs::write(
        wt_dir.join("pyproject.toml"),
        "[project]\nname = \"drift\"\n",
    )
    .unwrap();
    CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[PathBuf::from("src/app.py")], None)
        .expect("manifest-only drift must auto-fall back to local standalone DB");
    assert!(wt_db.is_file(), "manifest-only drift must build local DB");
    assert!(
        !overlay_path.exists(),
        "manifest-only drift must clear overlay"
    );
    fs::remove_file(&wt_db).unwrap();

    // Cold-publication failure row: re-seed overlay, fail inside before_publish, verify
    // primary lock is already released, overlay bundle is removed, and no local DB remains.
    fs::remove_file(wt_dir.join("pyproject.toml")).unwrap();
    CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[PathBuf::from("src/app.py")], None)
        .unwrap();
    assert!(overlay_path.is_file());
    let verified = PathBuf::from(format!("{}.verified.json", overlay_path.display()));
    fs::write(&verified, "{}").unwrap();
    assert!(verified.is_file());
    fs::write(wt_dir.join("acdd.yaml"), "roots:\n  - src\n").unwrap();
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let err = acdd_code::pipeline::delta_with_selection_and_guard(
        &wt_dir,
        &wt_db,
        &[PathBuf::from("src/app.py")],
        None,
        Some(&|| {
            if calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
                let _lock = acdd_code::store::cache::exclusive_lock(&primary_db)
                    .expect("primary_db lock must be released before cold publish");
                anyhow::bail!("injected cold publish failure");
            }
            Ok(())
        }),
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("injected cold publish failure"),
        "unexpected publish failure: {err}"
    );
    assert!(
        !wt_db.exists(),
        "failed cold publish must not leave local DB"
    );
    assert!(
        !overlay_path.exists() && !verified.exists(),
        "failed fallback must not leave stale overlay or verified sidecar"
    );
    // Failed overlay unlink surfaces an error instead of falling through silently.
    fs::write(wt_dir.join("acdd.yaml"), base_acdd_yaml).unwrap();
    CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[PathBuf::from("src/app.py")], None)
        .unwrap();
    let wal_blocker = PathBuf::from(format!("{}-wal", overlay_path.display()));
    fs::create_dir(&wal_blocker).unwrap();
    fs::write(wt_dir.join("acdd.yaml"), "roots:\n  - src\n").unwrap();
    let unlink_err = CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[PathBuf::from("src/app.py")], None)
        .unwrap_err();
    assert!(
        unlink_err
            .to_string()
            .contains("failed to remove overlay artifact"),
        "unexpected unlink error: {unlink_err}"
    );
    fs::remove_dir(&wal_blocker).unwrap();
    fs::write(wt_dir.join("acdd.yaml"), base_acdd_yaml).unwrap();

    // Removing the sibling directory after primary build triggers auto-fallback to a local
    // standalone DB (skipping the missing linked workspace) instead of OVERLAY_POLICY_DRIFT.
    fs::remove_dir_all(&sibling_root).unwrap();
    CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[PathBuf::from("src/app.py")], None)
        .expect("removed sibling must auto-fall back to local standalone DB");
    assert!(wt_db.is_file(), "fallback must build local standalone DB");
    assert!(
        !overlay_path.exists(),
        "fallback must not leave stale overlay"
    );
}

fn run_stdio_serve(
    root: &Path,
    frames: &[String],
) -> Vec<acdd_core::ports::code_client::CodeResponse> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_acdd-code"))
        .args(["-C", root.to_str().unwrap(), "stdio-serve"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn stdio-serve");
    {
        let stdin = child.stdin.as_mut().unwrap();
        for f in frames {
            writeln!(stdin, "{f}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "stdio-serve failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).expect("typed NDJSON response"))
        .collect()
}

fn lint_detail_req(
    lint_op: acdd_core::ports::code_client::CodeLintOp,
    categories: Vec<String>,
    path: Option<&str>,
    rule_id: Option<&str>,
) -> acdd_core::ports::code_client::CodeRequest {
    acdd_core::ports::code_client::CodeRequest::LintDetail {
        lint_op,
        categories,
        path: path.map(str::to_owned),
        rule_id: rule_id.map(|r| r.parse().unwrap()),
        allow_path: None,
        rule_ids: vec![],
        minimum_severity: None,
        diff_paths: None,
        baseline_ref: None,
        staged: false,
        no_baseline: false,
        no_cache: false,
        limit: None,
        offset: None,
        generation: None,
    }
}

#[test]
fn fresh_process_delta_and_stdio_serve_core_rpcs() {
    use acdd_core::ports::code_client::{
        CodeHandshake, CodeLintOp, CodeRequest, CodeResponse, DeltaReport,
    };
    use std::process::Command;

    let tmp = acdd_core::fs::temp::ScopedTempDir::create("acdd-w4c1-delta").unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("acdd.yaml"),
        "roots:\n  - src\ndocs:\n  - README.md\n",
    )
    .unwrap();
    fs::write(
        root.join("README.md"),
        "# Guide\n\nHello documentation body.\n",
    )
    .unwrap();
    fs::write(root.join("src/app.py"), "def hello():\n    return 1\n").unwrap();
    git(root, &["init", "-q"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "init"]);

    let bin = env!("CARGO_BIN_EXE_acdd-code");
    let build_status = Command::new(bin)
        .args(["-C", root.to_str().unwrap(), "build"])
        .status()
        .expect("run acdd-code build");
    assert!(build_status.success(), "cold build failed");

    // Modify source with an unreasoned # noqa post-commit (#4107 + F4 ratchet diff)
    fs::write(
        root.join("src/app.py"),
        "def hello():\n    return 2  # noqa\n\ndef extra():\n    return hello()\n",
    )
    .unwrap();
    let hs = CodeHandshake::current().unwrap();
    let frames = [
        serde_json::to_string(&CodeRequest::Handshake { client: hs }).unwrap(),
        "   ".to_owned(),
        "{malformed".to_owned(),
        serde_json::to_string(&CodeRequest::Delta {
            modified: vec!["src/app.py".to_owned()],
            adapter: None,
        })
        .unwrap(),
        serde_json::to_string(&CodeRequest::OverlayMeta {}).unwrap(),
        serde_json::to_string(&lint_detail_req(CodeLintOp::Rules, vec![], None, None)).unwrap(),
        serde_json::to_string(&CodeRequest::Read {
            path: Some("src/app.py".to_owned()),
            selector: None,
            mode: acdd_core::ports::code_client::CodeReadMode::Lines,
            start_line: Some(1),
            line_count: Some(2),
            pattern: None,
            regex: false,
            context: None,
            baseline: None,
            paths: vec![],
            include_hints: false,
            leading_lines: None,
            max_body_lines: None,
            source_offset: None,
            limit: None,
            offset: None,
            generation: None,
            detail: None,
            active_node_run: None,
            active_node_scope: None,
            active_node_baseline: None,
            active_node_claim_tree: None,
            active_node_in_place: false,
            active_node_has_command: false,
            admitted_scope: vec![],
            protected_paths: vec![],
        })
        .unwrap(),
        serde_json::to_string(&CodeRequest::Read {
            path: None,
            selector: Some("hello".to_owned()),
            mode: acdd_core::ports::code_client::CodeReadMode::Snippet,
            start_line: None,
            line_count: None,
            pattern: None,
            regex: false,
            context: None,
            baseline: None,
            paths: vec![],
            include_hints: false,
            leading_lines: None,
            max_body_lines: None,
            source_offset: None,
            limit: None,
            offset: None,
            generation: None,
            detail: None,
            active_node_run: None,
            active_node_scope: None,
            active_node_baseline: None,
            active_node_claim_tree: None,
            active_node_in_place: false,
            active_node_has_command: false,
            admitted_scope: vec![],
            protected_paths: vec![],
        })
        .unwrap(),
        serde_json::to_string(&CodeRequest::Search {
            query: "hello".to_owned(),
            scope: acdd_core::ports::code_client::CodeSearchScope::Code,
            path: None,
            kind: None,
            limit: None,
            exact: false,
            offset: None,
            generation: None,
            detail: None,
            scope_name: None,
            include_preview: false,
            classification: None,
            include_pulse: false,
            include_excerpt: false,
            doc_type: None,
        })
        .unwrap(),
        serde_json::to_string(&CodeRequest::Search {
            query: "documentation".to_owned(),
            scope: acdd_core::ports::code_client::CodeSearchScope::Docs,
            path: None,
            kind: None,
            limit: None,
            exact: false,
            offset: None,
            generation: None,
            detail: None,
            scope_name: None,
            include_preview: false,
            classification: None,
            include_pulse: false,
            include_excerpt: false,
            doc_type: None,
        })
        .unwrap(),
        serde_json::to_string(&CodeRequest::GetDoc {
            target: "README.md".to_owned(),
            section: None,
            detail: acdd_core::ports::code_client::CodeDocDetail::Full,
            limit: None,
            offset: None,
            generation: None,
            include_candidates: false,
        })
        .unwrap(),
        serde_json::to_string(&CodeRequest::AstGrep {
            pattern: "def $NAME(): $$$BODY".to_owned(),
            language: Some("python".to_owned()),
            path: Some("src/app.py".to_owned()),
            limit: None,
            offset: None,
            generation: None,
        })
        .unwrap(),
        serde_json::to_string(&lint_detail_req(
            CodeLintOp::Report,
            vec![],
            Some("src/app.py"),
            None,
        ))
        .unwrap(),
        serde_json::to_string(&lint_detail_req(
            CodeLintOp::Ratchets,
            vec![],
            Some("src/app.py"),
            None,
        ))
        .unwrap(),
        serde_json::to_string(&lint_detail_req(
            CodeLintOp::Ratchets,
            vec!["syntax".to_owned()],
            Some("src/app.py"),
            Some("syntax.suppression_growth"),
        ))
        .unwrap(),
        serde_json::to_string(&lint_detail_req(
            CodeLintOp::Ratchets,
            vec!["arch".to_owned()],
            Some("src/app.py"),
            Some("syntax.suppression_growth"),
        ))
        .unwrap(),
        serde_json::to_string(&CodeRequest::Lint {
            categories: vec![],
            path: None,
            live_edit: Some("src/app.py".to_owned()),
        })
        .unwrap(),
        serde_json::to_string(&CodeRequest::EditPulse {
            paths: vec!["src/app.py".to_owned()],
            git_baseline: Some("HEAD".to_owned()),
            adapter: None,
        })
        .unwrap(),
    ];
    let resps = run_stdio_serve(root, &frames);
    assert_eq!(resps.len(), 17);
    assert!(matches!(resps[0], CodeResponse::Handshake { .. }));
    assert!(matches!(resps[1], CodeResponse::Error { .. }));
    assert!(matches!(
        &resps[2],
        CodeResponse::Delta {
            report: DeltaReport::IncrementalDelta {
                output_root,
                changed_files: 1,
                affected_owners: 1,
                ..
            },
        } if !output_root.is_empty()
    ));
    assert!(matches!(resps[3], CodeResponse::OverlayMeta { meta: None }));
    assert!(matches!(resps[4], CodeResponse::LintDetail { .. }));
    match &resps[5] {
        CodeResponse::Read(r) => {
            assert!(r.content.contains("def hello()"), "got: {}", r.content);
            assert!(!r.content.trim_start().starts_with('{'));
        }
        other => panic!("expected Read lines response, got {other:?}"),
    }
    match &resps[6] {
        CodeResponse::Read(r) => {
            assert_eq!(r.path, "src/app.py");
            let body = r.source.as_deref().unwrap_or(&r.content);
            assert!(body.contains("def hello()"), "got: {body}");
        }
        other => panic!("expected Read snippet response, got {other:?}"),
    }
    match &resps[7] {
        CodeResponse::Search(s) => {
            assert!(s.total >= 1 && !s.matches.is_empty(), "code search: {s:?}");
        }
        other => panic!("expected code Search response, got {other:?}"),
    }
    match &resps[8] {
        CodeResponse::Search(s) => {
            assert!(s.total >= 1 && !s.matches.is_empty(), "doc search: {s:?}");
        }
        other => panic!("expected doc Search response, got {other:?}"),
    }
    match &resps[9] {
        CodeResponse::GetDoc(d) => {
            let has_body = d.content.contains("Hello documentation body.")
                || d.sections.as_ref().is_some_and(|s| {
                    s.items.iter().any(|it| {
                        it.content
                            .as_deref()
                            .unwrap_or("")
                            .contains("Hello documentation body.")
                    })
                });
            assert!(has_body, "doc body: {d:?}");
        }
        other => panic!("expected GetDoc response, got {other:?}"),
    }
    match &resps[10] {
        CodeResponse::AstGrep(a) => {
            let page = a.matches.as_ref().expect("ast_grep matches page");
            assert!(
                page.total.unwrap_or(0) >= 1 && !page.items.is_empty(),
                "ast_grep: {a:?}"
            );
        }
        other => panic!("expected AstGrep response, got {other:?}"),
    }
    match (&resps[11], &resps[12]) {
        (
            CodeResponse::LintDetail {
                lint_op: CodeLintOp::Report,
                summary: r_sum,
                findings: r_findings,
                ..
            },
            CodeResponse::LintDetail {
                lint_op: CodeLintOp::Ratchets,
                summary: rat_sum,
                findings: rat_findings,
                ..
            },
        ) => {
            assert!(r_sum.rules_evaluated > 0);
            assert_eq!(r_findings.len(), r_sum.errors + r_sum.warnings);
            assert!(
                !r_findings
                    .iter()
                    .any(|f| f.rule_id.as_str() == "syntax.suppression_growth"),
                "Report must not emit diff-only suppression_growth: {r_findings:?}"
            );
            assert!(rat_sum.rules_evaluated > 0);
            assert!(
                rat_findings
                    .iter()
                    .any(|f| f.rule_id.as_str() == "syntax.suppression_growth"),
                "Ratchets must emit suppression_growth for new # noqa: {rat_findings:?}"
            );
        }
        other => panic!("expected Report+Ratchets responses, got {other:?}"),
    }
    assert!(matches!(
        &resps[13],
        CodeResponse::LintDetail {
            lint_op: CodeLintOp::Ratchets,
            findings,
            ..
        } if findings.iter().any(|f| f.rule_id.as_str() == "syntax.suppression_growth")
    ));
    assert!(matches!(
        &resps[14],
        CodeResponse::LintDetail {
            lint_op: CodeLintOp::Ratchets,
            findings,
            ..
        } if findings.is_empty()
    ));
    assert!(matches!(
        &resps[15],
        CodeResponse::Error { code, .. }
            if code == acdd_core::errors::ErrorCode::WorkflowSchemaInvalid.as_str()
    ));
    assert!(matches!(
        &resps[16],
        CodeResponse::EditPulse { checked_paths, .. } if checked_paths.iter().any(|p| p == "src/app.py")
    ));

    // CLI lint --live-edit rejects --categories with exit code 2 and uses HEAD baseline.
    let bad_cli = Command::new(bin)
        .args([
            "-C",
            root.to_str().unwrap(),
            "lint",
            "--live-edit",
            "src/app.py",
            "--categories",
            "docs",
        ])
        .output()
        .expect("run acdd-code lint --live-edit --categories");
    assert_eq!(bad_cli.status.code(), Some(2));
    fs::write(root.join("src/app.py"), "def hello(arg):\n    return arg\n").unwrap();
    let live_out = Command::new(bin)
        .args([
            "-C",
            root.to_str().unwrap(),
            "lint",
            "--live-edit",
            "src/app.py",
        ])
        .output()
        .expect("run acdd-code lint --live-edit");
    assert!(live_out.status.success());
    let live_resp: CodeResponse =
        serde_json::from_slice(&live_out.stdout).expect("decode EditPulse CLI response");
    assert!(
        matches!(
            &live_resp,
            CodeResponse::EditPulse { findings, .. }
                if findings.iter().any(|f| f.kind == "signature_changed")
        ),
        "expected signature_changed from HEAD baseline, got: {live_resp:?}"
    );

    // Explicit categories=[docs] fails closed with FeatureDisabled when modules.docs is false.
    fs::write(
        root.join("acdd.yaml"),
        "roots:\n  - src\nmodules:\n  code: true\n  docs: false\n",
    )
    .unwrap();
    let docs_gated = run_stdio_serve(
        root,
        &[
            serde_json::to_string(&CodeRequest::Lint {
                categories: vec!["docs".to_owned()],
                path: None,
                live_edit: None,
            })
            .unwrap(),
            serde_json::to_string(&lint_detail_req(
                CodeLintOp::Report,
                vec!["docs".to_owned()],
                None,
                None,
            ))
            .unwrap(),
        ],
    );
    assert_eq!(docs_gated.len(), 2);
    for resp in &docs_gated {
        assert!(
            matches!(
                resp,
                CodeResponse::Error { code, .. }
                    if code == acdd_core::errors::ErrorCode::FeatureDisabled.as_str()
            ),
            "expected FeatureDisabled for docs category when docs module disabled, got: {resp:?}"
        );
    }

    // Public OverlayMeta accessor returns None when absent, Err when corrupt
    let primary_db = root.join(".acdd/code-map.sqlite");
    assert!(
        overlay::read_validated_overlay_meta(&primary_db, &root.join(".acdd/missing.sqlite"))
            .unwrap()
            .is_none()
    );
    let corrupt = root.join(".acdd/corrupt.sqlite");
    fs::write(&corrupt, b"not a sqlite db").unwrap();
    assert!(overlay::read_validated_overlay_meta(&primary_db, &corrupt).is_err());

    // Validated overlay metadata checks anchor against primary output_root
    let fake_ov = root.join(".acdd/stale-anchor.sqlite");
    let conn = rusqlite::Connection::open(&fake_ov).unwrap();
    conn.execute_batch("CREATE TABLE overlay_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
        .unwrap();
    let schema_str = acdd_core::config::ENGINE_SCHEMA_VERSION.to_string();
    for (k, v) in [
        ("base_tree_oid", "0000000000000000"),
        ("overlay_generation", "g1"),
        ("worktree_path", "wt"),
        ("schema_version", schema_str.as_str()),
        ("manifest_digest", "m1"),
    ] {
        conn.execute("INSERT INTO overlay_meta VALUES (?1, ?2)", [k, v])
            .unwrap();
    }
    drop(conn);
    let err = overlay::read_validated_overlay_meta(&primary_db, &fake_ov).unwrap_err();
    assert!(
        err.to_string().contains("OVERLAY_STALE_ANCHOR"),
        "expected OVERLAY_STALE_ANCHOR, got: {err}"
    );
}
