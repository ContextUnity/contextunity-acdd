use acdd_index::db::reader;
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

    assert!(
        safe_exact == Some(MAX_SERIALIZED_BYTES)
            && safe_over_rejected
            && escaped_exact == Some(MAX_SERIALIZED_BYTES)
            && escaped_over_rejected
            && duplicate_rows[0]["x"] == "ok"
    );
}

#[cfg(feature = "lang-python")]
#[test]
fn inventory_snapshot_reads_over_limit_and_restores_sqlite_cell_cap() {
    use acdd_index::db::commitments::{
        read_metadata, reseal_inventory_snapshot, MetadataKey, MAX_SQLITE_VALUE_BYTES,
    };
    use acdd_index::models::FileEntry;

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
    use acdd_index::db::analyze::hotspots::{pagerank_centrality, PageRankConfig};
    use acdd_index::db::IndexError;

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

#[cfg(feature = "lang-rust")]
#[test]
fn reference_outlines_matches_single_item_selector_resolution_matrix() {
    use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
    use acdd_index::db::CodeMapReader;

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
        match single {
            Ok(node) => assert_eq!(
                outline["qualname"], node["node"]["qualname"],
                "selector={sel}"
            ),
            Err(_) => assert_eq!(outline["unresolved"], true, "selector={sel}"),
        }
    }
}
