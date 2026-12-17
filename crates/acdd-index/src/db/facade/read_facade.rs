use super::codemap::CodeMapReader;
use super::codemap_handle::IndexError;
use crate::db::reader::{
    batch_enclosing_for_paths, batch_enclosing_ranges, find_enclosing_range,
    inspect_paged_with_path, preload_governance, EnclosingSymbol, PreloadedGovernance,
};
use acdd_core::config::Adapter;
use acdd_core::contracts::model::ReadMode;
use acdd_core::response::{QueryOptions, SourceOptions};
use acdd_lint::ArchitectureConfig;
use rusqlite::{params, Connection, Row};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) struct PreloadedReadData {
    pub(crate) gov: Option<PreloadedGovernance>,
    pub(crate) edge_stats: BTreeMap<String, (u64, u64, u64, u64)>,
    pub(crate) id_edge_stats: BTreeMap<String, (u64, u64, u64, u64)>,
    pub(crate) id_siblings: BTreeMap<String, Vec<String>>,
    pub(crate) doc_hints: BTreeMap<String, Option<(String, String)>>,
    pub(crate) id_doc_hints: BTreeMap<String, Option<(String, String)>>,
    pub(crate) enclosing_symbols: BTreeMap<String, Vec<EnclosingSymbol>>,
}

fn keyed_rows<T>(
    conn: &Connection,
    sql: &str,
    keys: &[String],
    row: impl FnMut(&Row<'_>) -> rusqlite::Result<(String, T)>,
) -> Vec<(String, T)> {
    let Ok(keys_json) = serde_json::to_string(keys) else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare_cached(sql) else {
        return Vec::new();
    };
    stmt.query_map([&keys_json], row)
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

fn edge_stats_row(r: &Row<'_>) -> rusqlite::Result<(String, (u64, u64, u64, u64))> {
    Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
}

fn load_doc_hint_map(
    conn: &Connection,
    sql: &str,
    keys: &[String],
) -> BTreeMap<String, Option<(String, String)>> {
    let mut map: BTreeMap<String, Option<(String, String)>> =
        keys.iter().map(|k| (k.clone(), None)).collect();
    let hints = keyed_rows(conn, sql, keys, |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))));
    for (k, hint) in hints {
        map.entry(k).or_insert(None).get_or_insert(hint);
    }
    map
}

impl PreloadedReadData {
    pub(crate) fn load(
        reader: &CodeMapReader,
        // Caller lint configuration; `Some` exactly when the code subsystem is enabled.
        codemap_lint: Option<&ArchitectureConfig>,
        paths: &[String],
        snippet_ids: &[String],
        protected: &[String],
        mode: ReadMode,
        include_docs_hints: bool,
    ) -> Self {
        let conn = reader.conn();
        let codemap_enabled = codemap_lint.is_some();
        let mut data = Self {
            gov: codemap_lint.and_then(|lint| {
                preload_governance(
                    conn,
                    Some(lint),
                    paths,
                    protected,
                    mode == ReadMode::Outline,
                )
                .ok()
            }),
            edge_stats: BTreeMap::new(),
            id_edge_stats: BTreeMap::new(),
            id_siblings: BTreeMap::new(),
            doc_hints: BTreeMap::new(),
            id_doc_hints: BTreeMap::new(),
            enclosing_symbols: BTreeMap::new(),
        };
        if codemap_enabled && !snippet_ids.is_empty() {
            data.id_edge_stats = keyed_rows(
                conn,
                "WITH target_ids(id) AS (SELECT value FROM json_each(?1)), \
                 selected(id, hash) AS (SELECT n.id, n.node_hash FROM nodes n JOIN target_ids ti ON ti.id = n.id) \
                 SELECT s.id, count(e.src_hash), \
                   count(DISTINCT CASE WHEN e.kind='calls' AND e.dst_hash=s.hash THEN e.src_hash END), \
                   coalesce(sum(CASE WHEN e.kind IN ('implements','inherits') AND e.dst_hash=s.hash THEN 1 ELSE 0 END), 0), \
                   coalesce(sum(CASE WHEN e.kind='governs' AND e.dst_hash=s.hash THEN 1 ELSE 0 END), 0) \
                 FROM selected s LEFT JOIN edges e ON e.src_hash = s.hash OR e.dst_hash = s.hash GROUP BY s.id",
                snippet_ids,
                edge_stats_row,
            )
            .into_iter()
            .collect();
            let siblings = keyed_rows(
                conn,
                "WITH target_ids(id) AS (SELECT value FROM json_each(?1)) \
                 SELECT DISTINCT dst.id, src.name FROM target_ids ti \
                 JOIN nodes dst ON dst.id = ti.id \
                 JOIN edges e ON e.dst_hash = dst.node_hash AND e.kind IN ('implements','inherits') \
                 JOIN nodes src ON src.node_hash = e.src_hash ORDER BY dst.id, src.name ASC",
                snippet_ids,
                |r| Ok((r.get(0)?, r.get::<_, String>(1)?)),
            );
            for (id, name) in siblings {
                let entry = data.id_siblings.entry(id).or_default();
                if entry.len() < 3 {
                    entry.push(name);
                }
            }
        }
        if include_docs_hints && !snippet_ids.is_empty() {
            data.id_doc_hints = load_doc_hint_map(
                conn,
                "WITH target_ids(id) AS (SELECT value FROM json_each(?1)) \
                 SELECT target.id, d.path, d.section_title FROM target_ids ti \
                 JOIN nodes target ON target.id = ti.id \
                 JOIN edges e ON e.dst_hash = target.node_hash AND e.kind IN ('documents','governs') \
                 JOIN nodes dn ON dn.node_hash = e.src_hash \
                 JOIN doc_sections d ON d.doc_id = dn.id ORDER BY 1, 2, 3",
                snippet_ids,
            );
        }
        if paths.is_empty() {
            return data;
        }
        if codemap_enabled {
            data.edge_stats = keyed_rows(
                conn,
                "WITH target_paths(path) AS (SELECT value FROM json_each(?1)), \
                 selected(path, hash) AS ( \
                   SELECT p.path, n.node_hash FROM nodes n \
                   JOIN path_dictionary p ON p.path_id = n.path_id \
                   JOIN target_paths tp ON tp.path = p.path \
                 ) \
                 SELECT s.path, \
                   count(DISTINCT e.rowid), \
                   count(DISTINCT CASE WHEN e.kind='calls' AND e.dst_hash=s.hash THEN e.src_hash END), \
                   coalesce(sum(CASE WHEN e.kind IN ('implements','inherits') AND e.dst_hash=s.hash THEN 1 ELSE 0 END), 0), \
                   coalesce(sum(CASE WHEN e.kind='governs' AND e.dst_hash=s.hash THEN 1 ELSE 0 END), 0) \
                 FROM selected s \
                 LEFT JOIN edges e ON e.src_hash = s.hash OR e.dst_hash = s.hash \
                 GROUP BY s.path",
                paths,
                edge_stats_row,
            )
            .into_iter()
            .collect();
            if matches!(mode, ReadMode::Lines | ReadMode::Search) {
                let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
                data.enclosing_symbols = batch_enclosing_for_paths(conn, &refs).unwrap_or_default();
            }
        }
        if include_docs_hints {
            data.doc_hints = load_doc_hint_map(
                conn,
                "WITH target_paths(path) AS (SELECT value FROM json_each(?1)) \
                 SELECT tp.path, d.path, d.section_title \
                 FROM target_paths tp \
                 JOIN doc_sections d ON d.path = tp.path \
                 UNION ALL \
                 SELECT p.path, d.path, d.section_title \
                 FROM target_paths tp \
                 JOIN path_dictionary p ON p.path = tp.path \
                 JOIN nodes target ON target.path_id = p.path_id \
                 JOIN edges e ON e.dst_hash = target.node_hash AND e.kind IN ('documents','governs') \
                 JOIN nodes dn ON dn.node_hash = e.src_hash \
                 JOIN doc_sections d ON d.doc_id = dn.id \
                 ORDER BY 1, 2, 3",
                paths,
            );
        }
        data
    }

    pub(crate) fn enclosing_for_lines(
        &self,
        path: &str,
        start: u64,
        end: u64,
    ) -> Option<(String, String)> {
        let syms = self.enclosing_symbols.get(path)?;
        let sym = find_enclosing_range(syms, start, end)?;
        Some((sym.kind.clone(), sym.selector.clone()))
    }
}

pub(crate) fn edge_stats_for_path_or_id(
    reader: &CodeMapReader,
    id: &str,
    path: &str,
) -> Result<(u64, u64, u64, u64), IndexError> {
    reader.conn().query_row(
        "WITH selected(hash) AS (SELECT n.node_hash FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE (?1!='' AND n.id=?1) OR (?1='' AND p.path=?2)) SELECT count(*),count(DISTINCT CASE WHEN e.kind='calls' AND e.dst_hash IN (SELECT hash FROM selected) THEN e.src_hash END),coalesce(sum(e.kind IN ('implements','inherits') AND e.dst_hash IN (SELECT hash FROM selected)),0),coalesce(sum(e.kind='governs' AND e.dst_hash IN (SELECT hash FROM selected)),0) FROM edges e WHERE e.src_hash IN (SELECT hash FROM selected) OR e.dst_hash IN (SELECT hash FROM selected)",
        params![id, path],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).map_err(|err| IndexError::from_anyhow(err.into()))
}

pub(crate) fn trait_siblings_for_id(reader: &CodeMapReader, id: &str) -> Vec<String> {
    if let Ok(mut stmt) = reader.conn().prepare_cached(
        "SELECT DISTINCT src.name FROM edges e \
         JOIN nodes dst ON dst.node_hash = e.dst_hash \
         JOIN nodes src ON src.node_hash = e.src_hash \
         WHERE dst.id = ?1 AND e.kind IN ('implements','inherits') \
         ORDER BY src.name ASC LIMIT 3",
    ) {
        stmt.query_map([id], |r| r.get::<_, String>(0))
            .ok()
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    }
}

pub(crate) fn doc_hint_for_path_or_id(
    reader: &CodeMapReader,
    path: &str,
    id: &str,
) -> Result<Option<(String, String)>, IndexError> {
    let mut stmt = reader.conn().prepare_cached(
        "SELECT DISTINCT d.path,d.section_title FROM doc_sections d LEFT JOIN nodes dn ON dn.id=d.doc_id LEFT JOIN edges e ON e.src_hash=dn.node_hash AND e.kind IN ('documents','governs') LEFT JOIN nodes target ON target.node_hash=e.dst_hash LEFT JOIN path_dictionary p ON p.path_id=target.path_id WHERE d.path=?1 OR (?2!='' AND target.id=?2) OR (?2='' AND p.path=?1) ORDER BY d.path,d.section_title LIMIT 1",
    ).map_err(|err| IndexError::from_anyhow(err.into()))?;
    let found = stmt
        .query_map(params![path, id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|err| IndexError::from_anyhow(err.into()))?
        .next()
        .transpose()
        .map_err(|err| IndexError::from_anyhow(err.into()))?;
    Ok(found)
}

pub(crate) fn tests_paged_for_read(
    reader: &CodeMapReader,
    selector: &str,
    path: Option<&str>,
    dir: &str,
    page: &QueryOptions,
) -> Result<Value, IndexError> {
    crate::db::symbols::tests_paged_with_path(reader.conn(), selector, path, dir, page)
        .map_err(IndexError::from_anyhow)
}

pub(crate) fn inspect_paged_for_read(
    reader: &CodeMapReader,
    selector: &str,
    path: Option<&str>,
    include_doc: bool,
    page: &QueryOptions,
) -> Result<Value, IndexError> {
    inspect_paged_with_path(reader.conn(), selector, path, include_doc, page)
        .map_err(IndexError::from_anyhow)
}

pub(crate) fn snippet_paged_for_read(
    reader: &CodeMapReader,
    root: &Path,
    selector: &str,
    path: Option<&str>,
    source: &SourceOptions,
    page: &QueryOptions,
    max_output_bytes: usize,
) -> Result<Value, IndexError> {
    crate::db::symbols::snippet_paged_with_response_budget(
        reader.conn(),
        root,
        selector,
        path,
        source,
        page,
        max_output_bytes,
    )
    .map_err(IndexError::from_anyhow)
}

pub(crate) fn batch_enclosing_ranges_for_read(
    reader: &CodeMapReader,
    path: &str,
    ranges: &[(u64, u64)],
) -> Result<BTreeMap<(u64, u64), EnclosingSymbol>, IndexError> {
    batch_enclosing_ranges(reader.conn(), path, ranges).map_err(IndexError::from_anyhow)
}

pub(crate) fn batch_enclosing_for_paths_for_read(
    reader: &CodeMapReader,
    paths: &[&str],
) -> Result<BTreeMap<String, Vec<EnclosingSymbol>>, IndexError> {
    batch_enclosing_for_paths(reader.conn(), paths).map_err(IndexError::from_anyhow)
}

pub(crate) fn evaluate_edit_pulse_for_read(
    reader: Option<&CodeMapReader>,
    root: &Path,
    adapter: &Adapter,
    lint: &ArchitectureConfig,
    path: &str,
    revision: &str,
) -> Result<crate::db::lint::edit_pulse::types::EditPulseReport, IndexError> {
    let paths = [path.to_owned()];
    let policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    let req = crate::db::lint::EditPulseRequest {
        workspace_root: root,
        paths: &paths,
        architecture: Some(lint),
        policy: &policy,
        git_baseline: Some(revision),
        adapter: Some(adapter),
        link_fn: None,
    };
    super::codemap::evaluate_edit_pulse(reader, &req).map_err(IndexError::from_anyhow)
}
