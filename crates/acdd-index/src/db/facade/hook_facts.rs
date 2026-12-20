//! Read-only index facts for the PreToolUse hook: indexed paths, line counts, and exact symbol names.

use super::codemap::CodeMapReader;
use super::codemap_handle::IndexError;
use rusqlite::params;
use std::collections::{BTreeMap, BTreeSet};

/// What the index knows about one workspace-relative hook target (`""` is the workspace root).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HookPathFact {
    /// The path is an indexed file.
    pub is_file: bool,
    /// The indexed file is a Markdown document.
    pub is_doc: bool,
    /// Production extent of an indexed code file (shared with lint; `0` for test files) or last node line of a document.
    pub lines: u32,
    /// The path is a directory (or the root) containing indexed files.
    pub is_dir: bool,
}

/// Batched hook lookup result.
#[derive(Debug, Default)]
pub struct HookFacts {
    /// Fact per requested path.
    pub paths: BTreeMap<String, HookPathFact>,
    /// Requested `(search path, name)` pairs whose name exactly matches an indexed symbol under that path.
    pub symbols: BTreeSet<(String, String)>,
}

impl HookPathFact {
    #[cfg(feature = "lint")]
    fn set_prod_end(&mut self, end: usize) {
        self.lines = u32::try_from(end).unwrap_or(u32::MAX);
    }
}

impl CodeMapReader {
    /// Resolve every requested `paths` and `(search path, name)` `searches` entry in bounded set-based read-only
    /// queries; each name is looked up only under its own search path.
    pub fn hook_facts(
        &self,
        paths: &[String],
        searches: &[(String, String)],
    ) -> Result<HookFacts, IndexError> {
        self.query_hook_facts(paths, searches)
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

    fn query_hook_facts(
        &self,
        paths: &[String],
        searches: &[(String, String)],
    ) -> anyhow::Result<HookFacts> {
        let conn = self.conn();
        let path_set = serde_json::to_string(paths)?;
        let mut facts = HookFacts::default();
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
        #[cfg(feature = "lint")]
        let mut code_files = Vec::new();
        while let Some(row) = rows.next()? {
            let path: String = row.get(0)?;
            let is_doc = row.get::<_, Option<String>>(1)?.as_deref()
                == Some(crate::models::tags::LanguageId::Markdown.as_str());
            let is_file: bool = row.get(4)?;
            #[cfg(feature = "lint")]
            if is_file && !is_doc {
                code_files.push(path.clone());
            }
            let max_end = row.get::<_, Option<u32>>(3)?;
            #[cfg(feature = "lint")]
            let lines = max_end.filter(|_| is_doc).unwrap_or(0);
            #[cfg(not(feature = "lint"))]
            let lines = max_end.unwrap_or(0);
            let is_dir = row.get(2)?;
            let fact = HookPathFact {
                is_file,
                is_doc,
                lines,
                is_dir,
            };
            facts.paths.insert(path, fact);
        }
        #[cfg(feature = "lint")]
        {
            let prefixes: Vec<&str> = code_files.iter().map(String::as_str).collect();
            for (path, end) in crate::db::test_scope::prod_max_end_by_path(conn, &prefixes)? {
                if let Some(fact) = facts.paths.get_mut(&path) {
                    fact.set_prod_end(end);
                }
            }
        }
        let mut stmt = conn.prepare_cached(
            "WITH s(path, name) AS (SELECT json_extract(value, '$[0]'), json_extract(value, '$[1]') \
               FROM json_each(?1)) \
             SELECT DISTINCT s.path, n.name FROM s JOIN nodes n ON n.name = s.name \
             JOIN path_dictionary p ON p.path_id = n.path_id \
             WHERE s.path = '' OR p.path = s.path OR (p.path >= s.path || '/' AND p.path < s.path || '0')",
        )?;
        let search_set = serde_json::to_string(searches)?;
        let hits = stmt.query_map(params![search_set], |row| Ok((row.get(0)?, row.get(1)?)))?;
        facts.symbols = hits.collect::<Result<_, _>>()?;
        Ok(facts)
    }
}
