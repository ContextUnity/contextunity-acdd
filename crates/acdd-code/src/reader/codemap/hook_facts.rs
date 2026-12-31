//! Read-only index facts for the PreToolUse hook: indexed paths, line counts, and exact symbol names.

use super::facade::CodeMapReader;
use crate::store::facade::codemap_handle::IndexError;
use acdd_core::ports::code_client::HookPathSummary;
use rusqlite::params;
use std::collections::{BTreeMap, BTreeSet};

impl CodeMapReader {
    /// Resolve every requested `paths` entry in one bounded set-based read-only query.
    pub fn hook_path_facts(
        &self,
        paths: &[String],
    ) -> Result<BTreeMap<String, HookPathSummary>, IndexError> {
        self.query_hook_path_facts(paths)
            .map_err(IndexError::from_anyhow)
    }

    /// Resolve every requested `(search path, name)` entry in one bounded set-based read-only query.
    pub fn hook_symbol_matches(
        &self,
        searches: &[(String, String)],
    ) -> Result<Vec<(String, String)>, IndexError> {
        self.query_hook_symbol_matches(searches)
            .map_err(IndexError::from_anyhow)
    }

    /// Distinct `calls` callers of each indexed file in `paths` (absent files count `0`) in one read-only query.
    pub(crate) fn caller_counts(&self, paths: &[String]) -> anyhow::Result<BTreeMap<String, u64>> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT j.value, (SELECT count(DISTINCT e.src_hash) FROM edges e JOIN nodes n ON n.node_hash = e.dst_hash \
             JOIN path_dictionary p ON p.path_id = n.path_id WHERE p.path = j.value AND e.kind = 'calls') \
             FROM json_each(?1) j",
        )?;
        let rows = stmt.query_map(params![serde_json::to_string(paths)?], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn query_hook_path_facts(
        &self,
        paths: &[String],
    ) -> anyhow::Result<BTreeMap<String, HookPathSummary>> {
        let conn = self.conn();
        let path_set = serde_json::to_string(paths)?;
        let mut path_facts: BTreeMap<String, HookPathSummary> = BTreeMap::new();
        let mut stmt = conn.prepare_cached(
            "SELECT j.value, f.language, \
             EXISTS(SELECT 1 FROM files d WHERE d.status = 'indexed' AND (j.value = '' \
                    OR (d.path >= j.value || '/' AND d.path < j.value || '0'))), \
             (SELECT MAX(n.end_line) FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id \
              WHERE p.path = j.value), \
             f.path IS NOT NULL \
             FROM json_each(?1) j LEFT JOIN files f ON f.path = j.value AND f.status = 'indexed'",
        )?;
        let mut rows = stmt.query(params![path_set])?;
        let mut code_files = Vec::new();
        while let Some(row) = rows.next()? {
            let path: String = row.get(0)?;
            let is_doc = row.get::<_, Option<String>>(1)?.as_deref()
                == Some(crate::models::tags::LanguageId::Markdown.as_str());
            let is_file: bool = row.get(4)?;
            if is_file && !is_doc {
                code_files.push(path.clone());
            }
            let max_end = row.get::<_, Option<u32>>(3)?;
            let lines = max_end.filter(|_| is_doc).unwrap_or(0);
            let is_dir = row.get(2)?;
            path_facts.insert(
                path,
                HookPathSummary {
                    is_file,
                    is_doc,
                    lines,
                    is_dir,
                },
            );
        }
        {
            let prefixes: Vec<&str> = code_files.iter().map(String::as_str).collect();
            for (path, end) in crate::store::test_scope::prod_max_end_by_path(conn, &prefixes)? {
                if let Some(fact) = path_facts.get_mut(&path) {
                    fact.lines = u32::try_from(end).unwrap_or(u32::MAX);
                }
            }
        }
        Ok(path_facts)
    }

    fn query_hook_symbol_matches(
        &self,
        searches: &[(String, String)],
    ) -> anyhow::Result<Vec<(String, String)>> {
        let mut stmt = self.conn().prepare_cached(
            "WITH s(path, name) AS (SELECT json_extract(value, '$[0]'), json_extract(value, '$[1]') \
               FROM json_each(?1)) \
             SELECT DISTINCT s.path, n.name FROM s JOIN nodes n ON n.name = s.name \
             JOIN path_dictionary p ON p.path_id = n.path_id \
             WHERE s.path = '' OR p.path = s.path OR (p.path >= s.path || '/' AND p.path < s.path || '0')",
        )?;
        let search_set = serde_json::to_string(searches)?;
        let hits = stmt.query_map(params![search_set], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let symbols: BTreeSet<(String, String)> = hits.collect::<Result<_, _>>()?;
        Ok(symbols.into_iter().collect())
    }
}
