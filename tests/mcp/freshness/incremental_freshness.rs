use super::*;

#[test]
#[cfg(unix)]
fn excluded_entry_does_not_skip_unresolved_symlink_validation() {
    use std::os::unix::fs::symlink;
    let outside = Workspace::with_files(&[("file.rs", "pub fn outside() {}\n")]);
    let ws = Workspace::with_files(&[
        ("excluded.rs", "pub fn before() {}\n"),
        ("dir/file.rs", "pub fn inside() {}\n"),
    ]);
    let server = in_process_server(&ws);
    snapshot(&server).unwrap();
    fs::remove_file(ws.path("excluded.rs")).unwrap();
    fs::create_dir(ws.path("excluded.rs")).unwrap();
    fs::remove_dir_all(ws.path("dir")).unwrap();
    symlink(outside.root(), ws.path("dir")).unwrap();
    invalidate_mcp_connection_cache(&server.db).unwrap();
    let error = snapshot(&server).unwrap_err();
    assert!(format!("{error:#}").contains("dir/file.rs"), "{error:#}");
    fs::remove_file(ws.path("dir")).unwrap();
    drop(server);
}

fn alias_spelling_fixture(
    ws_files: &[(&str, &str)],
    linked_files: &[(&str, &str)],
) -> (Workspace, Workspace, PathBuf, PathBuf, Server) {
    let linked = Workspace::with_files(linked_files);
    let ws = Workspace::with_files(ws_files);
    fs::create_dir_all(ws.path(".acdd")).unwrap();
    let primary_alias = ws.path(".acdd/primary-alias");
    let linked_alias = ws.path(".acdd/linked-alias");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(ws.root(), &primary_alias).unwrap();
        std::os::unix::fs::symlink(linked.root(), &linked_alias).unwrap();
    }
    #[cfg(not(unix))]
    let (primary_alias, linked_alias) = (ws.root().to_path_buf(), linked.root().to_path_buf());
    ws.write(
        "acdd.yaml",
        &format!(
            "linked_workspaces:\n  - name: library\n    path: {}\n",
            linked_alias.display()
        ),
    );
    let server = Server::new(primary_alias.clone(), ws.db())
        .with_cache_dir(ws.path(".acdd/extraction-cache"));
    (ws, linked, primary_alias, linked_alias, server)
}

type AliasRenameCase = (bool, &'static str, &'static str, bool, bool, bool);

fn run_alias_renames(
    ws_files: &[(&str, &str)],
    linked_files: &[(&str, &str)],
    cases: &[AliasRenameCase],
) {
    let (ws, linked, primary_alias, linked_alias, server) =
        alias_spelling_fixture(ws_files, linked_files);
    let mut before = snapshot(&server).unwrap();
    let mut client = McpTestHarness::from_server(server.clone());

    fn spelling(root: &std::path::Path, path: &str) -> String {
        let path = std::path::Path::new(path);
        let parent = path.parent().unwrap();
        let expected = fs::canonicalize(root.join(path)).unwrap();
        fs::read_dir(root.join(parent))
            .unwrap()
            .map(|entry| entry.unwrap())
            .find(|entry| fs::canonicalize(entry.path()).unwrap() == expected)
            .unwrap()
            .file_name()
            .to_str()
            .map(|name| parent.join(name).to_string_lossy().into_owned())
            .unwrap()
    }
    for &(linked_owner, old, new, paired_linked, delete_after, uri) in cases {
        let owner = if linked_owner { &linked } else { &ws };
        let old_key = spelling(owner.root(), old);
        let prefix = if linked_owner { "[library]/" } else { "" };
        let suffix = if linked_owner { "/Foo.rs" } else { "" };
        let old_path = format!("{prefix}{old_key}{suffix}");
        assert!(before["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["path"] == old_path));
        fs::rename(owner.path(old), owner.path(new)).unwrap();
        if paired_linked {
            fs::rename(linked.path("Foo.rs"), linked.path("foo.rs")).unwrap();
        }
        let new_key = spelling(owner.root(), new);
        let new_path = format!("{prefix}{new_key}{suffix}");
        invalidate_mcp_connection_cache(&server.db).unwrap();
        if uri {
            let (_, response) = client
                .call(
                    "acdd_search",
                    json!({"pattern":"coordinate", "file_uris":true, "format":"markdown"}),
                )
                .unwrap();
            let text = response["result"]["content"][0]["text"].as_str().unwrap();
            let uri = ws.file_uri(new, Some(1));
            assert!(uri.ends_with("/a%20%23%25.rs#L1"), "{uri}");
            assert!(text.contains(&uri), "{text}");
        }
        let after = snapshot(&server).unwrap();
        let paths: Vec<_> = after["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| node["path"].as_str().unwrap())
            .collect();
        assert!(paths.contains(&new_path.as_str()), "{paths:?}");
        if paired_linked {
            assert!(paths.contains(&"[library]/foo.rs"), "{paths:?}");
        }
        if old_key != new_key {
            if !uri {
                assert_eq!(after["freshness"]["refresh"], "delta");
            }
            assert!(!paths.contains(&old_path.as_str()), "{paths:?}");
        }
        if delete_after {
            fs::remove_file(owner.path(&new_key)).unwrap();
            invalidate_mcp_connection_cache(&server.db).unwrap();
            before = snapshot(&server).unwrap();
            assert!(!before["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|node| node["path"] == new_path));
        } else {
            before = after;
        }
    }
    client.finish().unwrap();
    drop(server);
    #[cfg(unix)]
    {
        fs::remove_file(primary_alias).unwrap();
        fs::remove_file(linked_alias).unwrap();
    }
}

#[test]
fn same_server_refreshes_exact_spelling_and_linked_renames() {
    run_alias_renames(
        &[("Main.rs", "pub fn primary() {}\n")],
        &[
            ("Foo.rs", "pub fn linked() {}\n"),
            ("Parent/Foo.rs", "pub fn parent() {}\n"),
        ],
        &[
            (false, "Main.rs", "main.rs", true, false, false),
            (true, "Parent", "parent", false, false, false),
        ],
    );
}

#[test]
fn same_server_refreshes_case_alias_renames() {
    run_alias_renames(
        &[("case/Foo.rs", "pub fn renamed() {}\n")],
        &[],
        &[(false, "case/Foo.rs", "case/foo.rs", false, true, false)],
    );
}

#[test]
fn same_server_refreshes_unicode_alias_renames() {
    run_alias_renames(
        &[("unicode/caf\u{e9}.rs", "pub fn unicode() {}\n")],
        &[],
        &[(
            false,
            "unicode/caf\u{e9}.rs",
            "unicode/cafe\u{301}.rs",
            false,
            true,
            false,
        )],
    );
}

#[test]
fn same_server_refreshes_uri_percent_encoded_rename() {
    run_alias_renames(
        &[("old.rs", "pub fn coordinate() {}\n")],
        &[],
        &[(false, "old.rs", "a #%.rs", false, false, true)],
    );
}

fn assert_distinct_path_pair(first: &str, second: &str, case_sensitive: bool) {
    let ws = Workspace::with_files(&[("Main.rs", "pub fn primary() {}\n")]);
    if case_sensitive && acdd_core::fs::path_identity::is_case_insensitive_volume(ws.root()) {
        return;
    }
    let server = in_process_server(&ws);
    snapshot(&server).unwrap();

    ws.write(first, "pub fn upper() {}\n");
    invalidate_mcp_connection_cache(&server.db).unwrap();
    snapshot(&server).unwrap();
    ws.write(second, "pub fn lower() {}\n");
    if !case_sensitive {
        let entries = fs::read_dir(ws.root())
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("caf"))
            .count();
        if entries == 1 {
            return;
        }
        assert_eq!(entries, 2);
    }
    invalidate_mcp_connection_cache(&server.db).unwrap();
    let after = snapshot(&server).unwrap();
    for path in [first, second] {
        assert!(
            after["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|node| node["path"] == path),
            "{after}"
        );
    }
}

#[test]
fn same_server_preserves_case_distinct_paths() {
    assert_distinct_path_pair("Foo.rs", "foo.rs", true);
}

#[test]
fn same_server_preserves_unicode_distinct_paths() {
    assert_distinct_path_pair("caf\u{e9}.rs", "cafe\u{301}.rs", false);
}

#[test]
fn same_server_refreshes_linked_workspace_mutations_and_cold_parity() {
    let (ws, linked, primary_alias, linked_alias, server) = alias_spelling_fixture(
        &[("Main.rs", "pub fn primary() {}\n")],
        &[
            ("parent/Foo.rs", "pub fn parent() {}\n"),
            ("lib.rs", "pub fn before() {}\n"),
        ],
    );

    enum Mutation {
        Write(&'static str),
        Rename(&'static str),
        Delete,
    }
    for (mutation, expected_path, expected_name) in [
        (
            Mutation::Write("pub fn changed() {}\n"),
            Some("[library]/lib.rs"),
            Some("changed"),
        ),
        (
            Mutation::Rename("next.rs"),
            Some("[library]/next.rs"),
            Some("changed"),
        ),
        (Mutation::Delete, None, None),
    ] {
        let before = snapshot(&server).unwrap();
        let old = if matches!(mutation, Mutation::Delete) {
            "next.rs"
        } else {
            "lib.rs"
        };
        assert!(before["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["path"] == format!("[library]/{old}")));
        match mutation {
            Mutation::Write(source) => linked.write(old, source),
            Mutation::Rename(new) => fs::rename(linked.path(old), linked.path(new)).unwrap(),
            Mutation::Delete => fs::remove_file(linked.path(old)).unwrap(),
        }
        invalidate_mcp_connection_cache(&server.db).unwrap();
        let after = snapshot(&server).unwrap();
        let node =
            after["nodes"].as_array().unwrap().iter().find(|node| {
                node["path"] == "[library]/lib.rs" || node["path"] == "[library]/next.rs"
            });
        assert_eq!(
            node.map(|node| node["path"].as_str().unwrap()),
            expected_path
        );
        assert_eq!(
            node.map(|node| node["name"].as_str().unwrap()),
            expected_name
        );
        assert_eq!(after["freshness"]["refresh"], "delta");
    }
    let after = snapshot(&server).unwrap();
    let cold = ws.path(".acdd/cold-spellings.sqlite");
    crate::harness::with_build_permit(|| ws.build_to(&cold));
    let cold_rows =
        crate::sqlite_fixture::sql_rows(&cold, "SELECT path FROM files ORDER BY path;").unwrap();
    let cold_paths: Vec<String> = cold_rows
        .into_iter()
        .filter_map(|row| row["path"].as_str().map(str::to_owned))
        .collect();
    let paths: Vec<_> = after["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, cold_paths);
    assert!(cold_paths
        .iter()
        .any(|path| path == "[library]/parent/Foo.rs"));
    let cold_root = crate::sqlite_fixture::output_root(&cold).unwrap();
    assert_eq!(after["output_root"], cold_root);
    fs::remove_file(cold).unwrap();
    drop(server);
    #[cfg(unix)]
    {
        fs::remove_file(primary_alias).unwrap();
        fs::remove_file(linked_alias).unwrap();
    }
}

#[test]
fn same_server_refreshes_add_edit_rename_and_delete() {
    enum Mutation {
        Write(&'static str),
        SameMtime(&'static str),
        Rename(&'static str),
        Delete,
    }
    struct Case {
        path: &'static str,
        mutation: Mutation,
        expected: &'static [(&'static str, &'static str, u64)],
    }
    let ws = Workspace::with_files(&[("first.rs", "pub fn first() {}\n")]);
    let server = in_process_server(&ws);
    let mut before = snapshot(&server).unwrap();
    for case in [
        Case {
            path: "added.rs",
            mutation: Mutation::Write("pub fn added() {}\n"),
            expected: &[("added.rs", "added", 1), ("first.rs", "first", 1)],
        },
        Case {
            path: "first.rs",
            mutation: Mutation::SameMtime("pub fn after_() {}\n"),
            expected: &[("added.rs", "added", 1), ("first.rs", "after_", 1)],
        },
        Case {
            path: "first.rs",
            mutation: Mutation::Write("pub fn current() {\n    let value = 1;\n}\n"),
            expected: &[("added.rs", "added", 1), ("first.rs", "current", 3)],
        },
        Case {
            path: "first.rs",
            mutation: Mutation::Write(
                "pub fn current() {\n    let value = 1;\n    let next = value + 1;\n}\n",
            ),
            expected: &[("added.rs", "added", 1), ("first.rs", "current", 4)],
        },
        Case {
            path: "added.rs",
            mutation: Mutation::Rename("renamed.rs"),
            expected: &[("first.rs", "current", 4), ("renamed.rs", "added", 1)],
        },
        Case {
            path: "first.rs",
            mutation: Mutation::Delete,
            expected: &[("renamed.rs", "added", 1)],
        },
    ] {
        match case.mutation {
            Mutation::Write(source) => ws.write(case.path, source),
            Mutation::SameMtime(source) => {
                let path = ws.path(case.path);
                let modified = fs::metadata(&path).unwrap().modified().unwrap();
                ws.write(case.path, source);
                fs::File::options()
                    .write(true)
                    .open(path)
                    .unwrap()
                    .set_times(fs::FileTimes::new().set_modified(modified))
                    .unwrap();
            }
            Mutation::Rename(new) => fs::rename(ws.path(case.path), ws.path(new)).unwrap(),
            Mutation::Delete => fs::remove_file(ws.path(case.path)).unwrap(),
        }
        invalidate_mcp_connection_cache(&server.db).unwrap();
        let after = snapshot(&server).unwrap();
        let nodes = after["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), case.expected.len());
        for (node, &(path, name, end_line)) in nodes.iter().zip(case.expected) {
            assert_eq!(node["path"], path);
            assert_eq!(node["name"], name);
            assert_eq!(node["end_line"], end_line);
        }
        assert_ne!(before["corpus_hash"], after["corpus_hash"]);
        assert_ne!(before["output_root"], after["output_root"]);
        assert_eq!(after["freshness"]["status"], "source_inventory_matched");
        assert_eq!(after["freshness"]["output_root"], after["output_root"]);
        assert_eq!(after["freshness"]["corpus_hash"], after["corpus_hash"]);
        assert_eq!(after["freshness"]["refresh"], "delta");
        before = after;
    }
}

#[test]
fn external_delta_invalidates_cached_connection_without_another_write() {
    let ws = Workspace::with_files(&[("main.rs", "pub fn before() {}\n")]);
    let server = in_process_server(&ws);
    snapshot(&server).unwrap();
    ws.write("main.rs", "pub fn after() {}\n");
    let delta = crate::harness::delta_workspace_json(&ws, &server.db, &["main.rs"]).unwrap();
    let identity = db_file_identity(&server.db).unwrap();
    let after = snapshot(&server).unwrap();
    assert_eq!(after["nodes"][0]["name"], "after");
    assert_eq!(after["output_root"], delta["output_root"]);
    assert_eq!(after["freshness"]["refresh"], "none");
    assert_eq!(identity, db_file_identity(&server.db).unwrap());
}

#[cfg(unix)]
fn assert_cold_rebuild_reader_coordination(active: bool) {
    use std::os::unix::fs::MetadataExt;
    let ws = Workspace::with_files(&[("main.rs", "pub fn before() {}\n")]);
    let server = in_process_server(&ws);
    let second = in_process_server(&ws);
    let before_snap = snapshot(&server).unwrap();
    let second_before = snapshot(&second).unwrap();
    assert_eq!(before_snap["nodes"][0]["name"], "before");
    assert_eq!(second_before["nodes"][0]["name"], "before");
    assert_eq!(before_snap["corpus_hash"], second_before["corpus_hash"]);
    let inode = fs::metadata(&server.db).unwrap().ino();
    let reader = active.then(|| {
        let server = server.clone();
        std::thread::spawn(move || snapshot(&server))
    });
    ws.write("main.rs", "pub fn after() {}\n");
    let report = crate::harness::with_build_permit(|| {
        crate::harness::run_code_rpc(
            ws.root(),
            &server.db,
            &acdd_core::ports::code_client::CodeRequest::Build {
                output: None,
                adapter_path: None,
                full: true,
            },
        )
    })
    .unwrap();
    if let Some(reader) = reader {
        let snap = reader.join().unwrap().unwrap();
        let name = snap["nodes"][0]["name"].as_str().unwrap_or("");
        assert!(
            name == "before" || name == "after",
            "unexpected name: {name}"
        );
    }
    assert!(
        matches!(
            report,
            acdd_core::ports::code_client::CodeResponse::Build(_)
        ),
        "{report:?}"
    );
    assert_ne!(fs::metadata(&server.db).unwrap().ino(), inode);
    let after_snap = snapshot(&server).unwrap();
    let second_after = snapshot(&second).unwrap();
    assert_eq!(after_snap["nodes"][0]["name"], "after");
    assert_eq!(second_after["nodes"][0]["name"], "after");
    assert_eq!(after_snap["corpus_hash"], second_after["corpus_hash"]);
    assert_ne!(after_snap["corpus_hash"], before_snap["corpus_hash"]);
    assert_eq!(after_snap["output_root"], second_after["output_root"]);
    assert_ne!(after_snap["output_root"], before_snap["output_root"]);
    assert_eq!(
        crate::sqlite_fixture::sql_scalar(&server.db, "PRAGMA quick_check;")
            .unwrap()
            .as_deref(),
        Some("ok")
    );
}

#[test]
#[cfg(unix)]
fn cold_rebuild_proceeds_without_active_reader() {
    assert_cold_rebuild_reader_coordination(false);
}

#[test]
#[cfg(unix)]
fn cold_rebuild_waits_for_active_mcp_reader_before_rename() {
    assert_cold_rebuild_reader_coordination(true);
}

#[test]
fn unchanged_warm_reads_and_metadata_only_touch_do_not_rewrite_database() {
    let mut sources = Vec::new();
    for i in 0..64 {
        sources.push((
            format!("src/file_{i}.rs"),
            format!("pub fn value_{i}() {{}}\n"),
        ));
    }
    let files: Vec<_> = sources
        .iter()
        .map(|(path, source)| (path.as_str(), source.as_str()))
        .collect();
    let ws = Workspace::with_files(&files);
    let server = in_process_server(&ws);
    let before = snapshot(&server).unwrap();
    let identity = db_file_identity(&server.db).unwrap();
    let bytes = fs::read(&server.db).unwrap();
    let mut elapsed = Vec::new();
    for _ in 0..5 {
        let current = snapshot(&server).unwrap();
        assert_eq!(current["corpus_hash"], before["corpus_hash"]);
        assert_eq!(current["output_root"], before["output_root"]);
        assert_eq!(current["freshness"]["refresh"], "none");
        assert_eq!(current["freshness"]["files_checked"], 64);
        assert_eq!(current["freshness"]["inventory_scan_ms"], 0.0);
        elapsed.push(current["freshness"]["inventory_scan_ms"].as_f64().unwrap());
    }
    fs::File::options()
        .write(true)
        .open(ws.path("src/file_0.rs"))
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(SystemTime::now()))
        .unwrap();
    let touched = snapshot(&server).unwrap();
    assert_eq!(touched["output_root"], before["output_root"]);
    assert_eq!(touched["corpus_hash"], before["corpus_hash"]);
    assert_eq!(touched["freshness"]["refresh"], "none");
    assert_eq!(touched["freshness"]["files_checked"], 64);
    assert_eq!(identity, db_file_identity(&server.db).unwrap());
    assert_eq!(bytes, fs::read(&server.db).unwrap());
    eprintln!("64-file warm source inventory scans (ms): {elapsed:?}");
}
