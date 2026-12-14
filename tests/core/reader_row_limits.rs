use acdd_index::db::reader;
use rusqlite::{limits::Limit, Connection};

#[test]
fn rows_enforces_the_exact_serialized_json_limit() {
    const MAX_SERIALIZED_BYTES: usize = 8 * 1024 * 1024;
    const SQL: &str = r#"SELECT ?1 AS "a\b",0 AS integer_value,1.25 AS real_value,NULL AS null_value,X'00ff' AS blob_value,'[0]' AS details UNION ALL SELECT '',0,1.25,NULL,X'00ff','[0]'"#;

    let conn = Connection::open_in_memory().unwrap();
    conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, MAX_SERIALIZED_BYTES as i32);

    let empty_rows = reader::rows(&conn, SQL, &[&""], 2).unwrap();
    let empty_size = serde_json::to_vec(&empty_rows).unwrap().len();

    let safe_value = "a".repeat(MAX_SERIALIZED_BYTES - empty_size);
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
    use acdd_index::db::commitments::{read_metadata, MetadataKey, MAX_SQLITE_VALUE_BYTES};

    // Long distinct paths make the production inventory exceed the public SQL cell cap.
    // Each relative path is 832 bytes, so FILES paths alone exceed the 8 MiB cap while
    // the absolute path stays under the 1024-byte macOS PATH_MAX.
    const FILES: usize = 11_000;
    let workspace = crate::common::Workspace::new();
    let directory = vec!["d".repeat(240); 3].join("/");
    for index in 0..FILES {
        workspace.write(format!("{directory}/{index:05}_{}.py", "f".repeat(100)), "");
    }
    workspace.build();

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
