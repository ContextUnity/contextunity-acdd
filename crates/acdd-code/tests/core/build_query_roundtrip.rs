use crate::common::Workspace;
use acdd_code::pipeline as writer;
use acdd_code::store::reader;
use acdd_core::response::{QueryOptions, ResponsePolicy};

fn assert_readme_mtime_matches_disk(
    ws: &Workspace,
    db: &std::path::Path,
) -> (rusqlite::Connection, f64) {
    let connection = reader::open(db, ws.root()).unwrap();
    let mtime: f64 = connection
        .query_row(
            "SELECT mtime FROM doc_sections WHERE path='README.md' LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let expected = std::fs::metadata(ws.path("README.md"))
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    assert!((mtime - expected).abs() < 0.001);
    (connection, expected)
}

#[test]
fn cold_build_roundtrip_query_suite() {
    let ws = Workspace::new();
    ws.write(
        "src/main.py",
        r#"
class Service:
    def execute(self):
        return helper()

def helper():
    return 42
"#,
    );
    ws.write(
        "README.md",
        r#"# Workspace Documentation
## Standards
All handlers must be asynchronous and tested.
See `ServiceClient`.
"#,
    );

    let db_path = ws.root().join("code_map.sqlite");
    let build_wall_start = std::time::Instant::now();
    let report = writer::build(ws.root(), &db_path, None).expect("cold build failed");
    let build_wall_ms = build_wall_start.elapsed().as_secs_f64() * 1000.0;
    assert!(!report.output_root.is_empty());
    assert!(report.nodes.unwrap_or(0) > 0);
    assert!(report.files >= 2);
    assert_eq!(
        report.node_row_count, report.nodes,
        "cold build reports the number of node rows inserted"
    );
    assert!(
        report.node_row_insert_ms.is_some(),
        "cold build reports node-row batch insertion time"
    );
    assert!(report.rows_ms.is_some());
    assert!(report.link_ms.is_some_and(|ms| ms.is_finite() && ms >= 0.0));
    assert!(report.scan_ms.is_some());
    assert!(report
        .components_ms
        .is_some_and(|ms| ms.is_finite() && ms >= 0.0));
    assert_eq!(report.output, db_path.display().to_string());
    assert!(report.persist_ms.is_some());
    assert_eq!(report.cleanup_error, None);
    assert!(report.verify_ms.is_some());
    assert!(report.publish_ms.is_some());
    assert!(report.elapsed_ms.unwrap_or(-1.0) >= 0.0);
    let extract_wall_ms = report
        .extract_wall_ms
        .expect("cold build reports explicit wall-clock pipeline duration");
    assert!(extract_wall_ms.is_finite() && extract_wall_ms >= 0.0);
    assert!(
        extract_wall_ms <= build_wall_ms,
        "extract_wall_ms ({extract_wall_ms}) must be bounded by total build duration ({build_wall_ms})"
    );
    #[cfg(unix)]
    {
        let extract_cpu_ms = report
            .extract_cpu_ms
            .expect("cold build reports summed process CPU time during extraction");
        assert!(extract_cpu_ms.is_finite() && extract_cpu_ms >= 0.0);
    }
    let extract_ms = report
        .extract_ms
        .expect("cold build retains extract_ms for compatibility");
    assert!(extract_ms.is_finite() && extract_ms >= 0.0);

    let conn = reader::open(&db_path, ws.root()).expect("reader open failed");
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(10), 0, None, None).unwrap();
    let overview = acdd_code::reader::codemap::search::overview_with_options(
        &conn,
        &reader::OverviewOptions {
            aspects: None,
            lint: None,
            page: &page,
        },
    )
    .expect("overview failed");
    assert!(overview["counts"]["files"].as_i64().unwrap_or(0) >= 2);

    let docs = reader::search_docs_with_options(
        &conn,
        "Standards",
        &reader::DocSearchOptions {
            doc_type: None,
            component: None,
            include_excerpt: false,
            page: &page,
        },
    )
    .expect("search docs failed");
    assert!(!docs.sections.items.is_empty());

    let sections: Vec<(String, String, String, i64)> = conn
        .prepare(
            "SELECT section_title, content, referenced_symbols, is_invariant FROM doc_sections WHERE path='README.md' ORDER BY rowid",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(sections.len(), 2, "{sections:?}");
    assert_eq!(sections[0].0, "Workspace Documentation");
    assert_eq!(sections[1].0, "Standards");
    assert!(sections[1].1.contains("asynchronous"), "{}", sections[1].1);
    assert_eq!(sections[1].2, "[\"ServiceClient\"]");
    assert_eq!(sections[0].3, 0);
    assert_eq!(sections[1].3, 0);

    ws.write(
        "src/many.py",
        &(0..1500)
            .map(|i| format!("def function_{i}():\n    return {i}\n"))
            .collect::<String>(),
    );
    let mut roots = Vec::new();
    let mut graph_baseline = None;
    for (label, budget) in [
        ("default", None),
        ("spill", Some(1024 * 1024)),
        ("ram", Some(256 * 1024 * 1024)),
    ] {
        let output = ws.path(format!(".acdd/{label}.sqlite"));
        let mut hooks = writer::hooks::PipelineTestHooks::before_cleanup(|_| {});
        std::sync::Arc::get_mut(&mut hooks)
            .unwrap()
            .memory_budget_override = budget;
        let report =
            writer::build_with_selection_and_guard(ws.root(), &output, None, Some(hooks), None)
                .unwrap();
        if label == "spill" {
            assert!(report.staged_disk_bytes.unwrap() > 0);
        } else if label == "ram" {
            assert_eq!(report.staged_disk_bytes, Some(0));
        }
        roots.push(serde_json::Value::String(report.output_root.clone()));
        let connection = reader::open(&output, ws.root()).unwrap();
        acdd_code::store::commitments::verify(&connection).unwrap();
        let rows = |sql: &str| -> Vec<String> {
            connection
                .prepare(sql)
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let graph = (
            rows("SELECT id FROM nodes ORDER BY id"),
            rows("SELECT s.id || '|' || e.kind || '|' || d.id FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash ORDER BY 1"),
        );
        if let Some(baseline) = &graph_baseline {
            assert_eq!(
                &graph, baseline,
                "node and resolved edge parity for {label}"
            );
        } else {
            graph_baseline = Some(graph);
        }
    }
    assert_eq!(roots[0], roots[1]);
    assert_eq!(roots[1], roots[2]);
    let modified = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
    std::fs::File::options()
        .write(true)
        .open(ws.path("README.md"))
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let refreshed_path = ws.path(".acdd/refreshed.sqlite");
    let refreshed = writer::build(ws.root(), &refreshed_path, None).unwrap();
    assert!(refreshed.pipeline.is_some());
    assert_eq!(
        serde_json::to_value(&refreshed).unwrap()["pipeline"].get("extraction_cache_hits"),
        None,
        "retired extraction_cache_hits report key must not be emitted"
    );
    assert!(
        !ws.path(".acdd/cache").exists(),
        "retired ExtractionCache directory must not be created"
    );
    let (connection, expected) = assert_readme_mtime_matches_disk(&ws, &refreshed_path);
    let blob: Vec<u8> = connection
        .query_row(
            "SELECT facts_blob FROM local_facts WHERE path='README.md'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let facts = acdd_code::semantic::typed_facts::decode_facts(&blob).unwrap();
    assert!(!facts.docs.is_empty());
    assert!(facts
        .docs
        .iter()
        .all(|section| (section.mtime - expected).abs() < 0.001));
    drop(connection);
    let original = std::fs::read_to_string(ws.path("src/main.py")).unwrap();
    ws.write("src/main.py", "def changed():\n    return 9\n");
    writer::delta_with_selection(ws.root(), &refreshed_path, &["src/main.py".into()], None)
        .unwrap();
    ws.write("src/main.py", &original);
    let delta =
        writer::delta_with_selection(ws.root(), &refreshed_path, &["src/main.py".into()], None)
            .unwrap();
    let cold_path = ws.path(".acdd/delta-comparison.sqlite");
    let cold = writer::build(ws.root(), &cold_path, None).unwrap();
    assert_eq!(
        serde_json::to_value(&delta).unwrap()["output_root"].as_str(),
        Some(cold.output_root.as_str())
    );
    let corrupt_path = ws.path(".acdd/corrupt.sqlite");
    std::fs::copy(&cold_path, &corrupt_path).unwrap();
    use std::io::Write;
    let mut corrupt = std::fs::OpenOptions::new()
        .write(true)
        .open(&corrupt_path)
        .unwrap();
    corrupt.write_all(b"broken SQLite header").unwrap();
    drop(corrupt);
    assert!(reader::open(&corrupt_path, ws.root()).is_err());
    let rejected = ws.path(".acdd/rejected.sqlite");
    let mut hook = writer::hooks::PipelineTestHooks::before_cleanup(|_| {});
    std::sync::Arc::get_mut(&mut hook)
        .unwrap()
        .before_candidate_verify = Some(Box::new(|path| {
        use std::io::{Seek, SeekFrom};
        let conn =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let pages: i64 = conn
            .query_row("PRAGMA page_count", [], |row| row.get(0))
            .unwrap();
        assert!(pages > 0);
        drop(conn);
        let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        file.seek(SeekFrom::Start(100)).unwrap();
        file.write_all(&[0xff]).unwrap();
    }));
    let error =
        writer::build_with_selection_and_guard(ws.root(), &rejected, None, Some(hook), None)
            .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("candidate database failed integrity check"),
        "{error:#}"
    );
    assert!(!rejected.exists());
    assert!(!ws.path(".acdd/rejected.sqlite.verified.json").exists());
}

fn recompress_local_facts_with_checksum(blob: &[u8]) -> Vec<u8> {
    use std::io::Write;
    const MAGIC_LEN: usize = 18;
    assert!(blob.len() > MAGIC_LEN + 4);
    assert_eq!(&blob[MAGIC_LEN..MAGIC_LEN + 4], &[0x28, 0xB5, 0x2F, 0xFD]);
    let raw = zstd::stream::decode_all(&blob[MAGIC_LEN..]).expect("decode facts zstd");
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), 1).expect("zstd encoder");
    encoder.include_checksum(true).expect("enable checksum");
    encoder.write_all(&raw).expect("compress facts");
    let mut out = Vec::with_capacity(MAGIC_LEN + raw.len());
    out.extend_from_slice(&blob[..MAGIC_LEN]);
    out.extend_from_slice(&encoder.finish().expect("finish zstd"));
    assert_ne!(
        out, blob,
        "checksummed frame must differ from level-1 frame"
    );
    out
}

#[test]
fn build_fastpath_telemetry_uptodate_zero_recode_doc_hydration_and_small_delta() {
    use acdd_core::ports::code_client::{BuildModeView, CodeResponse};
    use std::time::{Duration, SystemTime};

    let ws = Workspace::new();
    for i in 0..6 {
        ws.write(
            format!("src/mod_{i}.py"),
            &format!(
                "class Store_{i}:\n    def save(self, v):\n        return v\n\ndef make_store_{i}():\n    return Store_{i}()\n\ndef fn_{i}():\n    s = make_store_{i}()\n    return s.save({i})\n"
            ),
        );
    }
    ws.write(
        "README.md",
        "# Docs\n\n## Overview\nSee `fn_0` for entry behavior.\n",
    );
    let db = ws.path(".acdd/code-map.sqlite");

    // 1. Cold build: post-publish publish_ms/elapsed_ms + typed persistence/linker breakdowns
    let cold = writer::build_with_options(ws.root(), &db, None, false).expect("initial cold build");
    assert_eq!(cold.build_mode, Some(BuildModeView::Cold));
    assert_eq!(cold.files, 7);
    assert!(cold.nodes.unwrap_or(0) > 0);
    assert!(cold.edges.unwrap_or(0) > 0);
    assert_eq!(cold.doc_sections, Some(2));
    let publish_ms = cold.publish_ms.expect("publish_ms");
    let elapsed_ms = cold.elapsed_ms.expect("elapsed_ms");
    assert!(publish_ms.is_finite() && publish_ms >= 0.0);
    assert!(elapsed_ms.is_finite() && elapsed_ms >= publish_ms);
    let persist = cold
        .persistence
        .as_ref()
        .expect("typed persistence breakdown");
    assert!(persist.seal_ms.is_finite() && persist.seal_ms >= 0.0);
    assert!(persist.indexes_ms.is_finite() && persist.indexes_ms >= 0.0);
    let linker = cold.linker.as_ref().expect("typed linker breakdown");
    for (phase, value) in [
        ("index_ms", linker.index_ms),
        ("value_flow_ms", linker.value_flow_ms),
        ("resolve_ms", linker.resolve_ms),
        ("merge_ms", linker.merge_ms),
    ] {
        assert!(
            value.is_finite() && value > 0.0,
            "nontrivial corpus must report positive linker.{phase}, got {value}"
        );
    }
    assert_eq!(Some(linker.total_ms), cold.link_ms);
    let vf_conn = reader::open(&db, ws.root()).expect("open for value-flow edge check");
    let vf_edges: i64 = vf_conn
        .query_row(
            "SELECT COUNT(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.qualname LIKE '%fn_0' AND d.qualname LIKE '%Store_0.save' AND e.kind='calls'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        vf_edges > 0,
        "value-flow stage must resolve fn_0 -> Store_0.save call edge"
    );
    drop(vf_conn);
    let metrics_path = ws.path(".acdd/codemap-metrics.json");
    let metrics_before = std::fs::read(&metrics_path).expect("codemap-metrics.json");
    let metrics_json: serde_json::Value = serde_json::from_slice(&metrics_before).unwrap();
    assert_eq!(metrics_json["build_mode"], "Cold");
    assert_eq!(metrics_json["output_root"], cold.output_root);
    assert!(metrics_json["elapsed_ms"]
        .as_f64()
        .is_some_and(|v| v > 0.0 && v <= elapsed_ms));

    // 1b. Authoritative cold publish succeeds durably even when advisory receipt write fails
    let blocked_db = ws.path(".acdd/no-receipt.sqlite");
    let blocked_receipt = ws.path(".acdd/no-receipt.sqlite.verified.json");
    std::fs::create_dir_all(&blocked_receipt).unwrap();
    let blocked_cold = writer::build_with_options(ws.root(), &blocked_db, None, false)
        .expect("cold without receipt");
    assert_eq!(blocked_cold.build_mode, Some(BuildModeView::Cold));
    assert_eq!(blocked_cold.verification_cache, Some(false));
    assert_eq!(blocked_cold.output_root, cold.output_root);
    assert!(reader::open(&blocked_db, ws.root()).is_ok());
    std::fs::remove_dir(&blocked_receipt).unwrap();

    // 2. Unchanged repeat build -> BuildModeView::UpToDate preserving DB inode and sidecars
    let metrics_before = std::fs::read(&metrics_path).expect("codemap-metrics.json before noop");
    #[cfg(unix)]
    let inode_before = {
        use std::os::unix::fs::MetadataExt;
        std::fs::symlink_metadata(&db).unwrap().ino()
    };
    let noop = writer::build_with_options(ws.root(), &db, None, false).expect("repeat noop build");
    assert_eq!(
        (
            noop.build_mode,
            noop.output_root.as_str(),
            noop.files,
            noop.nodes,
            noop.edges,
            noop.doc_sections,
            noop.verification_cache,
        ),
        (
            Some(BuildModeView::UpToDate),
            cold.output_root.as_str(),
            cold.files,
            cold.nodes,
            cold.edges,
            cold.doc_sections,
            Some(true),
        )
    );
    assert_eq!(std::fs::read(&metrics_path).unwrap(), metrics_before);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(std::fs::symlink_metadata(&db).unwrap().ino(), inode_before);
    }

    // 3. Full override forces Cold with zero-recode same-workspace code + Markdown doc hydration
    let full = writer::build_with_options(ws.root(), &db, None, true).expect("full rebuild");
    assert_eq!(full.build_mode, Some(BuildModeView::Cold));
    assert_eq!(full.output_root, cold.output_root);
    assert_eq!(
        full.pipeline.as_ref().map(|p| p.local_facts_hits),
        Some(full.files),
        "unchanged same-workspace code and Markdown docs must all hydrate"
    );

    // 3b. Prove genuine encoded-byte passthrough (not hydration followed by re-encoding)
    let passthrough_db = ws.path(".acdd/passthrough.sqlite");
    std::fs::copy(&db, &passthrough_db).unwrap();
    let (marked_mod1, marked_mod0) = {
        let conn = rusqlite::Connection::open(&passthrough_db).unwrap();
        let read_blob = |path: &str| -> Vec<u8> {
            conn.query_row(
                "SELECT facts_blob FROM local_facts WHERE path=?1",
                [path],
                |r| r.get(0),
            )
            .unwrap()
        };
        let m1 = recompress_local_facts_with_checksum(&read_blob("src/mod_1.py"));
        let m0 = recompress_local_facts_with_checksum(&read_blob("src/mod_0.py"));
        conn.execute(
            "UPDATE local_facts SET facts_blob=?1 WHERE path='src/mod_1.py'",
            [&m1],
        )
        .unwrap();
        conn.execute(
            "UPDATE local_facts SET facts_blob=?1 WHERE path='src/mod_0.py'",
            [&m0],
        )
        .unwrap();
        (m1, m0)
    };
    let passthrough_report =
        writer::build_with_options(ws.root(), &passthrough_db, None, true).expect("passthrough");
    assert_eq!(
        passthrough_report
            .pipeline
            .as_ref()
            .map(|p| p.local_facts_hits),
        Some(passthrough_report.files)
    );
    {
        let conn = reader::open(&passthrough_db, ws.root()).unwrap();
        let after_mod1: Vec<u8> = conn
            .query_row(
                "SELECT facts_blob FROM local_facts WHERE path='src/mod_1.py'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let after_mod0: Vec<u8> = conn
            .query_row(
                "SELECT facts_blob FROM local_facts WHERE path='src/mod_0.py'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            after_mod1, marked_mod1,
            "non-owner unchanged blob must pass through verbatim without re-encoding"
        );
        assert_ne!(
            after_mod0, marked_mod0,
            "component owner mutated during normalization must re-encode"
        );
    }

    // 4. Touched Markdown mtime fails closed to cold doc extraction and updates doc_sections.mtime
    let touched = SystemTime::now() + Duration::from_secs(15);
    std::fs::File::options()
        .write(true)
        .open(ws.path("README.md"))
        .unwrap()
        .set_modified(touched)
        .unwrap();
    let full_touched = writer::build_with_options(ws.root(), &db, None, true).unwrap();
    assert_eq!(full_touched.build_mode, Some(BuildModeView::Cold));
    assert_eq!(
        full_touched.pipeline.as_ref().map(|p| p.local_facts_hits),
        Some(full_touched.files - 1),
        "touched Markdown doc must fail closed to cold extraction"
    );
    let (conn, _) = assert_readme_mtime_matches_disk(&ws, &db);
    drop(conn);

    // 5. Fail-closed UpToDate matrix: missing/corrupt receipt or active WAL forces Cold
    let receipt = ws.path(".acdd/code-map.sqlite.verified.json");
    for case in ["missing_receipt", "corrupt_receipt", "active_wal"] {
        match case {
            "missing_receipt" => std::fs::remove_file(&receipt).unwrap(),
            "corrupt_receipt" => std::fs::write(&receipt, b"{corrupt").unwrap(),
            "active_wal" => std::fs::write(ws.path(".acdd/code-map.sqlite-wal"), b"wal").unwrap(),
            _ => unreachable!(),
        }
        let rebuilt = writer::build_with_options(ws.root(), &db, None, false).expect(case);
        assert_eq!(rebuilt.build_mode, Some(BuildModeView::Cold), "case {case}");
        assert_eq!(rebuilt.output_root, full_touched.output_root, "case {case}");
    }

    // 6. Conservative 1..=5-file delta delegation vs 6-file/manifest Cold fallback
    for (label, edits, expected_mode) in [
        (
            "1_file",
            vec!["src/mod_0.py"],
            BuildModeView::IncrementalDelta,
        ),
        (
            "5_files",
            vec![
                "src/mod_0.py",
                "src/mod_1.py",
                "src/mod_2.py",
                "src/mod_3.py",
                "src/mod_4.py",
            ],
            BuildModeView::IncrementalDelta,
        ),
        (
            "6_files",
            vec![
                "src/mod_0.py",
                "src/mod_1.py",
                "src/mod_2.py",
                "src/mod_3.py",
                "src/mod_4.py",
                "src/mod_5.py",
            ],
            BuildModeView::Cold,
        ),
    ] {
        for (idx, path) in edits.iter().enumerate() {
            ws.write(
                path,
                &format!("def fn_{idx}_{label}():\n    return {idx}\n"),
            );
        }
        let report = writer::build_with_options(ws.root(), &db, None, false).expect(label);
        assert_eq!(report.build_mode, Some(expected_mode), "case {label}");
        let reference_db = ws.path(format!(".acdd/ref-{label}.sqlite"));
        let reference = writer::build(ws.root(), &reference_db, None).expect("reference cold");
        assert_eq!(
            report.output_root, reference.output_root,
            "17-domain Merkle parity for {label}"
        );
    }
    ws.write("package.json", r#"{"name":"app","dependencies":{}}"#);
    let manifest_report =
        writer::build_with_options(ws.root(), &db, None, false).expect("manifest edit");
    assert_eq!(manifest_report.build_mode, Some(BuildModeView::Cold));

    // 6b. F2: Concurrent file addition at delta lock acquisition must report SourceSnapshotMismatch
    //     and never cold-publish from the invalidated PreparedColdScan.
    ws.write("src/mod_0.py", "def fn_0_race():\n    return 100\n");
    let root_for_race = ws.root().to_path_buf();
    let race_hooks = writer::hooks::PipelineTestHooks::before_generation_lock(move |_| {
        std::fs::write(
            root_for_race.join("src/concurrent_added.py"),
            "def added_during_lock():\n    return 99\n",
        )
        .unwrap();
    });
    let race_err = writer::build_with_options_and_hooks(ws.root(), &db, None, false, &race_hooks)
        .expect_err("concurrent file addition at delta lock must not fall back to stale scan");
    assert!(
        race_err
            .downcast_ref::<writer::SourceSnapshotMismatch>()
            .is_some(),
        "expected SourceSnapshotMismatch, got: {race_err:#}"
    );
    {
        let conn = reader::open(&db, ws.root()).unwrap();
        let db_root: String = conn
            .query_row(
                "SELECT value FROM metadata WHERE key='output_root'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            db_root, manifest_report.output_root,
            "failed concurrent fastpath must leave prior generation intact"
        );
    }
    let after_race =
        writer::build_with_options(ws.root(), &db, None, false).expect("clean rebuild after race");
    assert_eq!(after_race.build_mode, Some(BuildModeView::IncrementalDelta));
    let ref_after_race = writer::build(ws.root(), &ws.path(".acdd/ref-race.sqlite"), None).unwrap();
    assert_eq!(after_race.output_root, ref_after_race.output_root);
    assert_eq!(after_race.files, ref_after_race.files);

    // 6c. F3: Delegated delta report stays bound to committed generation A even if publisher B
    //     overwrites the DB right after lock release, and propagates failed advisory receipt bool.
    ws.write("src/mod_1.py", "def fn_1_gen_a():\n    return 101\n");
    let ref_gen_a = writer::build(ws.root(), &ws.path(".acdd/ref-gen-a.sqlite"), None).unwrap();
    let root_for_pub_b = ws.root().to_path_buf();
    let pub_b_hooks = writer::hooks::PipelineTestHooks::after_delta_lock_release(move |db_path| {
        std::fs::write(
            root_for_pub_b.join("src/subsequent_pub_b.py"),
            "class PubB:\n    def run(self):\n        return 202\n",
        )
        .unwrap();
        writer::build(&root_for_pub_b, db_path, None).expect("subsequent publisher B");
    });
    let gen_a_report =
        writer::build_with_options_and_hooks(ws.root(), &db, None, false, &pub_b_hooks)
            .expect("delegated delta generation A");
    assert_eq!(
        (
            gen_a_report.build_mode,
            gen_a_report.output_root.as_str(),
            gen_a_report.files,
            gen_a_report.nodes,
            gen_a_report.edges,
            gen_a_report.doc_sections,
            gen_a_report.verification_cache,
        ),
        (
            Some(BuildModeView::IncrementalDelta),
            ref_gen_a.output_root.as_str(),
            ref_gen_a.files,
            ref_gen_a.nodes,
            ref_gen_a.edges,
            ref_gen_a.doc_sections,
            Some(true),
        )
    );
    {
        let conn = reader::open(&db, ws.root()).unwrap();
        let db_root: String = conn
            .query_row(
                "SELECT value FROM metadata WHERE key='output_root'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let db_nodes: u64 = conn
            .query_row("SELECT COUNT(*) FROM nodes", [], |r| r.get::<_, i64>(0))
            .unwrap()
            .cast_unsigned();
        assert_ne!(
            db_root, ref_gen_a.output_root,
            "publisher B wrote generation B"
        );
        assert!(db_nodes > ref_gen_a.nodes.unwrap());
    }
    ws.write("src/mod_2.py", "def fn_2_no_receipt():\n    return 203\n");
    let receipt_for_hook = receipt.clone();
    let failed_receipt_hooks = writer::hooks::PipelineTestHooks::delta_failure(
        move |_| {
            std::fs::remove_file(&receipt_for_hook).unwrap();
            std::fs::create_dir_all(&receipt_for_hook).unwrap();
        },
        |_| {},
    );
    let failed_receipt_report =
        writer::build_with_options_and_hooks(ws.root(), &db, None, false, &failed_receipt_hooks)
            .expect("delta with failed advisory receipt");
    assert_eq!(
        failed_receipt_report.build_mode,
        Some(BuildModeView::IncrementalDelta)
    );
    assert_eq!(failed_receipt_report.verification_cache, Some(false));
    std::fs::remove_dir(&receipt).unwrap();

    // 7. Standalone acdd-code CLI --full override vs default UpToDate with telemetry parity
    let run_cli = |args: &[&str]| -> acdd_core::ports::code_client::BuildReportView {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_acdd-code"));
        crate::common::isolate_acdd_env(&mut cmd)
            .args(["-C", ws.root().to_str().unwrap()])
            .args(args);
        let out = cmd.output().expect("spawn acdd-code");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        match serde_json::from_slice::<CodeResponse>(&out.stdout).expect("CodeResponse") {
            CodeResponse::Build(report) => *report,
            other => panic!("unexpected response: {other:?}"),
        }
    };
    let cli_cold = run_cli(&["build"]);
    assert_eq!(
        cli_cold.build_mode,
        Some(BuildModeView::Cold),
        "different executable BuildFingerprint must fail closed to Cold"
    );
    let cli_noop = run_cli(&["build"]);
    assert_eq!(
        (
            cli_noop.build_mode,
            cli_noop.output_root.as_str(),
            cli_noop.files,
            cli_noop.nodes,
            cli_noop.edges,
            cli_noop.doc_sections,
        ),
        (
            Some(BuildModeView::UpToDate),
            cli_cold.output_root.as_str(),
            cli_cold.files,
            cli_cold.nodes,
            cli_cold.edges,
            cli_cold.doc_sections,
        )
    );
    let cli_full = run_cli(&["build", "--full"]);
    assert_eq!(cli_full.build_mode, Some(BuildModeView::Cold));
    assert_eq!(cli_full.output_root, cli_cold.output_root);

    // 8. Linked-workspace Markdown doc stays strictly fail-closed while linked code hydrates
    let linked_ws = Workspace::new();
    linked_ws.write("lib.py", "def linked_fn():\n    return 7\n");
    linked_ws.write("README.md", "# Linked Doc\nDetails about `linked_fn`.\n");
    writer::build(
        linked_ws.root(),
        &linked_ws.path(".acdd/code-map.sqlite"),
        None,
    )
    .unwrap();
    let host_ws = Workspace::new();
    host_ws.write("main.py", "def main_fn():\n    return 1\n");
    host_ws.write(
        "acdd.yaml",
        &format!(
            "linked_workspaces:\n  - name: ext\n    path: \"{}\"\n",
            linked_ws.root().display()
        ),
    );
    let linked_report =
        writer::build(host_ws.root(), &host_ws.path(".acdd/code-map.sqlite"), None).unwrap();
    assert_eq!(
        linked_report.pipeline.as_ref().map(|p| p.linked_facts_hits),
        Some(1),
        "only linked code file hydrates; linked Markdown doc must stay fail-closed"
    );

    // 9-10. Skipped-file UpToDate/fail-closed matrix (oversized + extraction-time binary).
    assert_skipped_file_fastpath_matrix();
}

fn assert_skipped_file_fastpath_matrix() {
    use acdd_core::ports::code_client::BuildModeView;

    // 9. Unchanged oversized skipped file stays UpToDate; changing size or admitting it fails closed to Cold
    let skip_ws = Workspace::new();
    skip_ws.write("acdd.yaml", "limits:\n  max_file_bytes: 128\n");
    skip_ws.write("main.py", "def ok():\n    return 1\n");
    skip_ws.write(
        "huge.json",
        &format!("{{\"data\":\"{}\"}}", "x".repeat(256)),
    );
    let skip_db = skip_ws.path(".acdd/code-map.sqlite");
    let skip_cold = writer::build_with_options(skip_ws.root(), &skip_db, None, false).unwrap();
    assert_eq!(skip_cold.build_mode, Some(BuildModeView::Cold));
    let skip_noop = writer::build_with_options(skip_ws.root(), &skip_db, None, false).unwrap();
    assert_eq!(skip_noop.build_mode, Some(BuildModeView::UpToDate));
    assert_eq!(skip_noop.output_root, skip_cold.output_root);
    skip_ws.write(
        "huge.json",
        &format!("{{\"data\":\"{}\"}}", "y".repeat(300)),
    );
    let skip_grown = writer::build_with_options(skip_ws.root(), &skip_db, None, false).unwrap();
    assert_eq!(skip_grown.build_mode, Some(BuildModeView::Cold));
    assert_ne!(skip_grown.output_root, skip_cold.output_root);
    skip_ws.write("huge.json", "{\"small\":1}\n");
    let skip_admitted = writer::build_with_options(skip_ws.root(), &skip_db, None, false).unwrap();
    assert_eq!(skip_admitted.build_mode, Some(BuildModeView::Cold));
    assert_eq!(skip_admitted.files, skip_cold.files + 1);

    // 10. Extraction-time Binary skip stays UpToDate when unchanged and fails closed to Cold on
    //     same-byte-length binary-to-text transitions.
    let bin_bytes: &[u8] =
        b"\x00\x01\x02\xff\xfe\xfd\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";
    let text_same_len = "export const x = 1;\n";
    assert_eq!(bin_bytes.len(), text_same_len.len());
    std::fs::write(skip_ws.path("blob.ts"), bin_bytes).unwrap();
    let bin_cold = writer::build_with_options(skip_ws.root(), &skip_db, None, true).unwrap();
    assert_eq!(bin_cold.build_mode, Some(BuildModeView::Cold));
    assert_eq!(bin_cold.files, skip_admitted.files);
    {
        let conn = reader::open(&skip_db, skip_ws.root()).unwrap();
        let status: String = conn
            .query_row("SELECT status FROM files WHERE path='blob.ts'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(status, "skipped_binary");
    }
    let bin_noop = writer::build_with_options(skip_ws.root(), &skip_db, None, false).unwrap();
    assert_eq!(
        bin_noop.build_mode,
        Some(BuildModeView::UpToDate),
        "unchanged extraction-time Binary skip must short-circuit to UpToDate"
    );
    assert_eq!(bin_noop.output_root, bin_cold.output_root);
    // Overwrite binary `.ts` with valid UTF-8 TypeScript of identical byte length.
    skip_ws.write("blob.ts", text_same_len);
    let bin_to_text = writer::build_with_options(skip_ws.root(), &skip_db, None, false).unwrap();
    assert_eq!(
        bin_to_text.build_mode,
        Some(BuildModeView::Cold),
        "same-length binary-to-text transition must fail closed to Cold"
    );
    assert_eq!(bin_to_text.files, bin_cold.files + 1);
    let bin_text_noop = writer::build_with_options(skip_ws.root(), &skip_db, None, false).unwrap();
    assert_eq!(bin_text_noop.build_mode, Some(BuildModeView::UpToDate));
}
