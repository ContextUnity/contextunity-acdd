pub(crate) const MAX_MULTI_VALUE_BATCH_ROWS: usize = 500;
use anyhow::{bail, Context, Result};
use rusqlite::limits::Limit;
use rusqlite::params_from_iter;
use rusqlite::types::{ToSql, Value as SqlValue};
use rusqlite::Connection;
use std::sync::Arc;

pub(super) fn multi_value_batch_rows<const COLUMNS: usize>(conn: &Connection) -> Result<usize> {
    let variable_limit = usize::try_from(conn.limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER))
        .context("SQLite variable limit must be non-negative")?;
    let rows = (variable_limit / COLUMNS).min(MAX_MULTI_VALUE_BATCH_ROWS);
    if rows == 0 {
        bail!("SQLite variable limit cannot fit a {COLUMNS}-column insert");
    }
    Ok(rows)
}

pub(super) enum BorrowedSqlValue<'a> {
    Integer(i64),
    Real(f64),
    Text(&'a str),
    OwnedText(String),
    OwnedJsonText(Vec<u8>),
    SharedText(Arc<str>),
    OwnedBlob(Vec<u8>),
}

impl ToSql for BorrowedSqlValue<'_> {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        use rusqlite::types::{ToSqlOutput, ValueRef};
        Ok(ToSqlOutput::Borrowed(match self {
            Self::Integer(value) => ValueRef::Integer(*value),
            Self::Real(value) => ValueRef::Real(*value),
            Self::Text(value) => ValueRef::Text(value.as_bytes()),
            Self::OwnedText(value) => ValueRef::Text(value.as_bytes()),
            Self::OwnedJsonText(value) => ValueRef::Text(value),
            Self::SharedText(value) => ValueRef::Text(value.as_bytes()),
            Self::OwnedBlob(value) => ValueRef::Blob(value),
        }))
    }
}

pub(super) struct MultiValueBatch<'conn, const COLUMNS: usize, T: ToSql = SqlValue> {
    conn: &'conn Connection,
    prefix: &'static str,
    suffix: &'static str,
    rows: Vec<[T; COLUMNS]>,
    max_rows: usize,
    full_statement: rusqlite::Statement<'conn>,
}

impl<'conn, const COLUMNS: usize, T: ToSql> MultiValueBatch<'conn, COLUMNS, T> {
    pub(super) fn new(conn: &'conn Connection, prefix: &'static str) -> Result<Self> {
        Self::with_suffix(conn, prefix, "")
    }

    pub(super) fn with_suffix(
        conn: &'conn Connection,
        prefix: &'static str,
        suffix: &'static str,
    ) -> Result<Self> {
        let max_rows = multi_value_batch_rows::<COLUMNS>(conn)?;
        Ok(Self {
            conn,
            prefix,
            suffix,
            rows: Vec::with_capacity(max_rows),
            max_rows,
            full_statement: conn
                .prepare(&(multi_value_insert_sql::<COLUMNS>(prefix, max_rows) + suffix))?,
        })
    }

    pub(super) fn push(&mut self, row: [T; COLUMNS]) -> Result<()> {
        self.rows.push(row);
        if self.rows.len() == self.max_rows {
            self.flush()?;
        }
        Ok(())
    }

    pub(super) fn flush(&mut self) -> Result<()> {
        if self.rows.len() == self.max_rows {
            self.full_statement.execute(params_from_iter(
                self.rows.iter().flat_map(|row| row.iter()),
            ))?;
        } else if self.suffix.is_empty() {
            insert_multi_value_batch(self.conn, self.prefix, &self.rows)?;
        } else if !self.rows.is_empty() {
            let sql = multi_value_insert_sql::<COLUMNS>(self.prefix, self.rows.len()) + self.suffix;
            self.conn.prepare_cached(&sql)?.execute(params_from_iter(
                self.rows.iter().flat_map(|row| row.iter()),
            ))?;
        }
        self.rows.clear();
        Ok(())
    }
}

fn multi_value_insert_sql<const COLUMNS: usize>(prefix: &str, rows: usize) -> String {
    let mut row_template = String::with_capacity(COLUMNS * 2 + 1);
    row_template.push('(');
    for column in 0..COLUMNS {
        if column > 0 {
            row_template.push(',');
        }
        row_template.push('?');
    }
    row_template.push(')');
    let mut sql = String::with_capacity(prefix.len() + rows * (row_template.len() + 1));
    sql.push_str(prefix);
    for row in 0..rows {
        if row > 0 {
            sql.push(',');
        }
        sql.push_str(&row_template);
    }
    sql
}

pub(super) fn insert_multi_value_batch<const COLUMNS: usize>(
    tx: &Connection,
    prefix: &str,
    batch: &[[impl ToSql; COLUMNS]],
) -> Result<()> {
    if batch.is_empty() {
        return Ok(());
    }

    let max_rows = multi_value_batch_rows::<COLUMNS>(tx)?;
    for rows in batch.chunks(max_rows) {
        let sql = multi_value_insert_sql::<COLUMNS>(prefix, rows.len());
        let values = rows.iter().flat_map(|row| row.iter());
        tx.prepare_cached(&sql)?.execute(params_from_iter(values))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{dictionary::*, graph_persistence::*, ingest::*};
    use super::{
        insert_multi_value_batch, multi_value_batch_rows, BorrowedSqlValue,
        MAX_MULTI_VALUE_BATCH_ROWS,
    };
    use crate::models::compact_graph::{CompactCoverage as Coverage, CompactEdge, CompactGraph};
    use crate::models::{Facts, FileEntry, Node, Reference};
    use crate::semantic::typed_facts::TypedFacts;
    use crate::store::schema::SCHEMA_DDL;
    use rusqlite::{limits::Limit, types::Value as SqlValue, Connection};
    use serde_json::json;
    use std::{borrow::Cow, collections::BTreeMap};

    fn entries_and_facts(count: usize) -> (Vec<FileEntry>, BTreeMap<String, TypedFacts>) {
        let mut entries = Vec::with_capacity(count);
        let mut facts = BTreeMap::new();
        for index in 0..count {
            let path = format!("src/file-{index:03}.rs");
            entries.push(FileEntry {
                path: path.clone(),
                digest: format!("digest-{index}"),
                bytes: 1,
                mtime_ns: 0,
                identity: [0; 3],
                language: "rust".into(),
                is_doc: false,
                role: Default::default(),
            });
            facts.insert(
                path.clone(),
                TypedFacts::from_public(Facts {
                    nodes: vec![Node {
                        native_semantic: None,
                        id: format!("function:{path}"),
                        kind: crate::models::tags::NodeKind::Function,
                        name: format!("function_{index}"),
                        qualname: format!("function_{index}"),
                        path,
                        line: 1,
                        end_line: 1,
                        is_test: false,
                        language: crate::models::tags::LanguageId::Rust,
                        generated: false,
                        details: serde_json::Value::Null,
                    }],
                    ..Facts::default()
                }),
            );
        }
        (entries, facts)
    }

    fn constrain_variable_limit(conn: &Connection) -> i32 {
        let limit = conn.limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER);
        assert!(limit >= 15, "test needs enough variables for one node row");
        let constrained = limit.min(52);
        conn.set_limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER, constrained);
        assert_eq!(conn.limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER), constrained);
        constrained
    }

    fn row_count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
    }

    #[test]
    fn endpoint_hash_cache_preserves_targets_and_missing_endpoint_errors() {
        use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE nodes(id TEXT PRIMARY KEY,path TEXT); INSERT INTO nodes VALUES('node:λ','src/λ.rs');").unwrap();
        let mut statement = conn.prepare("SELECT path FROM nodes WHERE id=?1").unwrap();
        let mut cache = hashbrown::HashMap::new();
        assert_eq!(
            graph_endpoint_hashes(&mut cache, &mut statement, "node:λ", "other.rs", "calls")
                .unwrap(),
            (
                crate::models::stable_hash64("node:λ"),
                Some(crate::models::stable_hash64("src/λ.rs"))
            )
        );
        let missing =
            graph_endpoint_hashes(&mut cache, &mut statement, "missing", "other.rs", "calls")
                .unwrap_err()
                .to_string();
        assert_eq!(missing, "edge calls has missing endpoint missing");
        conn.authorizer(Some(|context: AuthContext<'_>| match context.action {
            AuthAction::Read {
                table_name: "nodes",
                ..
            } => Authorization::Deny,
            _ => Authorization::Allow,
        }));
        assert_eq!(
            graph_endpoint_hashes(&mut cache, &mut statement, "node:λ", "src/λ.rs", "calls")
                .unwrap(),
            (crate::models::stable_hash64("node:λ"), None)
        );
        assert_eq!(
            graph_endpoint_hashes(&mut cache, &mut statement, "missing", "other.rs", "calls")
                .unwrap_err()
                .to_string(),
            missing
        );
    }

    #[test]
    fn cold_dictionary_batches_match_first_seen_ids_and_delta_keeps_existing_ids() {
        fn open_dict_db(constrain: bool) -> Connection {
            let conn = Connection::open_in_memory().unwrap();
            conn.execute_batch(SCHEMA_DDL).unwrap();
            if constrain {
                constrain_variable_limit(&conn);
            }
            conn
        }
        let values = (0..251)
            .flat_map(|index| [format!("callee_{index}_λ'"), "duplicate".into()])
            .collect::<Vec<_>>();
        let old = open_dict_db(false);
        let cold = open_dict_db(true);
        let mut expressions = CoverageDictionaryTestCache::expressions(&old).unwrap();
        let mut evidence = CoverageDictionaryTestCache::evidence(&old).unwrap();
        let mut sorted = values.clone();
        sorted.sort_unstable();
        for value in &sorted {
            expressions.get_or_insert(value).unwrap();
            evidence.get_or_insert(value).unwrap();
        }
        let cold_expressions = prefill_coverage_dictionary(
            &cold,
            "coverage_expressions",
            "expression",
            "INSERT INTO coverage_expressions(expression_id,expression) VALUES",
            values.iter().map(String::as_str),
        )
        .unwrap();
        let cold_evidence = prefill_coverage_dictionary(
            &cold,
            "coverage_evidence",
            "evidence",
            "INSERT INTO coverage_evidence(evidence_id,evidence) VALUES",
            values.iter().map(String::as_str),
        )
        .unwrap();
        assert_eq!(
            cold_expressions,
            expressions
                .cache
                .iter()
                .map(|(value, id)| (value.as_str(), *id))
                .collect()
        );
        assert_eq!(
            cold_evidence,
            evidence
                .cache
                .iter()
                .map(|(value, id)| (value.as_str(), *id))
                .collect()
        );
        for table in ["coverage_expressions", "coverage_evidence"] {
            let sql = format!("SELECT * FROM {table} ORDER BY 1");
            assert_eq!(
                crate::store::reader::rows(&old, &sql, &[], 1_000).unwrap(),
                crate::store::reader::rows(&cold, &sql, &[], 1_000).unwrap()
            );
        }
        cold.execute(
            "INSERT INTO coverage_expressions VALUES(999,'existing expression')",
            [],
        )
        .unwrap();
        cold.execute(
            "INSERT INTO coverage_evidence VALUES(999,'existing evidence')",
            [],
        )
        .unwrap();
        let mut expressions = CoverageDictionaryTestCache::expressions(&cold).unwrap();
        let mut evidence = CoverageDictionaryTestCache::evidence(&cold).unwrap();
        assert_eq!(
            expressions.get_or_insert("existing expression").unwrap(),
            999
        );
        assert_eq!(evidence.get_or_insert("existing evidence").unwrap(), 999);
        assert_eq!(expressions.get_or_insert("new expression").unwrap(), 1_000);
        assert_eq!(evidence.get_or_insert("new evidence").unwrap(), 1_000);
    }

    #[test]
    fn cold_shared_key_batches_preserve_keys_collisions_and_delta_lookup() {
        let old = Connection::open_in_memory().unwrap();
        old.execute_batch(SCHEMA_DDL).unwrap();
        let cold = Connection::open_in_memory().unwrap();
        cold.execute_batch(SCHEMA_DDL).unwrap();
        constrain_variable_limit(&cold);
        let mut original = SharedKeyCache::new(&old, false).unwrap();
        let mut batched = SharedKeyCache::new_batched(&cold).unwrap();
        for index in 0..251 {
            let key = format!("symbol_{index}_λ'");
            assert_eq!(
                original.get_or_insert_value(&key, None).unwrap(),
                batched.get_or_insert_value(&key, None).unwrap()
            );
            assert_eq!(
                batched.get_or_insert_value(&key, None).unwrap(),
                crate::models::stable_hash64(&key)
            );
        }
        batched.flush().unwrap();
        let sql = "SELECT * FROM shared_keys ORDER BY key_hash";
        assert_eq!(
            crate::store::reader::rows(&old, sql, &[], 1_000).unwrap(),
            crate::store::reader::rows(&cold, sql, &[], 1_000).unwrap()
        );
        let key = "collision probe";
        batched
            .hash_to_key
            .insert(crate::models::stable_hash64(key), "different key".into());
        assert!(batched
            .get_or_insert_value(key, None)
            .unwrap_err()
            .to_string()
            .contains("collision"));
        drop(batched);
        let mut delta = SharedKeyCache::new(&cold, true).unwrap();
        assert_eq!(
            delta.get_or_insert_value("symbol_0_λ'", None).unwrap(),
            crate::models::stable_hash64("symbol_0_λ'")
        );
        assert_eq!(row_count(&cold, "shared_keys"), 251);
    }

    #[test]
    fn semantic_dependencies_include_dynamic_receivers_without_scanning_dynamic_text() {
        let (_, mut files) = entries_and_facts(1);
        let facts = files.values_mut().next().unwrap();
        facts.nodes[0].details = json!({
            "value_flow":{"return_type":{"kind":"named","name":"pkg.Worker"}},
            "exports":[{"local":"factory", "module":"./provider"}],
            "param_types":{"client":{"text":"ParamType","expr":{"kind":"unknown"}}}
        });
        facts.nodes[0].ingest_semantics();
        facts.flows.ingest(&mut facts.facts.nodes[0]);
        let source = facts.nodes[0].id.clone();
        facts.push_reference(Reference {
            source,
            expression: "untrusted.dynamic.text".into(),
            kind: "calls".into(),
            line: 2,
            column: 0,
            alias: None,
            module: None,
            dynamic: true,
            receiver_hint: Some(crate::models::ReceiverHint::ConstructorResult {
                callee: "pkg.Factory".into(),
                member: "run".into(),
            }),
            in_loop: false,
        });
        let keys = facts.reference_keys();
        for key in [
            "pkg.Worker",
            "Worker",
            "pkg.Factory",
            "Factory",
            "factory",
            "./provider",
            "provider",
            "ParamType",
        ] {
            assert!(keys.contains(&key), "{key}");
        }
        assert!(!keys.contains(&"untrusted.dynamic.text"));
    }

    #[test]
    fn graph_owner_and_commitment_batches_preserve_rows_across_variable_limits() {
        let (entries, mut facts) = entries_and_facts(251);
        let mut graph = CompactGraph::default();
        for (index, file) in entries.iter().enumerate() {
            let f = facts.get_mut(&file.path).unwrap();
            f.nodes[0].details = json!({"default_export":true});
            let source = f.nodes[0].id.clone();
            f.references.push(Reference {
                source,
                expression: "remote.call".into(),
                kind: "calls".into(),
                line: 2,
                column: 0,
                alias: None,
                module: None,
                dynamic: false,
                receiver_hint: None,
                in_loop: false,
            });
            graph.edges.push(CompactEdge {
                src: f.nodes[0].id.as_str().into(),
                dst: format!("function:{}", entries[(index + 1) % entries.len()].path).into(),
                kind: crate::models::tags::EdgeKind::Calls,
                path: file.path.clone().into(),
                line: 2,
                evidence: "cross-file call λ'\0".into(),
                confidence: crate::models::tags::EdgeConfidence::Exact,
                in_loop: false,
            });
            for status in [
                "resolved",
                "unresolved",
                "ambiguous",
                "external",
                "external",
            ] {
                graph.coverage.push(Coverage {
                    path: file.path.clone().into(),
                    line: 3,
                    span: 0,
                    expression: format!("call_{status}_λ'\0"),
                    status: status.into(),
                    reason: Default::default(),
                    evidence: format!("evidence {status}").into(),
                    in_loop: false,
                });
            }
        }
        let snapshot = |constrained| {
            let mut conn = Connection::open_in_memory().unwrap();
            conn.execute_batch(SCHEMA_DDL).unwrap();
            if constrained {
                constrain_variable_limit(&conn);
            }
            let tx = conn.transaction().unwrap();
            let mut path_cache = PathDictionaryCache::new();
            persist_files(&tx, &mut path_cache, &entries, &facts, true).unwrap();
            let mut node_paths: hashbrown::HashMap<_, _> = facts
                .values()
                .flat_map(|f| f.nodes.iter())
                .map(|n| {
                    (
                        Cow::Borrowed(n.id.as_str()),
                        Some(CachedNodePath::from_shared(
                            &n.id,
                            std::sync::Arc::from(n.path.as_str()),
                        )),
                    )
                })
                .collect();
            persist_graph(
                &tx,
                &mut path_cache,
                &mut node_paths,
                crate::store::writer::graph_persistence::PersistGraphParams {
                    graph: &graph,
                    facts: &facts,
                    dependency_owners: None,
                    materialize_edges: true,
                },
                Some(&entries),
            )
            .unwrap();
            tx.commit().unwrap();
            assert_eq!(row_count(&conn, "resolution_coverage"), 251 * 4);
            assert_eq!(row_count(&conn, "dependencies"), 251);
            assert_eq!(row_count(&conn, "shared_owners"), 251 * 5);
            assert_eq!(row_count(&conn, "edge_occurrences"), 251);
            assert_eq!(row_count(&conn, "edges"), 251);
            let dependencies = crate::store::reader::rows(&conn,
                    "SELECT ordinal,target_hash,kind,symbol,resolution FROM dependencies WHERE owner_id=(SELECT path_id FROM path_dictionary WHERE path='src/file-000.rs') ORDER BY ordinal", &[], 10).unwrap();
            assert_eq!(dependencies.len(), 1);
            assert_eq!(dependencies[0]["ordinal"], 0);
            assert_eq!(dependencies[0]["resolution"], "resolved");
            assert!(dependencies[0]["target_hash"].as_i64().is_some());
            assert_eq!(dependencies[0]["kind"], "calls");
            assert_eq!(dependencies[0]["symbol"], "cross-file call λ'\0");
            let unresolved = crate::store::reader::rows(&conn,
                    &format!("SELECT d.kind,d.symbol,d.resolution FROM {} d WHERE d.owner_id=(SELECT path_id FROM path_dictionary WHERE path='src/file-000.rs')", crate::store::reader::sql::UNRESOLVED_DEPENDENCIES_SQL), &[], 10).unwrap();
            assert_eq!(unresolved.len(), 3);
            for status in ["unresolved", "ambiguous", "external"] {
                let dependency = unresolved
                    .iter()
                    .find(|row| row["resolution"] == status)
                    .unwrap();
                assert_eq!(dependency["kind"], "unresolved");
                assert_eq!(dependency["symbol"], format!("call_{status}_λ'\0"));
            }
            [
                "edge_occurrences",
                "edges",
                "shared_owners",
                "resolution_coverage",
                "dependencies",
            ]
            .map(|table| {
                crate::store::reader::rows(
                    &conn,
                    &format!("SELECT * FROM {table} ORDER BY 1,2,3,4"),
                    &[],
                    10_000,
                )
                .unwrap()
            })
        };
        assert_eq!(snapshot(false), snapshot(true));
    }

    #[test]
    fn multi_value_helper_splits_at_the_live_sqlite_variable_limit() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE pairs(left_value INTEGER,right_value INTEGER);")
            .unwrap();
        conn.set_limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 6);
        assert_eq!(conn.limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER), 6);
        assert_eq!(multi_value_batch_rows::<2>(&conn).unwrap(), 3);

        let batch = (0..8)
            .map(|value| [SqlValue::Integer(value), SqlValue::Integer(value * 10)])
            .collect::<Vec<_>>();
        insert_multi_value_batch(&conn, "INSERT INTO pairs VALUES", &batch).unwrap();
        assert_eq!(row_count(&conn, "pairs"), 8);
        assert_eq!(
            conn.query_row("SELECT sum(right_value) FROM pairs", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            280
        );
        for duplicate in [false, true] {
            {
                let guard = super::super::temp_table::TempTableGuard::new(
                    &conn,
                    "guard_test",
                    "(id INTEGER PRIMARY KEY, value TEXT)",
                )
                .unwrap();
                let mut rows = guard
                    .batch::<2, BorrowedSqlValue<'_>>("INSERT INTO guard_test VALUES")
                    .unwrap();
                rows.push([BorrowedSqlValue::Integer(1), BorrowedSqlValue::Text("one")])
                    .unwrap();
                if duplicate {
                    rows.push([
                        BorrowedSqlValue::Integer(1),
                        BorrowedSqlValue::Text("duplicate"),
                    ])
                    .unwrap();
                }
                assert_eq!(rows.flush().is_err(), duplicate);
            }
            let exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name='guard_test')",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(!exists);
        }
    }

    #[test]
    fn cold_file_node_and_search_inserts_respect_live_batch_boundaries() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA_DDL).unwrap();
        let variable_limit = usize::try_from(constrain_variable_limit(&conn)).unwrap();
        let rows_by_columns =
            [8, 14, 2].map(|columns| (variable_limit / columns).min(MAX_MULTI_VALUE_BATCH_ROWS));
        assert!(rows_by_columns
            .iter()
            .all(|rows| (1..=MAX_MULTI_VALUE_BATCH_ROWS).contains(rows)));
        assert_eq!(
            multi_value_batch_rows::<8>(&conn).unwrap(),
            rows_by_columns[0]
        );
        assert_eq!(
            multi_value_batch_rows::<14>(&conn).unwrap(),
            rows_by_columns[1]
        );
        assert_eq!(
            multi_value_batch_rows::<2>(&conn).unwrap(),
            rows_by_columns[2]
        );

        let (entries, facts) = entries_and_facts(251);
        let tx = conn.transaction().unwrap();
        let mut path_cache = PathDictionaryCache::new();
        persist_files(&tx, &mut path_cache, &entries, &facts, true).unwrap();
        tx.commit().unwrap();

        for table in [
            "source_inventory",
            "files",
            "local_facts",
            "nodes",
            "node_search",
        ] {
            assert_eq!(row_count(&conn, table), 251, "{table}");
        }
    }

    #[test]
    fn cold_batch_failure_rolls_back_previously_flushed_rows() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA_DDL).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER fail_selected_shared_owner
                 BEFORE INSERT ON shared_owners
                 WHEN (SELECT path FROM path_dictionary WHERE path_id=NEW.owner_id)='src/file-250.rs'
                 BEGIN SELECT RAISE(ABORT,'forced cold-batch failure'); END;",
        )
        .unwrap();
        constrain_variable_limit(&conn);
        let (entries, facts) = entries_and_facts(251);

        let error = {
            let tx = conn.transaction().unwrap();
            let mut path_cache = PathDictionaryCache::new();
            let error = persist_files(&tx, &mut path_cache, &entries, &facts, true)
                .expect_err("the injected late failure must abort persistence");
            drop(tx);
            error
        };
        assert!(
            error.to_string().contains("forced cold-batch failure"),
            "{error:#}"
        );

        for table in [
            "source_inventory",
            "files",
            "path_dictionary",
            "local_facts",
            "nodes",
            "node_search",
            "shared_keys",
            "shared_owners",
        ] {
            assert_eq!(row_count(&conn, table), 0, "{table} must roll back");
        }
    }
}
