use crate::common::Workspace;
use acdd_index::db::{commitments, reader};
use acdd_index::pipeline as writer;
use rusqlite::Connection;

#[test]
fn unchanged_input_cold_builds_have_the_same_root_after_reindex_and_vacuum() {
    let workspace = Workspace::new();
    let source = workspace.path("source");
    workspace.write(
        "source/src/lib.rs",
        "pub fn stable_build_fixture() -> &'static str { \"unchanged\" }\n",
    );
    let first_db = workspace.path("first.sqlite");
    let first_report = writer::build(&source, &first_db, None).unwrap();
    let first_root = first_report["output_root"].as_str().unwrap().to_owned();
    let first_conn = Connection::open(&first_db).unwrap();
    first_conn
        .execute_batch("REINDEX; ANALYZE; VACUUM;")
        .unwrap();
    let stored_root_after_maintenance: String = first_conn
        .query_row(
            "SELECT value FROM metadata WHERE key='output_root'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        stored_root_after_maintenance, first_root,
        "valid index maintenance must preserve the stored Merkle root"
    );
    commitments::verify(&first_conn).expect("the maintained database still verifies");
    drop(first_conn);

    let second_db = workspace.path("second.sqlite");
    let second_report = writer::build(&source, &second_db, None).unwrap();
    let second_root = second_report["output_root"].as_str().unwrap();
    assert_eq!(
        second_root, first_root,
        "identical unchanged source must produce the same cold-build Merkle root"
    );
    commitments::verify(&Connection::open(&second_db).unwrap())
        .expect("the second cold build verifies");

    #[cfg(feature = "lang-rust")]
    {
        let skel_source = workspace.path("skel-source");
        let cache_dir = workspace.path("extraction-cache");
        workspace.write(
            "skel-source/src/lib.rs",
            "pub fn alpha(x: i32) -> i32 {\n    let a = x + 1;\n    let b = a * 2;\n    let c = b - 3;\n    c\n}\n",
        );
        workspace.write(
            "skel-source/src/extra.rs",
            "pub fn beta(y: i32) -> i32 {\n    let a = y + 10;\n    let b = a * 20;\n    let c = b - 30;\n    c\n}\n",
        );
        let read_skeletons =
            |db: &std::path::Path, path: &str| -> Option<Vec<(String, Vec<u64>)>> {
                let conn = Connection::open(db).unwrap();
                let blob: Option<Vec<u8>> = rusqlite::OptionalExtension::optional(conn.query_row(
                    "SELECT skeleton_blob FROM statement_skeletons WHERE path=?1",
                    [path],
                    |row| row.get(0),
                ))
                .unwrap();
                blob.map(|b| acdd_index::typed_facts::decode_statement_skeletons(&b).unwrap())
            };
        let db1 = workspace.path("cold-skel.sqlite");
        let cold_report = writer::build(&skel_source, &db1, None).unwrap();
        let cold_root = cold_report["output_root"].as_str().unwrap().to_owned();
        let lib_skels =
            read_skeletons(&db1, "src/lib.rs").expect("cold build writes src/lib.rs skeletons");
        assert!(!lib_skels.is_empty() && lib_skels[0].1.iter().any(|&h| h != 0));
        assert!(read_skeletons(&db1, "src/extra.rs").is_some());
        {
            let conn = Connection::open(&db1).unwrap();
            let domains: Vec<String> = conn
                .prepare("SELECT DISTINCT domain FROM domain_commitments ORDER BY domain")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert!(!domains.iter().any(|d| d == "statement_skeletons"));
            conn.execute(
                "DELETE FROM statement_skeletons WHERE path='src/lib.rs'",
                [],
            )
            .unwrap();
            commitments::verify(&conn)
                .expect("deleting non-committed statement_skeletons keeps seal valid");
        }
        let db2 = workspace.path("cached-skel.sqlite");
        let cached_report = writer::build(&skel_source, &db2, None).unwrap();
        assert_eq!(cached_report["output_root"].as_str().unwrap(), cold_root);
        assert!(
            cached_report["pipeline"]
                .get("extraction_cache_hits")
                .is_none(),
            "retired extraction_cache_hits report key must not be emitted"
        );
        assert!(
            !cache_dir.exists(),
            "retired ExtractionCache directory must not be created"
        );
        assert_eq!(read_skeletons(&db2, "src/lib.rs"), Some(lib_skels.clone()));
        assert!(read_skeletons(&db2, "src/extra.rs").is_some());
        workspace.write(
            "skel-source/src/lib.rs",
            "pub fn alpha(x: i32) -> i32 {\n    let a = x + 99;\n    let b = a * 2;\n    let c = b - 3;\n    let d = c + 4;\n    d\n}\n",
        );
        std::fs::remove_file(skel_source.join("src/extra.rs")).unwrap();
        writer::build(&skel_source, &db2, None).unwrap();
        let updated_skels =
            read_skeletons(&db2, "src/lib.rs").expect("delta updates src/lib.rs skeletons");
        assert_ne!(updated_skels, lib_skels);
        assert!(read_skeletons(&db2, "src/extra.rs").is_none());
    }
}

#[cfg(feature = "lang-rust")]
#[test]
fn built_nodes_keep_owner_paths_and_repeatable_merkle_leaves() {
    #[derive(Clone, Copy, Debug)]
    enum EdgeMutation {
        DeleteFirstEdge,
        ChangeFirstEdgeLine,
    }

    #[derive(Clone, Copy, Debug)]
    enum SchemaMutation {
        UnsupportedSchemaVersion,
        PreviousSchemaVersion,
        LegacyIndexSemantics,
        ForeignCompiledCapability,
    }

    let edge_mutations = [
        EdgeMutation::DeleteFirstEdge,
        EdgeMutation::ChangeFirstEdgeLine,
    ];
    let schema_mutations = [
        SchemaMutation::UnsupportedSchemaVersion,
        SchemaMutation::PreviousSchemaVersion,
        SchemaMutation::LegacyIndexSemantics,
        SchemaMutation::ForeignCompiledCapability,
    ];
    let edge_sql = |mutation| {
        match mutation {
        EdgeMutation::DeleteFirstEdge => {
            "DELETE FROM edges WHERE (src_hash,kind,dst_hash)=(SELECT src_hash,kind,dst_hash FROM edges LIMIT 1)"
        }
        EdgeMutation::ChangeFirstEdgeLine => {
            "UPDATE edges SET line=line+1 WHERE (src_hash,kind,dst_hash)=(SELECT src_hash,kind,dst_hash FROM edges LIMIT 1)"
        }
    }
    };
    let schema_sql = |mutation| {
        match mutation {
        SchemaMutation::UnsupportedSchemaVersion => {
            "UPDATE metadata SET value='23' WHERE key='schema_version'"
        }
        SchemaMutation::PreviousSchemaVersion => {
            "UPDATE metadata SET value='21' WHERE key='schema_version'"
        }
        SchemaMutation::LegacyIndexSemantics => {
            "UPDATE metadata SET value='15' WHERE key='schema_version'; UPDATE metadata SET value='old-v15-semantics' WHERE key='index_semantics_version'"
        }
        SchemaMutation::ForeignCompiledCapability => {
            "UPDATE metadata SET value='languages=go;subsystems=' WHERE key='compiled_capability'"
        }
    }
    };
    let edge_label = |mutation| match mutation {
        EdgeMutation::DeleteFirstEdge => "delete first edge",
        EdgeMutation::ChangeFirstEdgeLine => "change first edge line",
    };
    let schema_label = |mutation| match mutation {
        SchemaMutation::UnsupportedSchemaVersion => "unsupported schema version",
        SchemaMutation::PreviousSchemaVersion => "previous schema version",
        SchemaMutation::LegacyIndexSemantics => "legacy index semantics",
        SchemaMutation::ForeignCompiledCapability => "foreign compiled capability",
    };
    let read_owner_leaf = |path: &std::path::Path| -> (i64, Vec<u8>) {
        let conn = Connection::open(path).unwrap();
        commitments::verify(&conn).expect("built database verifies");
        let owner: i64 = conn
            .query_row(
                "SELECT path_id FROM path_dictionary WHERE path='a.rs'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let node_count: i64 = conn
            .query_row(
                "SELECT count(*) FROM nodes WHERE owner_path_id=?1",
                [owner],
                |row| row.get(0),
            )
            .unwrap();
        let digest: Vec<u8> = conn
            .query_row(
                "SELECT digest FROM domain_commitments WHERE domain='nodes' AND owner_id=?1",
                [owner],
                |row| row.get(0),
            )
            .unwrap();
        (node_count, digest)
    };

    let workspace = Workspace::new();
    let source = workspace.path("source");
    workspace.write("source/a.rs", "pub fn exported() {}\n");
    let first = workspace.path("first.sqlite");
    let second = workspace.path("second.sqlite");
    writer::build(&source, &first, None).unwrap();
    writer::build(&source, &second, None).unwrap();

    let (first_node_count, first_digest) = read_owner_leaf(&first);
    let (_second_node_count, second_digest) = read_owner_leaf(&second);
    assert!(first_node_count > 0);
    assert_eq!(first_digest.len(), 32);
    assert_eq!(first_digest, second_digest);

    let restore_built_seed = |database: &std::path::Path| {
        let source_conn = Connection::open(&second).unwrap();
        let mut destination_conn = Connection::open(database).unwrap();
        rusqlite::backup::Backup::new(&source_conn, &mut destination_conn)
            .unwrap()
            .run_to_completion(256, std::time::Duration::ZERO, None)
            .unwrap();
    };

    for mutation in edge_mutations {
        let database = workspace.path("corruption.sqlite");
        restore_built_seed(&database);
        drop(reader::open(&database, &source).unwrap());
        let conn = Connection::open(&database).unwrap();
        let rows_changed = conn.execute(edge_sql(mutation), []).unwrap();
        assert_eq!(rows_changed, 1, "{}", edge_label(mutation));
        assert!(
            commitments::verify(&conn).is_err(),
            "{}",
            edge_label(mutation)
        );
        drop(conn);
        assert!(
            reader::open(&database, &source).is_err(),
            "{}",
            edge_label(mutation)
        );
    }

    let conn = Connection::open(&first).unwrap();
    conn.execute_batch("CREATE TEMP TABLE victim AS SELECT src_hash AS hash FROM edges LIMIT 1; DELETE FROM nodes WHERE node_hash IN (SELECT hash FROM victim)").unwrap();
    assert!(commitments::verify(&conn).is_err());
    drop(conn);

    for mutation in schema_mutations {
        let legacy = workspace.path("legacy.sqlite");
        restore_built_seed(&legacy);
        let conn = Connection::open(&legacy).unwrap();
        conn.execute_batch(schema_sql(mutation)).unwrap();
        drop(conn);
        assert!(
            reader::open(&legacy, &source).is_err()
                && reader::open_strict_readonly_snapshot(&legacy, &source, None).is_err(),
            "{}",
            schema_label(mutation)
        );
        writer::build(&source, &legacy, None).unwrap();
        let conn = reader::open(&legacy, &source).unwrap();
        let schema_after_rebuild: String = conn
            .query_row(
                "SELECT value FROM metadata WHERE key='schema_version'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            schema_after_rebuild,
            acdd_core::config::ENGINE_SCHEMA_VERSION,
            "{}",
            schema_label(mutation)
        );
        commitments::verify(&conn).expect("rebuilt schema verifies");
    }
}

#[test]
fn read_only_query_only_verification_uses_temporary_logical_fts_views() {
    let workspace = Workspace::with_files(&[
        ("src/lib.rs", "pub fn stable_node_posting() {}\n"),
        ("docs/17.md", "# Stable title\n\nstable content\n"),
    ]);
    let path = workspace.db();
    workspace.build_to(&path);

    // Keep a writer connection open in WAL mode so `-shm` remains materialized for `SQLITE_OPEN_READ_ONLY` on macOS
    // and the writer can commit concurrently with `reader`'s snapshot.
    let writer = Connection::open(&path).unwrap();
    writer.pragma_update(None, "journal_mode", "WAL").unwrap();
    let reader = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("read-only fixture open succeeds");
    reader.pragma_update(None, "query_only", true).unwrap();
    commitments::verify(&reader).expect("query-only verification succeeds");
    let query_only_mode: i64 = reader
        .query_row("PRAGMA query_only", [], |row| row.get(0))
        .unwrap();
    assert_eq!(query_only_mode, 1, "verification restores query_only mode");

    reader.execute_batch("BEGIN").unwrap();
    let _: String = reader
        .query_row(
            "SELECT value FROM metadata WHERE key='output_root'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    writer
        .execute_batch("BEGIN IMMEDIATE; DELETE FROM node_search WHERE rowid=1; INSERT INTO node_search(rowid,search_text) VALUES(1,'changed posting'); COMMIT;")
        .unwrap();
    commitments::verify(&reader).expect("the active snapshot sees its original sealed state");
    reader.execute_batch("ROLLBACK").unwrap();
    assert!(
        commitments::verify(&reader).is_err(),
        "a new snapshot sees the unsealed mutation"
    );
}

#[cfg(feature = "lang-rust")]
#[test]
fn delta_appended_dictionary_entries_keep_cold_output_root_parity() {
    let workspace = crate::common::Workspace::new();
    let source = workspace.path("source");
    workspace.write("source/lib.rs", "pub fn caller() { zeta_missing(); }\n");
    let delta_db = workspace.path("delta.sqlite");
    acdd_index::pipeline::build(&source, &delta_db, None).unwrap();
    // `alpha_missing` sorts before the stored entry, so delta ids diverge from a sorted cold build.
    workspace.write(
        "source/lib.rs",
        "pub fn caller() { zeta_missing(); alpha_missing(); }\n",
    );
    acdd_index::pipeline::delta_with_selection(
        &source,
        &delta_db,
        &["lib.rs".into()],
        None,
        Some(&workspace.path("cache")),
    )
    .unwrap();
    let cold_db = workspace.path("cold.sqlite");
    acdd_index::pipeline::build(&source, &cold_db, None).unwrap();

    let read = |path: &std::path::Path| -> (String, Vec<String>) {
        let conn = rusqlite::Connection::open(path).unwrap();
        commitments::verify(&conn).unwrap();
        let root = conn
            .query_row(
                "SELECT value FROM metadata WHERE key='output_root'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let expressions = conn
            .prepare("SELECT expression FROM coverage_expressions WHERE expression LIKE '%_missing' ORDER BY expression_id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        (root, expressions)
    };
    let (delta_root, delta_ids) = read(&delta_db);
    let (cold_root, cold_ids) = read(&cold_db);
    assert_eq!(cold_ids, ["alpha_missing", "zeta_missing"]);
    assert_eq!(delta_ids, ["zeta_missing", "alpha_missing"]);
    assert_eq!(delta_root, cold_root, "output_root ignores dictionary ids");
}
