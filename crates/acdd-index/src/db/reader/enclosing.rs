use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use std::collections::BTreeMap;

/// Innermost indexed symbol enclosing a requested source line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnclosingSymbol {
    pub id: String,
    pub name: String,
    pub qualname: String,
    pub kind: String,
    pub selector: String,
    pub line: u64,
    pub end_line: u64,
    pub is_test: bool,
}

/// Selects the innermost enclosing symbol covering `(start, end_raw)`, falling back to `start`.
pub fn find_enclosing_range(
    symbols: &[EnclosingSymbol],
    start: u64,
    end_raw: u64,
) -> Option<&EnclosingSymbol> {
    let end = end_raw.max(start);
    symbols
        .iter()
        .find(|s| s.line <= start && s.end_line >= end)
        .or_else(|| {
            symbols
                .iter()
                .find(|s| s.line <= start && start <= s.end_line)
        })
}

/// Resolves all enclosing symbol spans for multiple paths in one SQLite query,
/// preserving canonical path normalization, unique-suffix-only resolution, and empty entries.
pub fn batch_enclosing_for_paths(
    conn: &Connection,
    paths: &[&str],
) -> Result<BTreeMap<String, Vec<EnclosingSymbol>>> {
    let mut out: BTreeMap<String, Vec<EnclosingSymbol>> = BTreeMap::new();
    let mut norm_to_raw: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for &raw in paths {
        out.entry(raw.to_owned()).or_default();
        if let Some(norm) = acdd_core::path_policy::normalize_rel_path(raw) {
            norm_to_raw.entry(norm).or_default().push(raw.to_owned());
        }
    }
    if norm_to_raw.is_empty() {
        return Ok(out);
    }
    let norms: Vec<&str> = norm_to_raw.keys().map(String::as_str).collect();
    let paths_json = serde_json::to_string(&norms)?;
    let mut stmt = conn.prepare_cached(
        "WITH target_paths(req_path) AS (SELECT value FROM json_each(?1)), \
         suffix_matches(req_path, path_id) AS ( \
           SELECT tp.req_path, p.path_id FROM target_paths tp \
           JOIN path_dictionary p ON substr(p.path, -length(tp.req_path) - 1) = '/' || tp.req_path \
           WHERE NOT EXISTS (SELECT 1 FROM path_dictionary e WHERE e.path = tp.req_path) \
         ), \
         matched_paths(req_path, path_id) AS ( \
           SELECT tp.req_path, p.path_id FROM target_paths tp \
           JOIN path_dictionary p ON p.path = tp.req_path \
           UNION ALL \
           SELECT req_path, min(path_id) FROM suffix_matches GROUP BY req_path HAVING count(*) = 1 \
         ) \
         SELECT mp.req_path, n.id, n.name, n.qualname, n.kind, n.line, n.end_line, n.is_test, \
           CASE WHEN (SELECT count(*) FROM nodes d WHERE d.path_id=n.path_id AND d.name=n.name) > 1 \
             THEN CASE WHEN (SELECT count(*) FROM nodes q WHERE q.path_id=n.path_id AND q.qualname=n.qualname) = 1 \
               THEN n.qualname ELSE n.id END \
             ELSE n.name END AS selector \
         FROM matched_paths mp \
         JOIN nodes n ON n.path_id = mp.path_id \
         WHERE n.kind IN('function','method','struct','class','trait','interface','enum') \
         ORDER BY mp.req_path ASC, (n.end_line - n.line) ASC, n.line DESC, n.id ASC",
    )?;
    let rows = stmt.query_map([&paths_json], |row| {
        Ok((
            row.get::<_, String>(0)?,
            EnclosingSymbol {
                id: row.get(1)?,
                name: row.get(2)?,
                qualname: row.get(3)?,
                kind: row.get(4)?,
                line: row.get(5)?,
                end_line: row.get(6)?,
                is_test: row.get::<_, i64>(7)? != 0,
                selector: row.get(8)?,
            },
        ))
    })?;
    for row in rows {
        let (norm, sym) = row?;
        if let Some(raws) = norm_to_raw.get(&norm) {
            for raw in raws {
                out.entry(raw.clone()).or_default().push(sym.clone());
            }
        }
    }
    Ok(out)
}

/// Resolves the innermost enclosing symbol for each `(start_line, end_line)` range in one SQLite query,
/// preferring a symbol covering the full range and falling back to `start_line`.
pub fn batch_enclosing_ranges(
    conn: &Connection,
    rel_path: &str,
    ranges: &[(u64, u64)],
) -> Result<BTreeMap<(u64, u64), EnclosingSymbol>> {
    if ranges.is_empty() {
        return Ok(BTreeMap::new());
    }
    let all = batch_enclosing_for_paths(conn, &[rel_path])?;
    let symbols = all.get(rel_path).map(Vec::as_slice).unwrap_or(&[]);
    let mut out = BTreeMap::new();
    for &(start, end_raw) in ranges {
        if let std::collections::btree_map::Entry::Vacant(slot) = out.entry((start, end_raw)) {
            if let Some(sym) = find_enclosing_range(symbols, start, end_raw) {
                slot.insert(sym.clone());
            }
        }
    }
    Ok(out)
}
