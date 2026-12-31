use acdd_code::store::reader;
use rusqlite::{limits::Limit, Connection};

#[test]
fn rows_enforces_the_exact_serialized_json_limit() {
    const MAX_SERIALIZED_BYTES: usize = 8 * 1024 * 1024;
    const SQL: &str = r#"SELECT ?1 AS "a\b",0 AS integer_value,1.25 AS real_value,NULL AS null_value,X'00ff' AS blob_value,'[0]' AS details UNION ALL SELECT '',0,1.25,NULL,X'00ff','[0]'"#;

    let conn = Connection::open_in_memory().unwrap();
    conn.set_limit(
        Limit::SQLITE_LIMIT_LENGTH,
        i32::try_from(MAX_SERIALIZED_BYTES).unwrap(),
    );

    let empty_rows = reader::rows(&conn, SQL, &[&""], 2).unwrap();
    let empty_size = serde_json::to_vec(&empty_rows).unwrap().len();

    let safe_value = "a".repeat(MAX_SERIALIZED_BYTES - empty_size);
    // allow-discard: test records None if budget rejects exact payload so assertions below report it
    let safe_exact = reader::rows(&conn, SQL, &[&safe_value], 2)
        .ok()
        .map(|rows| serde_json::to_vec(&rows).unwrap().len());
    let mut safe_over_value = safe_value;
    safe_over_value.push('a');
    let safe_over = reader::rows(&conn, SQL, &[&safe_over_value], 2);
    let safe_over_rejected = match safe_over {
        Err(error) => error.to_string().contains("exceeds the 8 MiB row budget"),
        Ok(_) => false,
    };

    let remaining_bytes = MAX_SERIALIZED_BYTES - empty_size;
    let escaped_control_bytes = serde_json::to_vec(&"\u{0001}").unwrap().len() - 2;
    let control_chars = remaining_bytes / escaped_control_bytes;
    let plain_chars = remaining_bytes % escaped_control_bytes;
    let mut exact_value = "\u{0001}".repeat(control_chars);
    exact_value.push_str(&"a".repeat(plain_chars));

    // allow-discard: test records None if budget rejects exact escaped payload so assertions below report it
    let escaped_exact = reader::rows(&conn, SQL, &[&exact_value], 2)
        .ok()
        .map(|rows| serde_json::to_vec(&rows).unwrap().len());

    exact_value.push('a');
    let escaped_over = reader::rows(&conn, SQL, &[&exact_value], 2);
    let escaped_over_rejected = match escaped_over {
        Err(error) => error.to_string().contains("exceeds the 8 MiB row budget"),
        Ok(_) => false,
    };

    let duplicate_conn = Connection::open_in_memory().unwrap();
    let replaced_value = "a".repeat(MAX_SERIALIZED_BYTES - 1);
    let duplicate_rows = reader::rows(
        &duplicate_conn,
        "SELECT ?1 AS x, 'ok' AS x",
        &[&replaced_value],
        1,
    )
    .unwrap();

    let check_typed_limit = |exact: &str| {
        let ok_len = reader::query_typed_rows(&conn, SQL, &[&exact], 2, |r| r.get::<_, String>(0))
            .unwrap()
            .len();
        let over = format!("{exact}a");
        let mut mapped = 0usize;
        let rejected = match reader::query_typed_rows(&conn, SQL, &[&over], 2, |r| {
            mapped += 1;
            r.get::<_, String>(0)
        }) {
            Err(error) => error.to_string().contains("exceeds the 8 MiB row budget"),
            Ok(_) => false,
        };
        ok_len == 2 && rejected && mapped == 1
    };
    let safe_typed_ok = check_typed_limit(&"a".repeat(MAX_SERIALIZED_BYTES - empty_size));
    let mut escaped_exact_for_typed = "\u{0001}".repeat(control_chars);
    escaped_exact_for_typed.push_str(&"a".repeat(plain_chars));
    let escaped_typed_ok = check_typed_limit(&escaped_exact_for_typed);

    assert!(
        safe_exact == Some(MAX_SERIALIZED_BYTES)
            && safe_over_rejected
            && escaped_exact == Some(MAX_SERIALIZED_BYTES)
            && escaped_over_rejected
            && duplicate_rows[0]["x"] == "ok"
            && safe_typed_ok
            && escaped_typed_ok
    );
}

#[cfg(feature = "lang-python")]
#[test]
fn inventory_snapshot_reads_over_limit_and_restores_sqlite_cell_cap() {
    use acdd_code::models::FileEntry;
    use acdd_code::store::commitments::{
        read_metadata, reseal_inventory_snapshot, MetadataKey, MAX_SQLITE_VALUE_BYTES,
    };

    // A sealed snapshot of FILES long distinct paths exceeds the public SQL cell cap without
    // a matching file tree: the paths alone carry more than MAX_SQLITE_VALUE_BYTES.
    const FILES: usize = 1_024;
    let workspace = crate::common::Workspace::new();
    workspace.write("seed.py", "");
    workspace.build();
    let template = {
        let opened = reader::open(&workspace.db(), workspace.root()).unwrap();
        reader::inventory_snapshot(&opened).unwrap().remove(0)
    };
    let directory = "d".repeat(MAX_SQLITE_VALUE_BYTES as usize / FILES);
    let entries: Vec<FileEntry> = (0..FILES)
        .map(|index| FileEntry {
            path: format!("{directory}/{index:05}.py"),
            ..template.clone()
        })
        .collect();
    reseal_inventory_snapshot(&workspace.db(), &entries).unwrap();

    let opened = reader::open(&workspace.db(), workspace.root()).unwrap();
    assert_eq!(
        opened.limit(Limit::SQLITE_LIMIT_LENGTH),
        MAX_SQLITE_VALUE_BYTES
    );
    assert!(
        read_metadata(&opened, MetadataKey::InventorySnapshot).is_err(),
        "public SQL queries must stay capped at MAX_SQLITE_VALUE_BYTES"
    );
    assert_eq!(reader::inventory_snapshot(&opened).unwrap().len(), FILES);
    assert_eq!(
        opened.limit(Limit::SQLITE_LIMIT_LENGTH),
        MAX_SQLITE_VALUE_BYTES
    );
}

#[test]
fn budget_overruns_classify_by_typed_variant_not_message_text() {
    use acdd_code::spectrum::analyze::hotspots::{pagerank_centrality, PageRankConfig};
    use acdd_code::store::IndexError;

    let conn = Connection::open_in_memory().unwrap();
    let big = "x".repeat(9 * 1024 * 1024);
    let err = reader::rows(&conn, "SELECT ?1 a UNION ALL SELECT ?1||'1'", &[&big], 10).unwrap_err();
    assert!(matches!(
        IndexError::from_anyhow(err),
        IndexError::RowBudgetExceeded(_)
    ));
    for reworded in [
        "graph query exceeds two second budget",
        "query result exceeds the 8 MiB row budget",
    ] {
        let plain = IndexError::from_anyhow(anyhow::anyhow!(reworded));
        assert!(matches!(plain, IndexError::Storage(_)), "{reworded}");
    }
    let expired = PageRankConfig {
        budget: std::time::Duration::ZERO,
        ..PageRankConfig::default()
    };
    let interrupted = pagerank_centrality(&conn, &expired).unwrap_err();
    assert!(matches!(
        IndexError::from_anyhow(interrupted),
        IndexError::OperationInterrupted(_)
    ));
    let typed = anyhow::Error::new(IndexError::OperationInterrupted("any text".into()))
        .context("while ranking");
    assert!(matches!(
        IndexError::from_anyhow(typed),
        IndexError::OperationInterrupted(_)
    ));
}

#[test]
fn query_budget_class_inheritance_clamping_and_diagnostics_matrix() {
    use acdd_code::store::paging::{
        active_budget_snapshot, with_query_budget, with_query_budget_duration,
    };
    use acdd_code::store::IndexError;
    use acdd_core::contracts::limits::{format_budget_duration, QueryBudgetClass};
    use std::time::Duration;

    for (dur, expected) in [
        (Duration::ZERO, "0ms"),
        (Duration::from_millis(500), "500ms"),
        (Duration::from_secs(2), "2s"),
        (Duration::from_secs(5), "5s"),
        (Duration::from_secs(60), "60s"),
        (Duration::from_millis(1500), "1500ms"),
    ] {
        let got = format_budget_duration(dur);
        assert_eq!(got, expected);
        assert!(!got.contains("2-second") && !got.contains("two second"));
    }

    for (class, expected_ms, expected_fmt) in [
        (QueryBudgetClass::LiveEditPulse, 500u128, "500ms"),
        (QueryBudgetClass::Interactive, 2_000, "2s"),
        (QueryBudgetClass::AstSearch, 5_000, "5s"),
        (QueryBudgetClass::WorkspaceScan, 300_000, "300s"),
    ] {
        assert_eq!(class.duration().as_millis(), expected_ms);
        assert_eq!(format_budget_duration(class.duration()), expected_fmt);
    }

    let conn_a = Connection::open_in_memory().unwrap();
    let conn_b = Connection::open_in_memory().unwrap();

    // Direct inherit_or installs fallback class and clears on drop.
    with_query_budget(&conn_a, QueryBudgetClass::Interactive, true, || {
        let snap = active_budget_snapshot(&conn_a).unwrap();
        assert_eq!(snap.class, Some(QueryBudgetClass::Interactive));
        assert_eq!(snap.duration, QueryBudgetClass::Interactive.duration());
        assert!(active_budget_snapshot(&conn_b).is_none());
    });
    assert!(active_budget_snapshot(&conn_a).is_none());

    // Nested inheritance preserves outer WorkspaceScan; explicit tightening restores on drop.
    with_query_budget(&conn_a, QueryBudgetClass::WorkspaceScan, false, || {
        let outer = active_budget_snapshot(&conn_a).unwrap();
        assert_eq!(outer.class, Some(QueryBudgetClass::WorkspaceScan));

        with_query_budget(&conn_a, QueryBudgetClass::Interactive, true, || {
            let inner = active_budget_snapshot(&conn_a).unwrap();
            assert_eq!(inner.deadline, outer.deadline);
            assert_eq!(inner.class, Some(QueryBudgetClass::WorkspaceScan));
            assert_eq!(inner.duration, Duration::from_secs(300));
        });

        with_query_budget(&conn_a, QueryBudgetClass::LiveEditPulse, false, || {
            let tight = active_budget_snapshot(&conn_a).unwrap();
            assert_eq!(tight.class, Some(QueryBudgetClass::LiveEditPulse));
            assert!(tight.deadline < outer.deadline);
        });
        assert_eq!(active_budget_snapshot(&conn_a), Some(outer));

        with_query_budget_duration(&conn_a, Duration::ZERO, || {
            let zero = active_budget_snapshot(&conn_a).unwrap();
            assert_eq!(zero.duration, Duration::ZERO);
            assert_eq!(zero.class, None);
        });
        assert_eq!(active_budget_snapshot(&conn_a), Some(outer));

        // Simultaneous second connection is isolated by conn_key.
        with_query_budget(&conn_b, QueryBudgetClass::Interactive, false, || {
            assert_eq!(
                active_budget_snapshot(&conn_b).unwrap().class,
                Some(QueryBudgetClass::Interactive)
            );
            assert_eq!(active_budget_snapshot(&conn_a), Some(outer));
        });
        assert!(active_budget_snapshot(&conn_b).is_none());
        assert_eq!(active_budget_snapshot(&conn_a), Some(outer));
    });
    assert!(active_budget_snapshot(&conn_a).is_none());

    // Inner looser class never extends past outer deadline.
    with_query_budget(&conn_a, QueryBudgetClass::Interactive, false, || {
        let outer = active_budget_snapshot(&conn_a).unwrap();
        with_query_budget(&conn_a, QueryBudgetClass::WorkspaceScan, false, || {
            let inner = active_budget_snapshot(&conn_a).unwrap();
            assert_eq!(inner.deadline, outer.deadline);
            assert_eq!(inner.class, Some(QueryBudgetClass::Interactive));
        });
    });

    // Unwind cleanup restores outer state after panic inside nested scope.
    with_query_budget(&conn_a, QueryBudgetClass::WorkspaceScan, false, || {
        let outer = active_budget_snapshot(&conn_a).unwrap();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with_query_budget(&conn_a, QueryBudgetClass::LiveEditPulse, false, || {
                panic!("unwind check");
            });
        }));
        assert!(caught.is_err());
        assert_eq!(active_budget_snapshot(&conn_a), Some(outer));
    });
    assert!(active_budget_snapshot(&conn_a).is_none());

    // Pre-deadline external progress_handler cancel must not claim a false budget duration.
    let cancel_err = with_query_budget(&conn_a, QueryBudgetClass::WorkspaceScan, false, || {
        conn_a.progress_handler(1, Some(|| true));
        let err = reader::rows(&conn_a, "SELECT 1 UNION ALL SELECT 2", &[], 10).unwrap_err();
        conn_a.progress_handler(0, None::<fn() -> bool>);
        err
    });
    let classified = IndexError::from_anyhow(cancel_err);
    let intr = classified.operation_interrupt().expect("interrupted");
    assert_eq!(intr.duration, None);
    assert_eq!(intr.class, None);
}

#[cfg(feature = "lang-rust")]
#[test]
fn reference_outlines_matches_single_item_selector_resolution_matrix() {
    use acdd_code::reader::codemap::CodeMapReader;
    use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};

    let ws = crate::common::Workspace::new();
    ws.write(
        "src/alpha.rs",
        "pub struct Worker;\nimpl Worker {\n    pub fn run(&self) {}\n}\npub fn dup() {}\n",
    );
    ws.write("src/sub/beta.rs", "pub fn dup() {}\n");
    ws.build();

    let codemap = CodeMapReader::open(&ws.db(), ws.root()).unwrap();
    let conn = reader::open(&ws.db(), ws.root()).unwrap();
    let page = QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(20),
        0,
        Some(Detail::Full),
        None,
    )
    .unwrap();
    let exact_id: String = conn
        .query_row(
            "SELECT id FROM nodes WHERE name='run' AND kind='method'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let selectors = vec![
        exact_id,
        "Worker::run".to_owned(),
        "src/alpha.rs:3".to_owned(),
        "./src/alpha.rs".to_owned(),
        "sub/beta.rs".to_owned(),
        "dup".to_owned(),
        "no_such_symbol_xyz".to_owned(),
    ];
    let outlines = codemap.reference_outlines(&selectors, 120).unwrap();
    assert_eq!(outlines.len(), selectors.len());
    for (sel, outline) in selectors.iter().zip(outlines.iter()) {
        let single = reader::inspect_paged_with_path(&conn, sel, None, false, &page);
        assert_eq!(
            single.is_ok(),
            matches!(
                outline,
                acdd_core::ports::code_client::ReferenceOutlineWire::Resolved { .. }
            ),
            "selector={sel}, got {outline:?}"
        );
        match single {
            Ok(node) => match outline {
                acdd_core::ports::code_client::ReferenceOutlineWire::Resolved {
                    qualname, ..
                } => assert_eq!(qualname, &node.node.qualname, "selector={sel}"),
                other => panic!("expected Resolved for selector={sel}, got {other:?}"),
            },
            Err(_) => assert!(
                matches!(
                    outline,
                    acdd_core::ports::code_client::ReferenceOutlineWire::Unresolved { .. }
                ),
                "selector={sel}, got {outline:?}"
            ),
        }
    }
}

#[cfg(feature = "lang-rust")]
#[test]
fn lint_inherits_outer_workspace_scan_and_zero_budget_without_clamping() {
    use acdd_code::spectrum::lint::{run_lint_with_diff, LintRequest};
    use acdd_code::store::paging::{
        active_budget_snapshot, capture_budget_acquisitions, with_query_budget,
        with_query_budget_duration,
    };
    use acdd_code::store::IndexError;
    use acdd_core::contracts::limits::QueryBudgetClass;
    use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
    use std::time::Duration;

    let ws = crate::common::Workspace::new();
    ws.write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n");
    ws.build();
    let conn = reader::open(&ws.db(), ws.root()).unwrap();
    let page = QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(10),
        0,
        Some(Detail::Compact),
        None,
    )
    .unwrap();
    let req = LintRequest {
        target: None,
        paths: None,
        categories: None,
        rule_ids: None,
        minimum_severity: None,
        architecture: None,
        workspace_root: Some(ws.root()),
        page: &page,
    };

    // Standalone file-backed lint opens WorkspaceScan (300s) and per-rule passes slice PER_RULE_PASS_BUDGET (15s).
    let is_workspace_scan = |&(cls, dur): &(Option<QueryBudgetClass>, Duration)| {
        cls == Some(QueryBudgetClass::WorkspaceScan) && dur == Duration::from_secs(300)
    };
    let is_lint_budget = |entry: &(Option<QueryBudgetClass>, Duration)| {
        is_workspace_scan(entry)
            || (entry.0.is_none()
                && entry.1 == acdd_core::contracts::limits::lint::PER_RULE_PASS_BUDGET)
    };
    let (standalone, observed) =
        capture_budget_acquisitions(&conn, || run_lint_with_diff(&conn, &req, None));
    standalone.unwrap();
    assert!(
        observed.len() >= 4,
        "expected entrypoint + inner loaders + worker lanes, got {observed:?}"
    );
    assert!(
        observed.iter().all(is_lint_budget),
        "expected every lint acquisition to be WorkspaceScan (60s) or PER_RULE_PASS_BUDGET (15s), got {observed:?}"
    );
    assert!(
        observed.iter().any(is_workspace_scan),
        "expected standalone lint to acquire WorkspaceScan (60s), got {observed:?}"
    );
    assert!(active_budget_snapshot(&conn).is_none());

    // Explicit outer WorkspaceScan is preserved across all inner loaders and worker lanes.
    let ((), nested_observed) = capture_budget_acquisitions(&conn, || {
        with_query_budget(&conn, QueryBudgetClass::WorkspaceScan, false, || {
            let outer = active_budget_snapshot(&conn).unwrap();
            let _ = run_lint_with_diff(&conn, &req, None).unwrap();
            assert_eq!(active_budget_snapshot(&conn), Some(outer));
        });
    });
    assert!(
        nested_observed.iter().all(is_lint_budget),
        "expected nested lint acquisitions to preserve WorkspaceScan (60s) or PER_RULE_PASS_BUDGET (15s), got {nested_observed:?}"
    );
    assert!(
        nested_observed.iter().any(is_workspace_scan),
        "expected nested lint to preserve WorkspaceScan (60s), got {nested_observed:?}"
    );

    // Expired outer budget fails deterministically with honest 0ms metadata.
    let err = with_query_budget_duration(&conn, Duration::ZERO, || {
        run_lint_with_diff(&conn, &req, None).unwrap_err()
    });
    let classified = IndexError::from_anyhow(err);
    let intr = classified.operation_interrupt().expect("interrupted");
    assert_eq!(intr.duration, Some(Duration::ZERO));
    assert_eq!(intr.class, None);
}
