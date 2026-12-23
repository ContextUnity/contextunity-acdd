use acdd_index::db::commitments;

#[test]
fn clean_delta_preserves_node_fts_data_and_commitment() {
    let workspace = crate::common::Workspace::new();
    let source = workspace.path("source");
    let code: String = (0..64)
        .map(|i| format!("pub fn signed_symbol_{i}() {{}}\n"))
        .collect();
    workspace.write("source/lib.rs", &code);
    let path = workspace.path("pipeline.sqlite");
    acdd_index::pipeline::build(&source, &path, None).unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let fts_data = |conn: &rusqlite::Connection| -> Vec<(i64, Vec<u8>)> {
        conn.prepare("SELECT id,block FROM node_search_data ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let before = fts_data(&conn);
    drop(conn);
    workspace.write("source/lib.rs", &format!("{code}\n"));
    acdd_index::pipeline::delta_with_selection(
        &source,
        &path,
        &["lib.rs".into()],
        None,
        Some(&workspace.path("cache")),
    )
    .unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(
        fts_data(&conn),
        before,
        "clean delta must not mutate node FTS"
    );
    commitments::verify(&conn).unwrap();
}

#[cfg(feature = "lang-rust")]
#[test]
fn cold_node_fts_is_one_segment_sealed_without_vocab_fallback() {
    let workspace = crate::common::Workspace::new();
    let source = workspace.path("source");
    // More symbols than one multi-value insert batch holds (500 rows).
    let code: String = (0..1_200)
        .map(|i| format!("pub fn segmented_symbol_{i}() {{}}\n"))
        .collect();
    workspace.write("source/lib.rs", &code);
    let path = workspace.path("pipeline.sqlite");
    acdd_index::pipeline::build(&source, &path, None).unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |row| row.get(0)).unwrap() };
    assert_eq!(
        count("SELECT count(DISTINCT segid) FROM node_search_idx"),
        1
    );
    commitments::verify(&conn).unwrap();
    assert_eq!(
        count("SELECT count(*) FROM sqlite_temp_master WHERE name='node_search_commit_vocab'"),
        0,
        "single-segment node_search must digest through the FTS5 fast path"
    );
}
