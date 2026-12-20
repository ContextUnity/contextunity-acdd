//! Read-only report queries outside the run graph: blackboard, tombstones, spec numbering,
//! and observability aggregates.

use super::super::row_decode::{
    collect_rows, map_sql_err, parse_enum, query_opt_decoded, to_u64, to_usize, FromRow,
};
use super::read_tx::with_read_tx;
use crate::types::{
    BlackboardListReq, BlackboardPage, BlackboardRecord, NodeStatus, ObservabilitySnapshot,
    RunTombstoneRecord, TraceStatus,
};
use acdd_core::contracts::ids::RunId;
use acdd_core::errors::{AcddError, ErrorCode};
use rusqlite::{params, params_from_iter, types::Value as SqlValue, Connection, OptionalExtension};
use std::collections::BTreeMap;
use std::path::Path;

pub(super) const TOMBSTONE_COLS: &str = "run_id, run_name, collection, workspace, spec_id, title, \
    profile_id, is_ephemeral, generation, terminal_status, target_base, target_base_commit, \
    archive_path, closed_commit, cleanup_pending, cleanup_manifest_json, summary_json, \
    metrics_json, closed_at";

pub(crate) fn list_blackboard(
    conn: &Connection,
    run_id: &RunId,
    req: &BlackboardListReq,
) -> Result<BlackboardPage, AcddError> {
    with_read_tx(conn, "begin list_blackboard", || {
        list_blackboard_inner(conn, run_id, req)
    })
}

fn list_blackboard_inner(
    conn: &Connection,
    run_id: &RunId,
    req: &BlackboardListReq,
) -> Result<BlackboardPage, AcddError> {
    let limit = req.limit.clamp(1, 100);
    let offset = req.offset;

    let run_gen: Option<i64> = conn
        .query_row(
            "SELECT generation FROM runs WHERE run_id = ?1",
            params![run_id.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| map_sql_err(err, "list_blackboard(runs.generation)"))?;

    let observed_gen = match run_gen {
        Some(g) => Some(to_u64(g, "runs.generation")?),
        None => {
            let tomb_gen: Option<i64> = conn
                .query_row(
                    "SELECT generation FROM run_tombstones WHERE run_id = ?1",
                    params![run_id.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| map_sql_err(err, "list_blackboard(tombstones.generation)"))?;
            tomb_gen
                .map(|g| to_u64(g, "run_tombstones.generation"))
                .transpose()?
        }
    };

    if let Some(expected_gen) = req.generation {
        if observed_gen != Some(expected_gen) {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "blackboard run generation mismatch for '{}': expected {expected_gen}, observed {:?}",
                    run_id, observed_gen
                ),
            ));
        }
    }

    let mut clauses = vec!["run_id = ?"];
    let mut bind_values = vec![SqlValue::Text(run_id.as_str().to_owned())];
    if let Some(node_id) = &req.node_id {
        clauses.push("node_id = ?");
        bind_values.push(SqlValue::Text(node_id.as_str().to_owned()));
    }
    if let Some(recipient_node_id) = &req.recipient_node_id {
        clauses.push("recipient_node_id = ?");
        bind_values.push(SqlValue::Text(recipient_node_id.as_str().to_owned()));
    }
    if let Some(topic) = req.topic {
        clauses.push("topic = ?");
        bind_values.push(SqlValue::Text(topic.as_str().to_owned()));
    }
    if let Some(status) = req.status {
        clauses.push("status = ?");
        bind_values.push(SqlValue::Text(status.as_str().to_owned()));
    }
    if let Some(thread_id) = &req.thread_id {
        clauses.push("thread_id = ?");
        bind_values.push(SqlValue::Text(thread_id.as_str().to_owned()));
    }
    if let Some(since_seq) = req.since_seq {
        clauses.push("seq > ?");
        bind_values.push(SqlValue::Integer(since_seq));
    }
    if let Some(recipient) = &req.recipient {
        clauses.push("EXISTS (SELECT 1 FROM json_each(mentions_json) WHERE value IN (?, '@all'))");
        bind_values.push(SqlValue::Text(recipient.clone()));
    } else if req.mentions_only {
        clauses.push("mentions_json != '[]'");
    }
    let where_sql = clauses.join(" AND ");

    let count_sql = format!("SELECT COUNT(*) FROM blackboard WHERE {where_sql}");
    let total_raw: i64 = conn
        .query_row(&count_sql, params_from_iter(bind_values.iter()), |row| {
            row.get(0)
        })
        .map_err(|err| map_sql_err(err, "list_blackboard(count)"))?;
    let total = to_usize(total_raw, "blackboard.total")?;

    let mut page_params = bind_values;
    page_params.push(SqlValue::Integer(i64::try_from(limit).unwrap_or(100)));
    page_params.push(SqlValue::Integer(i64::try_from(offset).unwrap_or(i64::MAX)));

    let page_sql = format!(
        "SELECT id, run_id, node_id, recipient_node_id, subtask_ref, gate, author, topic, status, payload, created_at, mentions_json, thread_id, seq
         FROM blackboard
         WHERE {where_sql}
         ORDER BY seq ASC, id ASC
         LIMIT ? OFFSET ?"
    );
    let mut stmt = conn
        .prepare(&page_sql)
        .map_err(|err| map_sql_err(err, "prepare list_blackboard"))?;
    let items = collect_rows(
        &mut stmt,
        params_from_iter(page_params.iter()),
        BlackboardRecord::from_row,
        "list_blackboard(rows)",
    )?;

    Ok(BlackboardPage {
        items,
        total,
        generation: observed_gen.unwrap_or(0),
        limit,
        offset,
    })
}

pub(crate) fn load_tombstone(
    conn: &Connection,
    run_id: &RunId,
) -> Result<Option<RunTombstoneRecord>, AcddError> {
    let sql = format!("SELECT {TOMBSTONE_COLS} FROM run_tombstones WHERE run_id = ?1");
    query_opt_decoded(
        conn,
        &sql,
        params![run_id.as_str()],
        RunTombstoneRecord::from_row,
        "load_tombstone",
    )
}

fn extract_spec_number(candidate: &str, prefix: &str) -> Option<u32> {
    let stem = Path::new(candidate)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(candidate);
    let rest = stem.strip_prefix(prefix)?.strip_prefix('-')?;
    let digits = rest.split('-').next()?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok()
}

pub(crate) fn max_spec_numbers(
    conn: &Connection,
    keys: &[(String, String)],
) -> Result<BTreeMap<(String, String), u32>, AcddError> {
    if keys.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut prefixes_by_col: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (collection, prefix) in keys {
        prefixes_by_col
            .entry(collection.as_str())
            .or_default()
            .push(prefix.as_str());
    }
    with_read_tx(conn, "begin max_spec_numbers", || {
        let mut out: BTreeMap<(String, String), u32> = BTreeMap::new();
        let mut update = |collection: &str, candidates: &[Option<String>]| {
            let Some(prefixes) = prefixes_by_col.get(collection) else {
                return;
            };
            for candidate in candidates.iter().flatten() {
                for prefix in prefixes {
                    if let Some(num) = extract_spec_number(candidate, prefix) {
                        let key = (collection.to_owned(), (*prefix).to_owned());
                        out.entry(key)
                            .and_modify(|cur| *cur = (*cur).max(num))
                            .or_insert(num);
                    }
                }
            }
        };

        let cols: Vec<SqlValue> = prefixes_by_col
            .keys()
            .map(|c| SqlValue::Text((*c).to_owned()))
            .collect();
        let placeholders = vec!["?"; cols.len()].join(", ");

        let runs_sql = format!(
            "SELECT collection, run_name, spec_path FROM runs WHERE collection IN ({placeholders})"
        );
        let mut runs_stmt = conn
            .prepare(&runs_sql)
            .map_err(|err| map_sql_err(err, "prepare max_spec_numbers(runs)"))?;
        let runs_rows = runs_stmt
            .query_map(params_from_iter(cols.iter()), |row| {
                let collection: String = row.get(0)?;
                let run_name: String = row.get(1)?;
                let spec_path: Option<String> = row.get(2)?;
                Ok((collection, run_name, spec_path))
            })
            .map_err(|err| map_sql_err(err, "max_spec_numbers(runs)"))?;
        for row in runs_rows {
            let (collection, run_name, spec_path) =
                row.map_err(|err| map_sql_err(err, "max_spec_numbers(runs row)"))?;
            update(&collection, &[Some(run_name), spec_path]);
        }

        let tomb_sql = format!(
            "SELECT collection, run_name, spec_id, archive_path FROM run_tombstones WHERE collection IN ({placeholders})"
        );
        let mut tomb_stmt = conn
            .prepare(&tomb_sql)
            .map_err(|err| map_sql_err(err, "prepare max_spec_numbers(run_tombstones)"))?;
        let tomb_rows = tomb_stmt
            .query_map(params_from_iter(cols.iter()), |row| {
                let collection: String = row.get(0)?;
                let run_name: String = row.get(1)?;
                let spec_id: Option<String> = row.get(2)?;
                let archive_path: Option<String> = row.get(3)?;
                Ok((collection, run_name, spec_id, archive_path))
            })
            .map_err(|err| map_sql_err(err, "max_spec_numbers(run_tombstones)"))?;
        for row in tomb_rows {
            let (collection, run_name, spec_id, archive_path) =
                row.map_err(|err| map_sql_err(err, "max_spec_numbers(run_tombstones row)"))?;
            update(&collection, &[Some(run_name), spec_id, archive_path]);
        }

        Ok(out)
    })
}

pub(crate) fn max_spec_number(
    conn: &Connection,
    collection: &str,
    prefix: &str,
) -> Result<Option<u32>, AcddError> {
    let key = (collection.to_string(), prefix.to_string());
    let mut map = max_spec_numbers(conn, std::slice::from_ref(&key))?;
    Ok(map.remove(&key))
}

pub(crate) fn observability_snapshot(
    conn: &Connection,
) -> Result<ObservabilitySnapshot, AcddError> {
    with_read_tx(conn, "begin observability_snapshot", || {
        observability_snapshot_inner(conn)
    })
}

/// Row count per `status` of `table`, each status validated as a closed `T` wire value.
fn status_counts<T: std::str::FromStr<Err = AcddError>>(
    conn: &Connection,
    table: &str,
) -> Result<BTreeMap<String, usize>, AcddError> {
    let context = format!("observability_snapshot({table})");
    let mut stmt = conn
        .prepare(&format!(
            "SELECT status, COUNT(*) FROM {table} GROUP BY status"
        ))
        .map_err(|err| map_sql_err(err, &context))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|err| map_sql_err(err, &context))?;
    let mut counts = BTreeMap::new();
    for row in rows {
        let (status, count) = row.map_err(|err| map_sql_err(err, &context))?;
        parse_enum::<T>(&status, &format!("{table}.status"))?;
        counts.insert(status, to_usize(count, &context)?);
    }
    Ok(counts)
}

fn observability_snapshot_inner(conn: &Connection) -> Result<ObservabilitySnapshot, AcddError> {
    let active_runs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM runs WHERE status = 'active'",
            [],
            |row| row.get(0),
        )
        .map_err(|err| map_sql_err(err, "observability_snapshot(active_runs)"))?;

    let completed_runs: i64 = conn
        .query_row(
            "SELECT
                (SELECT COUNT(*) FROM run_tombstones WHERE terminal_status = 'completed') +
                (SELECT COUNT(*) FROM runs WHERE status = 'completed')",
            [],
            |row| row.get(0),
        )
        .map_err(|err| map_sql_err(err, "observability_snapshot(completed_runs)"))?;

    let cleared_runs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM run_tombstones WHERE terminal_status = 'cleared'",
            [],
            |row| row.get(0),
        )
        .map_err(|err| map_sql_err(err, "observability_snapshot(cleared_runs)"))?;

    let nodes_by_status = status_counts::<NodeStatus>(conn, "gate_nodes")?;

    let active_claims: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM gate_claims WHERE outcome = 'active'",
            [],
            |row| row.get(0),
        )
        .map_err(|err| map_sql_err(err, "observability_snapshot(active_claims)"))?;

    let traces_by_status = status_counts::<TraceStatus>(conn, "gate_traces")?;

    let open_blackboard_items: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM blackboard WHERE status = 'open'",
            [],
            |row| row.get(0),
        )
        .map_err(|err| map_sql_err(err, "observability_snapshot(open_blackboard_items)"))?;

    Ok(ObservabilitySnapshot {
        active_runs: to_usize(active_runs, "active_runs")?,
        completed_runs: to_usize(completed_runs, "completed_runs")?,
        cleared_runs: to_usize(cleared_runs, "cleared_runs")?,
        nodes_by_status,
        active_claims: to_usize(active_claims, "active_claims")?,
        traces_by_status,
        open_blackboard_items: to_usize(open_blackboard_items, "open_blackboard_items")?,
    })
}
