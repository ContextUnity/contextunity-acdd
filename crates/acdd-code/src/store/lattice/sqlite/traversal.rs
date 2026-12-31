//! Traversal, liveness, cycle, duplicate, and file-domain SQLite loaders for [`super::SqliteLattice`].

use super::super::view::{
    CycleEdgeRow, LatticeView, LivenessEdgeRow, RawDuplicateCandidate, RawLivenessNode,
    RawMapperCandidate, RawNodeSummary, ShadowedStdlibRow, SQL_IN_CHUNK_SIZE,
};
use crate::models::details::NodeDetailKey;
use crate::models::tags::{CoverageStatus, EdgeKind, NodeKind};
use crate::store::reader::selectors::path_bounds;
use acdd_core::contracts::facts::{
    EdgeConfidence, FileRole, TestRole, UnresolvedReason, MACRO_EXPANSION_NOT_ANALYZED_MARKER,
};
use anyhow::{bail, Result};
use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap, HashSet};

/// SQL `WITH RECURSIVE` CTE defining `covered(node_hash)` via static `calls` edges from `test_case` nodes.
pub fn verified_calls_covered_cte() -> String {
    format!(
        "WITH RECURSIVE covered(node_hash) AS (\
         SELECT n.node_hash FROM nodes n WHERE n.is_test=1 AND json_extract(n.details,'$.test_role')='{}' \
         UNION SELECT e.dst_hash FROM edges e JOIN covered c ON c.node_hash=e.src_hash WHERE e.kind='{}')",
        TestRole::TestCase.as_str(),
        EdgeKind::Calls.as_str(),
    )
}

/// Target selector for the unified governing-invariant projection.
pub enum GoverningInvariantTarget<'a> {
    NodeId(&'a str),
    ScopePaths(&'a [String]),
}

/// Unified direct and bounded transitive governing-invariant projection over [`LatticeView`].
pub fn governing_invariants_on(
    lattice: &dyn LatticeView,
    target: GoverningInvariantTarget<'_>,
    direct_limit: Option<usize>,
    exclude_direct_from_transitive: bool,
) -> Result<acdd_core::ports::code_client::common::GoverningInvariantsView> {
    use acdd_core::ports::code_client::common::{
        GoverningInvariantItemView, GoverningInvariantsView, InvariantSourceView,
        OmittedInvariantSourceView,
    };
    use serde_json::Value;
    const TRANSITIVE_LIMIT: usize = 5;
    let (scope_cte, param) = match target {
        GoverningInvariantTarget::NodeId(node_id) => (
            "WITH scope_nodes(hash) AS (SELECT CAST(?1 AS INTEGER))",
            crate::models::stable_hash64(node_id).to_string(),
        ),
        GoverningInvariantTarget::ScopePaths([]) => {
            return Ok(GoverningInvariantsView {
                direct: Vec::new(),
                omitted_direct: 0,
                transitive_ids: Vec::new(),
                omitted_transitive: 0,
                omitted_sources: Vec::new(),
            });
        }
        GoverningInvariantTarget::ScopePaths(scope) => (
            "WITH scope_nodes(hash) AS (SELECT DISTINCT n.node_hash FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE EXISTS(SELECT 1 FROM json_each(?1) s WHERE p.path=trim(s.value,'/') OR substr(p.path,1,length(trim(s.value,'/'))+1)=trim(s.value,'/')||'/'))",
            serde_json::to_string(scope)?,
        ),
    };
    let governs = EdgeKind::Governs.as_str();
    let calls = EdgeKind::Calls.as_str();
    let possible = EdgeKind::PossibleCalls.as_str();
    let rule = NodeDetailKey::RULE;
    let direct_cte = format!(
        "direct AS (SELECT DISTINCT e.src_hash FROM edges e JOIN scope_nodes s ON s.hash=e.dst_hash WHERE e.kind='{governs}')"
    );
    let neighbors_cte = format!(
        "neighbors(hash) AS (SELECT e.src_hash FROM edges e JOIN scope_nodes s ON s.hash=e.dst_hash WHERE e.kind IN('{calls}','{possible}') UNION SELECT e.dst_hash FROM edges e JOIN scope_nodes s ON s.hash=e.src_hash WHERE e.kind IN('{calls}','{possible}'))"
    );
    let direct_excl = if exclude_direct_from_transitive {
        " AND NOT EXISTS(SELECT 1 FROM direct d WHERE d.src_hash=e.src_hash)"
    } else {
        ""
    };
    let direct_cap = direct_limit.map_or_else(String::new, |n| format!(" LIMIT {n}"));
    let direct_fetch = direct_limit.unwrap_or(50_000);
    let direct_total = lattice.query_count_str(
        &format!("{scope_cte}, {direct_cte} SELECT count(*) FROM direct"),
        &[&param],
    )?;
    let direct_rows = lattice.query_rows_str(
        &format!("{scope_cte}, {direct_cte} SELECT n.name AS id,json_extract(n.details,'$.{rule}') AS rule,p.path,n.line FROM direct d JOIN nodes n ON n.node_hash=d.src_hash JOIN path_dictionary p ON p.path_id=n.path_id ORDER BY n.name,p.path,n.line{direct_cap}"),
        &[&param],
        direct_fetch,
    )?;
    let direct: Vec<GoverningInvariantItemView> = direct_rows
        .iter()
        .map(|r| GoverningInvariantItemView {
            id: r["id"].as_str().unwrap_or_default().to_owned(),
            rule: r.get("rule").and_then(Value::as_str).map(str::to_owned),
            source: InvariantSourceView {
                path: r["path"].as_str().unwrap_or_default().to_owned(),
                line: r["line"].as_i64().unwrap_or(0),
            },
        })
        .collect();
    let trans_total = lattice.query_count_str(
        &format!("{scope_cte}, {neighbors_cte}, {direct_cte}, transitive AS (SELECT DISTINCT e.src_hash FROM edges e JOIN neighbors g ON g.hash=e.dst_hash WHERE e.kind='{governs}'{direct_excl}) SELECT count(*) FROM transitive"),
        &[&param],
    )?;
    let trans_rows = lattice.query_rows_str(
        &format!("{scope_cte}, {neighbors_cte}, {direct_cte} SELECT DISTINCT n.name AS id,json_extract(n.details,'$.{rule}') AS rule,p.path,n.line FROM edges e JOIN neighbors g ON g.hash=e.dst_hash JOIN nodes n ON n.node_hash=e.src_hash JOIN path_dictionary p ON p.path_id=n.path_id WHERE e.kind='{governs}'{direct_excl} ORDER BY n.name,p.path,n.line LIMIT {TRANSITIVE_LIMIT}"),
        &[&param],
        TRANSITIVE_LIMIT,
    )?;
    let transitive_ids: Vec<String> = trans_rows
        .iter()
        .map(|r| r["id"].as_str().unwrap_or_default().to_owned())
        .collect();
    let omitted_sources: Vec<OmittedInvariantSourceView> = trans_rows
        .iter()
        .map(|r| OmittedInvariantSourceView {
            id: r["id"].as_str().unwrap_or_default().to_owned(),
            source: InvariantSourceView {
                path: r["path"].as_str().unwrap_or_default().to_owned(),
                line: r["line"].as_i64().unwrap_or(0),
            },
            rule: r
                .get("rule")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        })
        .collect();
    Ok(GoverningInvariantsView {
        omitted_direct: direct_total.saturating_sub(direct.len()) as u64,
        direct,
        omitted_transitive: trans_total.saturating_sub(trans_rows.len()) as u64,
        transitive_ids,
        omitted_sources,
    })
}

fn range_has_indexed_symbol(
    conn: &Connection,
    path: &str,
    start: usize,
    end: usize,
) -> Result<bool> {
    let found: i64 = conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path=?1 AND n.kind NOT IN('{module}','file') AND n.line<=?3 AND n.end_line>=?2)",
            module = NodeKind::Module.as_str(),
        ),
        rusqlite::params![path, i64::try_from(start)?, i64::try_from(end)?],
        |row| row.get(0),
    )?;
    Ok(found != 0)
}

fn node_locations(
    conn: &Connection,
    hashes: &[i64],
) -> Result<HashMap<i64, (String, String, i64)>> {
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }
    let mut map = HashMap::with_capacity(hashes.len());
    for chunk in hashes.chunks(SQL_IN_CHUNK_SIZE) {
        if chunk.is_empty() {
            continue;
        }
        let placeholders = std::iter::repeat_n("?", chunk.len())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT n.node_hash, n.id, p.path, n.line \
             FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id \
             WHERE n.node_hash IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
        while let Some(row) = rows.next()? {
            map.insert(row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?));
        }
    }
    Ok(map)
}

fn node_hashes_in_scope(conn: &Connection, path: &str, limit: usize) -> Result<HashSet<i64>> {
    let (prefix, end) = path_bounds(path);
    let mut statement = conn.prepare(
        "SELECT n.node_hash FROM path_dictionary p JOIN nodes n ON n.path_id=p.path_id \
         WHERE p.path=?1 OR (p.path>=?2 AND p.path<?3) LIMIT ?4",
    )?;
    let rows = statement
        .query_map(
            rusqlite::params![path, prefix, end, i64::try_from(limit.saturating_add(1))?],
            |r| r.get::<_, i64>(0),
        )?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    if rows.len() > limit {
        bail!("cycle scope exceeds node budget");
    }
    Ok(rows)
}

fn runtime_import_edges(conn: &Connection, limit: usize) -> Result<HashSet<(i64, i64)>> {
    let sql = format!(
        "SELECT DISTINCT o.src_hash, o.dst_hash
         FROM edge_occurrences o
         JOIN nodes src_n ON src_n.node_hash = o.src_hash
         JOIN coverage_evidence c ON c.evidence_id = o.confidence_id
         WHERE o.kind = 'imports'
           AND src_n.kind NOT IN ('function', 'method')
           AND c.evidence <> '{type_only}'
         LIMIT ?1",
        type_only = EdgeConfidence::Inferred
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map([i64::try_from(limit.saturating_add(1))?], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
    })?;
    let mut output = HashSet::new();
    for (count, row) in rows.enumerate() {
        if count == limit {
            bail!("runtime import analysis exceeds {limit} edge budget");
        }
        output.insert(row?);
    }
    Ok(output)
}

fn cycle_edges(conn: &Connection, kinds_sql: &str, limit: usize) -> Result<Vec<CycleEdgeRow>> {
    let sql = format!(
        "SELECT e.src_hash, e.dst_hash, e.kind, src_n.details, dst_n.details
         FROM edges e
         JOIN nodes src_n ON src_n.node_hash = e.src_hash
         JOIN nodes dst_n ON dst_n.node_hash = e.dst_hash
         JOIN path_dictionary src_p ON src_p.path_id = src_n.path_id
         JOIN path_dictionary dst_p ON dst_p.path_id = dst_n.path_id
         LEFT JOIN files src_f ON src_f.path = src_p.path
         LEFT JOIN files dst_f ON dst_f.path = dst_p.path
         WHERE e.kind IN {kinds_sql}
           AND src_n.is_test = 0 AND dst_n.is_test = 0
           AND src_n.generated = 0 AND dst_n.generated = 0
           AND COALESCE(src_f.is_test, 0) = 0 AND COALESCE(dst_f.is_test, 0) = 0
           AND COALESCE(src_f.file_role, '') <> '{archive}' AND COALESCE(dst_f.file_role, '') <> '{archive}'
         LIMIT ?1",
        archive = FileRole::Archive
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map([i64::try_from(limit.saturating_add(1))?], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for (count, row) in rows.enumerate() {
        if count == limit {
            bail!("cycle analysis exceeds {limit} edge budget");
        }
        out.push(row?);
    }
    Ok(out)
}

fn load_liveness_nodes(conn: &Connection) -> Result<Vec<RawLivenessNode>> {
    let mut stmt = conn.prepare(
        "SELECT n.node_hash, n.id, n.kind, n.name, n.qualname, p.path, n.line, n.end_line,
                (n.is_test != 0 OR COALESCE(f.is_test, 0) != 0), n.generated != 0, n.language, n.details
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         LEFT JOIN files f ON f.path = p.path",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(RawLivenessNode {
            hash: row.get(0)?,
            id: row.get(1)?,
            kind: row.get(2)?,
            name: row.get(3)?,
            qualname: row.get(4)?,
            path: row.get(5)?,
            line: row.get(6)?,
            end_line: row.get(7)?,
            base_test: row.get(8)?,
            generated: row.get(9)?,
            language: row.get(10)?,
            details_raw: row.get(11)?,
        })
    })?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn load_liveness_edges(conn: &Connection) -> Result<Vec<LivenessEdgeRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT e.src_hash, e.kind, e.dst_hash, c.evidence, e.occurrence_count
         FROM edges e
         JOIN coverage_evidence c ON c.evidence_id = e.confidence_id
         WHERE e.kind IN ('{calls}', '{refs}', '{possible}', '{impls}', '{inherits}', '{bases}', '{extends}', '{overrides}', '{contains}', '{handles}', '{ref_doc}', '{docs}', '{gov}', '{decorates}')",
        calls = EdgeKind::Calls.as_str(),
        refs = EdgeKind::References.as_str(),
        possible = EdgeKind::PossibleCalls.as_str(),
        impls = EdgeKind::Implements.as_str(),
        inherits = EdgeKind::Inherits.as_str(),
        bases = EdgeKind::Bases.as_str(),
        extends = EdgeKind::Extends.as_str(),
        overrides = EdgeKind::Overrides.as_str(),
        contains = EdgeKind::Contains.as_str(),
        handles = EdgeKind::Handles.as_str(),
        ref_doc = EdgeKind::ReferencesDoc.as_str(),
        docs = EdgeKind::Documents.as_str(),
        gov = EdgeKind::Governs.as_str(),
        decorates = EdgeKind::Decorates.as_str(),
    ))?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
        ))
    })?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn coverage_rows(
    conn: &Connection,
    include_external: bool,
    production_only: bool,
) -> Result<Vec<(String, i64, String)>> {
    let status_clause = if include_external {
        format!(
            "c.status IN ('{}', '{}')",
            CoverageStatus::External.as_str(),
            CoverageStatus::Unresolved.as_str()
        )
    } else {
        format!("c.status = '{}'", CoverageStatus::Unresolved.as_str())
    };
    let prod_clause = if production_only {
        " AND COALESCE(f.is_test, 0) = 0"
    } else {
        ""
    };
    let join_files = if production_only {
        " LEFT JOIN files f ON f.path = p.path"
    } else {
        ""
    };
    let sql = format!(
        "SELECT p.path, c.line, x.expression
         FROM resolution_coverage c
         JOIN path_dictionary p ON p.path_id = c.path_id
         JOIN coverage_expressions x ON x.expression_id = c.expression_id
         {join_files}
         WHERE {status_clause}{prod_clause}"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn unresolved_coverage_count(
    conn: &Connection,
    path: &str,
    start_line: i64,
    end_line: i64,
) -> Result<usize> {
    Ok(conn.query_row(
        "SELECT count(*) FROM resolution_coverage WHERE status IN('unresolved','ambiguous') AND path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) AND line BETWEEN ?2 AND ?3",
        rusqlite::params![path, start_line, end_line],
        |r| r.get(0),
    )?)
}

fn verified_covered_hashes(conn: &Connection) -> Result<HashSet<i64>> {
    let cte = verified_calls_covered_cte();
    let mut stmt = conn.prepare(&format!("{cte} SELECT node_hash FROM covered"))?;
    let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
    rows.collect::<rusqlite::Result<HashSet<_>>>()
        .map_err(Into::into)
}

fn covering_tests_for_paths(
    conn: &Connection,
    paths: &[String],
    max_per_path: usize,
) -> Result<BTreeMap<String, Vec<String>>> {
    if paths.is_empty() || max_per_path == 0 {
        return Ok(BTreeMap::new());
    }
    let paths_json = serde_json::to_string(paths)?;
    let (calls, test_case) = (EdgeKind::Calls.as_str(), TestRole::TestCase.as_str());
    let mut stmt = conn.prepare(&format!(
        "WITH RECURSIVE inbound(target_path, hash) AS ( \
            SELECT pd.path, e.src_hash FROM json_each(?1) j \
            JOIN path_dictionary pd ON pd.path = j.value \
            JOIN nodes n ON n.path_id = pd.path_id \
            JOIN edges e ON e.dst_hash = n.node_hash AND e.kind = '{calls}' \
            UNION \
            SELECT w.target_path, e.src_hash FROM inbound w \
            JOIN edges e ON e.dst_hash = w.hash AND e.kind = '{calls}' \
         ) \
         SELECT DISTINCT w.target_path, tp.path || ':' || tc.name FROM inbound w \
         JOIN nodes tc ON tc.node_hash = w.hash JOIN path_dictionary tp ON tp.path_id = tc.path_id \
         WHERE tc.is_test = 1 AND json_extract(tc.details, '$.test_role') = '{test_case}' \
         ORDER BY 1, 2"
    ))?;
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut rows = stmt.query([paths_json])?;
    while let Some(row) = rows.next()? {
        let target: String = row.get(0)?;
        let test_id: String = row.get(1)?;
        let list = out.entry(target).or_default();
        if list.len() < max_per_path {
            list.push(test_id);
        }
    }
    Ok(out)
}

fn planned_doc_sections(conn: &Connection) -> Result<Vec<(i64, String)>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT n.node_hash, d.referenced_symbols FROM doc_sections d JOIN nodes n ON n.id = d.doc_id WHERE json_extract(n.details, '$.status') = 'planned' AND {}",
        crate::store::schema::not_archived_sql("d.path")
    ))?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn indexed_duplicate_files(
    conn: &Connection,
    scope: &str,
    include_tests: bool,
) -> Result<Vec<(String, u64, String, String)>> {
    let (lower, upper) = path_bounds(scope);
    let mut stmt = conn.prepare(
        "SELECT f.digest, f.size, f.path, f.file_role
         FROM files f
         WHERE f.status = 'indexed'
           AND (?1 = '' OR f.path = ?1 OR (f.path >= ?2 AND f.path < ?3))
           AND (?4 = 1 OR f.is_test = 0)
           AND f.digest IN (
               SELECT digest FROM files
               WHERE status = 'indexed'
                 AND (?1 = '' OR path = ?1 OR (path >= ?2 AND path < ?3))
                 AND (?4 = 1 OR is_test = 0)
               GROUP BY digest HAVING count(*) > 1
           )
         ORDER BY f.size DESC, f.digest, f.path",
    )?;
    let rows = stmt.query_map(
        rusqlite::params![scope, lower, upper, i64::from(include_tests)],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn duplicate_candidates(
    conn: &Connection,
    include_tests: bool,
) -> Result<Vec<RawDuplicateCandidate>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT n.id, n.name, n.qualname, n.kind, n.line, n.end_line, p.path,
                COALESCE(json_extract(n.details, '$.signature'), ''),
                (SELECT COUNT(DISTINCT e.src_hash) FROM edges e WHERE e.dst_hash = n.node_hash AND e.kind = '{calls}') AS inbound_callers,
                COALESCE(
                    json_extract(n.details, '$.{impl_trait}.text'),
                    (SELECT json_extract(owner.details, '$.{impl_trait}.text')
                     FROM edges e_own
                     JOIN nodes owner ON owner.node_hash = e_own.src_hash
                     WHERE e_own.dst_hash = n.node_hash
                       AND e_own.kind = '{contains}'
                       AND owner.kind = '{impl_kind}'
                     LIMIT 1)
                ) AS resolved_impl_trait,
                json_extract(n.details, '$.{is_public}'),
                json_extract(n.details, '$.{restricted}'),
                json_extract(n.details, '$.{is_async}')
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         LEFT JOIN files f ON f.path = p.path
         WHERE n.kind IN ('{function}', '{method}')
           AND (?1 = 1 OR (n.is_test = 0 AND n.generated = 0 AND COALESCE(f.is_test, 0) = 0))
         ORDER BY p.path, n.line",
        impl_trait = NodeDetailKey::IMPL_TRAIT,
        is_public = NodeDetailKey::IS_PUBLIC,
        restricted = NodeDetailKey::RESTRICTED_VISIBILITY,
        is_async = NodeDetailKey::ASYNC,
        calls = EdgeKind::Calls.as_str(),
        contains = EdgeKind::Contains.as_str(),
        impl_kind = NodeKind::Impl.as_str(),
        function = NodeKind::Function.as_str(),
        method = NodeKind::Method.as_str(),
    ))?;
    let rows = stmt.query_map([i64::from(include_tests)], |row| {
        Ok(RawDuplicateCandidate {
            id: row.get(0)?,
            name: row.get(1)?,
            qualname: row.get(2)?,
            kind: row.get(3)?,
            line: crate::models::sql_usize(row.get::<_, i64>(4)?, 0),
            end_line: crate::models::sql_usize(row.get::<_, i64>(5)?, 0),
            path: row.get(6)?,
            signature: row.get(7)?,
            inbound_callers: crate::models::sql_usize(row.get::<_, i64>(8)?, 0),
            impl_trait: row.get(9)?,
            is_public: row.get(10)?,
            restricted_visibility: row.get(11)?,
            is_async: row.get(12)?,
        })
    })?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn shadowed_stdlib_paths(conn: &Connection) -> Result<Vec<ShadowedStdlibRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT DISTINCT rc.path_id, NULL, NULL
         FROM resolution_coverage rc
         JOIN coverage_expressions ce ON ce.expression_id = rc.expression_id
         WHERE ce.expression = '{macro_gap}'
         UNION
         SELECT DISTINCT e.path_id, NULL, NULL
         FROM edges e
         JOIN nodes s ON s.node_hash = e.src_hash
         JOIN nodes d ON d.node_hash = e.dst_hash
         WHERE e.kind = '{calls}'
           AND s.kind IN ('{module}', '{module_decl}')
           AND d.kind = '{macro_kind}'
         UNION
         SELECT DISTINCT d.owner_id, NULL, NULL
         FROM dependencies d
         WHERE d.kind = '{imports}'
           AND (d.symbol = '*' OR d.symbol LIKE '%::*' OR d.symbol LIKE '%.*')
         UNION
         SELECT n.path_id, n.name, o.language
         FROM nodes n
         JOIN nodes o ON o.path_id = n.path_id AND o.kind = '{impl_kind}'
         WHERE n.kind IN ('{module}', '{module_decl}', 'import')
         UNION
         SELECT d.owner_id, d.symbol, o.language
         FROM dependencies d
         JOIN nodes o ON o.path_id = d.owner_id AND o.kind = '{impl_kind}'
         WHERE d.kind = '{imports}'",
        macro_gap = MACRO_EXPANSION_NOT_ANALYZED_MARKER,
        calls = EdgeKind::Calls.as_str(),
        module = NodeKind::Module.as_str(),
        module_decl = NodeKind::ModuleDeclaration.as_str(),
        macro_kind = NodeKind::Macro.as_str(),
        imports = EdgeKind::Imports.as_str(),
        impl_kind = NodeKind::Impl.as_str(),
    ))?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn standard_mapper_candidates(conn: &Connection) -> Result<Vec<RawMapperCandidate>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT m.id,
                owner.path_id,
                json_extract(owner.details, '$.{impl_trait}.expr.segments'),
                COALESCE(rc.status, ''),
                COALESCE(ce.expression, ''),
                COALESCE(ev.evidence, ''),
                COALESCE(rc.reason_id, 0),
                owner.language,
                m.name
         FROM nodes m
         JOIN edges e_own ON e_own.dst_hash = m.node_hash AND e_own.kind = '{contains}'
         JOIN nodes owner ON owner.node_hash = e_own.src_hash AND owner.kind = '{impl_kind}'
         LEFT JOIN resolution_coverage rc
           ON rc.path_id = owner.path_id
          AND rc.line = owner.line
         LEFT JOIN coverage_expressions ce ON ce.expression_id = rc.expression_id
         LEFT JOIN coverage_evidence ev ON ev.evidence_id = rc.evidence_id
         WHERE m.kind = '{method}'
           AND json_extract(owner.details, '$.{impl_trait}.text') IS NOT NULL
           AND NOT EXISTS (
               SELECT 1
               FROM edges e_impl
               WHERE e_impl.kind = '{implements}'
                 AND (e_impl.src_hash = m.node_hash OR e_impl.src_hash = owner.node_hash)
           )",
        impl_trait = NodeDetailKey::IMPL_TRAIT,
        contains = EdgeKind::Contains.as_str(),
        impl_kind = NodeKind::Impl.as_str(),
        method = NodeKind::Method.as_str(),
        implements = EdgeKind::Implements.as_str(),
    ))?;
    let rows = stmt.query_map([], |row| {
        Ok(RawMapperCandidate {
            id: row.get(0)?,
            owner_path_id: row.get(1)?,
            impl_trait_segments: row.get(2)?,
            coverage_status: row.get(3)?,
            expression: row.get(4)?,
            evidence: row.get(5)?,
            reason: UnresolvedReason::from_id(row.get::<_, i64>(6)?),
            language: row.get(7)?,
            name: row.get(8)?,
        })
    })?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn statement_skeleton_blobs(conn: &Connection, paths: &[&str]) -> Result<Vec<(String, Vec<u8>)>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let paths_json = serde_json::to_string(paths)?;
    let mut stmt = match conn.prepare(
        "SELECT path, skeleton_blob FROM statement_skeletons WHERE path IN (SELECT value FROM json_each(?1))",
    ) {
        Ok(stmt) => stmt,
        Err(rusqlite::Error::SqliteFailure(_, Some(msg)))
            if msg.contains("no such table: statement_skeletons") =>
        {
            return Ok(Vec::new());
        }
        Err(err) => return Err(err.into()),
    };
    let rows = stmt.query_map([&paths_json], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn local_fact_blobs(conn: &Connection, paths: Option<&[&str]>) -> Result<Vec<(String, Vec<u8>)>> {
    let Some(paths) = paths else {
        let mut stmt = conn.prepare("SELECT path, facts_blob FROM local_facts")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        return rows.collect::<rusqlite::Result<_>>().map_err(Into::into);
    };
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let paths_json = serde_json::to_string(paths)?;
    let mut stmt = conn.prepare(
        "SELECT path, facts_blob FROM local_facts WHERE path IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = stmt.query_map([&paths_json], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn local_fact_blobs_for_expressions(
    conn: &Connection,
    exprs: &[&str],
) -> Result<Vec<(String, Vec<u8>)>> {
    if exprs.is_empty() {
        return Ok(Vec::new());
    }
    let exprs_json = serde_json::to_string(exprs)?;
    let mut stmt = conn.prepare(
        "SELECT path, facts_blob FROM local_facts WHERE path IN (
           SELECT p.path FROM resolution_coverage c
           JOIN path_dictionary p ON p.path_id = c.path_id
           JOIN coverage_expressions x ON x.expression_id = c.expression_id
           WHERE x.expression IN (SELECT value FROM json_each(?1)))",
    )?;
    let rows = stmt.query_map([&exprs_json], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn unresolved_relative_deps(
    conn: &Connection,
    scope: &str,
    rooted_globs: &[&str],
) -> Result<Vec<super::super::view::RawUnresolvedDep>> {
    if rooted_globs.is_empty() {
        return Ok(Vec::new());
    }
    let (lower, upper) = path_bounds(scope);
    let rooted = rooted_globs
        .iter()
        .map(|glob| format!("ce.expression GLOB '{glob}'"))
        .collect::<Vec<_>>()
        .join(" OR ");
    let mut stmt = conn.prepare(&format!(
        "SELECT DISTINCT p.path, ce.expression, 'unresolved', rc.status, rc.line
         FROM resolution_coverage rc
         JOIN coverage_expressions ce ON ce.expression_id = rc.expression_id
         JOIN path_dictionary p ON p.path_id = rc.path_id
         WHERE rc.status = '{unresolved}'
           AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))
           AND ({rooted})
           AND ce.expression NOT GLOB '*(*'
           AND ce.expression NOT GLOB '*.*'",
        unresolved = CoverageStatus::Unresolved.as_str(),
    ))?;
    let rows = stmt.query_map(rusqlite::params![scope, lower, upper], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
        ))
    })?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn file_domain_paths(conn: &Connection, scope: &str) -> Result<Vec<String>> {
    let (prefix, end) = path_bounds(scope);
    let mut stmt = conn.prepare(
        "SELECT DISTINCT p.path FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id \
         WHERE (?1='' OR p.path=?1 OR (p.path>=?2 AND p.path<?3)) AND n.is_test=0 AND n.generated=0 \
         AND n.kind NOT IN('document','invariant') ORDER BY p.path",
    )?;
    let rows = stmt.query_map(rusqlite::params![scope, prefix, end], |r| r.get(0))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

fn file_domain_nodes(conn: &Connection, paths_json: &str) -> Result<Vec<RawNodeSummary>> {
    let mut stmt = conn.prepare(
        "SELECT n.node_hash,n.id,n.kind,n.name,n.qualname,p.path,n.line,n.end_line,n.language,n.details,\
         json_extract(n.details,'$.entrypoint'),json_extract(n.details,'$.cognitive_complexity') \
         FROM json_each(?1) req JOIN path_dictionary p ON p.path=req.value \
         JOIN nodes n ON n.path_id=p.path_id WHERE n.is_test=0 AND n.generated=0 \
         AND n.kind NOT IN('document','invariant') ORDER BY p.path,n.line,n.id",
    )?;
    let rows = stmt.query_map([paths_json], |r| {
        Ok(RawNodeSummary {
            hash: r.get(0)?,
            id: r.get(1)?,
            kind: r.get(2)?,
            name: r.get(3)?,
            qualname: r.get(4)?,
            path: r.get(5)?,
            line: r.get(6)?,
            end_line: r.get(7)?,
            language: r.get(8)?,
            details_raw: r.get(9)?,
            entrypoint: r.get(10)?,
            cognitive_complexity: r.get(11)?,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

fn file_domain_edges(conn: &Connection, paths_json: &str) -> Result<Vec<(i64, i64, String)>> {
    let mut stmt = conn.prepare(
        "SELECT e.src_hash,e.dst_hash,e.kind FROM json_each(?1) req \
         JOIN path_dictionary p ON p.path=req.value JOIN nodes s ON s.path_id=p.path_id \
         JOIN edges e ON e.src_hash=s.node_hash JOIN nodes d ON d.node_hash=e.dst_hash AND d.path_id=s.path_id \
         ORDER BY e.src_hash,e.dst_hash,e.kind",
    )?;
    let rows = stmt.query_map([paths_json], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

impl LatticeView for super::types::SqliteLattice<'_> {
    fn generation(&self, options: &acdd_core::response::QueryOptions) -> Result<String> {
        crate::store::paging::generation(self.0, options)
    }
    fn with_budget(
        &self,
        fallback: acdd_core::contracts::limits::QueryBudgetClass,
        f: &mut super::super::view::BudgetScope<'_>,
    ) -> Result<()> {
        let budget = crate::store::paging::QueryBudget::inherit_or(self.0, fallback);
        f(&|| budget.check()).map_err(|err| budget.classify_err(err))
    }
    fn scope_is_test(&self, scope: &str) -> Result<bool> {
        Ok(crate::store::test_scope::FileRoles::load(self.0)?.scope_is_test(scope))
    }
    fn resolve_scope(&self, target: &str) -> Result<String> {
        super::super::view::resolve_scope_with(target, |cleaned, prefix, end| {
            Ok(self.0.query_row(
                "SELECT EXISTS(SELECT 1 FROM files WHERE status='indexed' AND (path=?1 OR (path>=?2 AND path<?3)))",
                rusqlite::params![cleaned, prefix, end],
                |r| r.get(0),
            )?)
        })
    }
    fn indexed_file_digest(&self, path: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .0
            .query_row(
                "SELECT digest FROM files WHERE path=?1 AND status='indexed'",
                [path],
                |row| row.get(0),
            )
            .optional()?)
    }
    fn range_has_indexed_symbol(&self, path: &str, start: usize, end: usize) -> Result<bool> {
        range_has_indexed_symbol(self.0, path, start, end)
    }
    fn node_locations(&self, hashes: &[i64]) -> Result<HashMap<i64, (String, String, i64)>> {
        node_locations(self.0, hashes)
    }
    fn node_hashes_in_scope(&self, path: &str, limit: usize) -> Result<HashSet<i64>> {
        node_hashes_in_scope(self.0, path, limit)
    }
    fn runtime_import_edges(&self, limit: usize) -> Result<HashSet<(i64, i64)>> {
        runtime_import_edges(self.0, limit)
    }
    fn cycle_edges(&self, kinds_sql: &str, limit: usize) -> Result<Vec<CycleEdgeRow>> {
        cycle_edges(self.0, kinds_sql, limit)
    }
    fn load_liveness_nodes(&self) -> Result<Vec<RawLivenessNode>> {
        load_liveness_nodes(self.0)
    }
    fn load_liveness_edges(&self) -> Result<Vec<LivenessEdgeRow>> {
        load_liveness_edges(self.0)
    }
    fn coverage_rows(
        &self,
        include_external: bool,
        production_only: bool,
    ) -> Result<Vec<(String, i64, String)>> {
        coverage_rows(self.0, include_external, production_only)
    }
    fn unresolved_coverage_count(
        &self,
        path: &str,
        start_line: i64,
        end_line: i64,
    ) -> Result<usize> {
        unresolved_coverage_count(self.0, path, start_line, end_line)
    }
    fn verified_covered_hashes(&self) -> Result<HashSet<i64>> {
        verified_covered_hashes(self.0)
    }
    fn covering_tests_for_paths(
        &self,
        paths: &[String],
        max_per_path: usize,
    ) -> Result<BTreeMap<String, Vec<String>>> {
        covering_tests_for_paths(self.0, paths, max_per_path)
    }
    fn planned_doc_sections(&self) -> Result<Vec<(i64, String)>> {
        planned_doc_sections(self.0)
    }
    fn indexed_duplicate_files(
        &self,
        scope: &str,
        include_tests: bool,
    ) -> Result<Vec<(String, u64, String, String)>> {
        indexed_duplicate_files(self.0, scope, include_tests)
    }
    fn duplicate_candidates(&self, include_tests: bool) -> Result<Vec<RawDuplicateCandidate>> {
        duplicate_candidates(self.0, include_tests)
    }
    fn shadowed_stdlib_paths(&self) -> Result<Vec<ShadowedStdlibRow>> {
        shadowed_stdlib_paths(self.0)
    }
    fn standard_mapper_candidates(&self) -> Result<Vec<RawMapperCandidate>> {
        standard_mapper_candidates(self.0)
    }
    fn statement_skeleton_blobs(&self, paths: &[&str]) -> Result<Vec<(String, Vec<u8>)>> {
        statement_skeleton_blobs(self.0, paths)
    }
    fn local_fact_blobs(&self, paths: Option<&[&str]>) -> Result<Vec<(String, Vec<u8>)>> {
        local_fact_blobs(self.0, paths)
    }
    fn local_fact_blobs_for_expressions(&self, exprs: &[&str]) -> Result<Vec<(String, Vec<u8>)>> {
        local_fact_blobs_for_expressions(self.0, exprs)
    }
    fn unresolved_relative_deps(
        &self,
        scope: &str,
        rooted_globs: &[&str],
    ) -> Result<Vec<super::super::view::RawUnresolvedDep>> {
        unresolved_relative_deps(self.0, scope, rooted_globs)
    }
    fn file_domain_paths(&self, scope: &str) -> Result<Vec<String>> {
        file_domain_paths(self.0, scope)
    }
    fn file_domain_nodes(&self, paths_json: &str) -> Result<Vec<RawNodeSummary>> {
        file_domain_nodes(self.0, paths_json)
    }
    fn file_domain_edges(&self, paths_json: &str) -> Result<Vec<(i64, i64, String)>> {
        file_domain_edges(self.0, paths_json)
    }
    fn metadata_optional(
        &self,
        key: crate::store::commitments::MetadataKey,
    ) -> Result<Option<String>> {
        crate::store::commitments::read_metadata_optional(self.0, key)
    }
    fn file_roles(&self) -> Result<crate::store::test_scope::FileRoles> {
        crate::store::test_scope::FileRoles::load(self.0)
    }
    fn test_line_spans(&self) -> Result<acdd_core::file_roles::TestLineSpans> {
        let mut spans = acdd_core::file_roles::TestLineSpans::new();
        let mut stmt = self.0.prepare(
            "SELECT p.path, n.line, n.end_line, n.is_test, n.details
             FROM nodes n
             JOIN path_dictionary p ON p.path_id = n.path_id
             WHERE n.is_test != 0 OR n.details LIKE '%cfg(%test%'",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let path: String = row.get(0)?;
            let flags =
                crate::models::details::NodeDetailFlags::from_json(&row.get::<_, String>(4)?);
            let (line, end_line) = (row.get::<_, i64>(1)?, row.get::<_, i64>(2)?);
            if let Some(span) = crate::store::test_scope::test_span(
                row.get::<_, i64>(3)? != 0,
                &flags,
                crate::models::sql_usize(line, 0),
                crate::models::sql_usize(end_line, 0),
            ) {
                spans.entry(path).or_default().push(span);
            }
        }
        Ok(spans)
    }
    fn select_detail_with_path(
        &self,
        selector: &str,
        path: Option<&str>,
        detail: acdd_core::response::Detail,
    ) -> Result<acdd_core::ports::code_client::common::CodeNodeRefView> {
        crate::store::reader::select_detail_with_path(self.0, selector, path, detail)
    }
    fn directory_path(&self, selector: &str) -> Result<Option<String>> {
        crate::store::reader::directory_path(self.0, selector)
    }
    fn indexed_path_suggestions(&self, selector: &str) -> Result<Vec<String>> {
        crate::store::reader::indexed_path_suggestions(self.0, selector)
    }
    fn query_page_str(
        &self,
        sql: &str,
        params: &[&str],
        options: &acdd_core::response::QueryOptions,
    ) -> Result<serde_json::Value> {
        let refs: Vec<&dyn rusqlite::ToSql> =
            params.iter().map(|p| p as &dyn rusqlite::ToSql).collect();
        crate::store::paging::query(self.0, sql, &refs, options)
    }
    fn path_is_indexed(&self, path: &str) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM path_dictionary WHERE path=?1)",
            [path],
            |r| r.get(0),
        )?)
    }
    fn query_count_str(&self, sql: &str, params: &[&str]) -> Result<usize> {
        let refs: Vec<&dyn rusqlite::ToSql> =
            params.iter().map(|p| p as &dyn rusqlite::ToSql).collect();
        crate::store::paging::count(self.0, sql, &refs)
    }
    fn query_rows_str(
        &self,
        sql: &str,
        params: &[&str],
        limit: usize,
    ) -> Result<Vec<serde_json::Value>> {
        let refs: Vec<&dyn rusqlite::ToSql> =
            params.iter().map(|p| p as &dyn rusqlite::ToSql).collect();
        crate::store::reader::sql::rows(self.0, sql, &refs, limit)
    }
    fn disallowed_path_ids(
        &self,
        exposure: &crate::store::source::PathExposureFilter,
    ) -> Result<Vec<i64>> {
        exposure.disallowed_path_ids(self.0)
    }
    fn search_symbols(
        &self,
        query: &str,
        opts: &crate::store::symbols::SearchOptions<'_>,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::to_value(
            crate::store::symbols::search_with_options(self.0, query, opts)?,
        )?)
    }
    fn query_opaque_page(
        &self,
        sql: &str,
        options: &acdd_core::response::QueryOptions,
    ) -> Result<serde_json::Value> {
        crate::store::paging::query_opaque(self.0, sql, &[], options)
    }
    fn unwired_paged(
        &self,
        options: &acdd_core::response::QueryOptions,
    ) -> Result<(serde_json::Value, usize)> {
        let candidates = format!(
            "n.kind IN('{function}','{method}') AND NOT EXISTS(SELECT 1 FROM edges e WHERE e.dst_hash=n.node_hash AND e.kind='{calls}')",
            function = NodeKind::Function.as_str(),
            method = NodeKind::Method.as_str(),
            calls = EdgeKind::Calls.as_str(),
        );
        let entrypoint_key = NodeDetailKey::ENTRYPOINT;
        let excluded = crate::store::paging::count(
            self.0,
            &format!(
                "SELECT count(*) FROM nodes n WHERE {candidates} AND json_extract(n.details,'$.{entrypoint_key}') IS NOT NULL"
            ),
            &[],
        )?;
        let nodes = crate::store::paging::query(
            self.0,
            &format!(
                "SELECT {} FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE {candidates} AND json_extract(n.details,'$.{entrypoint_key}') IS NULL ORDER BY p.path,n.line,n.id",
                crate::store::reader::projection::nodes_with_path("n", options.detail, "p.path")
            ),
            &[],
            options,
        )?;
        Ok((nodes, excluded))
    }
}
