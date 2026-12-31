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
    let out = reader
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
        .unwrap();
    out["rows"]["items"]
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
