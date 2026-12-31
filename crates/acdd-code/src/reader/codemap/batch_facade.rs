//! Thin `CodeMapReader` facade delegates for genuine batched queries in `store::reader::batch`.

use super::facade::CodeMapReader;
use crate::store::facade::codemap_handle::IndexError;
use crate::store::reader::batch::{self, SnippetReadOptions};
use acdd_core::response::QueryOptions;
use anyhow::Context;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

/// Map from `(path_filter, symbol)` query pairs to their resolved defining path (or error string).
pub type SymbolDefiningPathMap<'a> =
    HashMap<(Option<&'a str>, &'a str), Result<Option<String>, String>>;

impl CodeMapReader {
    /// Read indexed SHA-256 digests for all requested `rel_paths` in a single `json_each` query.
    pub fn file_digests(&self, rel_paths: &[&str]) -> Result<HashMap<String, String>, IndexError> {
        batch::file_digests(self.conn(), rel_paths).map_err(IndexError::from_anyhow)
    }

    /// Fail closed with `DB_WORKSPACE_ROOT_MISMATCH` when an existing explicit database belongs to another workspace.
    pub fn ensure_workspace_identity(db_path: &Path, root: &Path) -> Result<(), IndexError> {
        crate::store::reader::ensure_workspace_identity(db_path, root)
            .map_err(IndexError::from_anyhow)
    }

    /// Resolve one symbol snippet entry and attach its `header`, validating the target path via `validate_path`.
    pub(crate) fn resolve_snippet_entry(
        &self,
        root: &Path,
        selector: &str,
        path_filter: Option<&str>,
        opts: &SnippetReadOptions<'_>,
        validate_path: impl Fn(&str) -> anyhow::Result<()>,
    ) -> anyhow::Result<Value> {
        let inspection = self.inspect_paged_with_path(selector, path_filter, false, opts.page)?;
        let path = inspection["node"]["path"]
            .as_str()
            .context("selected symbol has no path")?;
        validate_path(path)?;
        let mut value = self.snippet_paged_with_response_budget(
            root,
            selector,
            path_filter,
            opts.source,
            opts.page,
            opts.max_output_bytes,
        )?;
        if let (Some(start), Some(end)) = (
            value["source_preview"]["start_line"].as_u64(),
            value["source_preview"]["end_line"].as_u64(),
        ) {
            value["header"] = json!(format!(
                "{} {} in {path}:{start}-{end}",
                value["node"]["kind"].as_str().unwrap_or("symbol"),
                value["node"]["qualname"]
                    .as_str()
                    .or(value["node"]["name"].as_str())
                    .unwrap_or(selector)
            ));
        }
        Ok(value)
    }

    /// Resolve multiple `(key, selector, path_filter)` snippet entries with O(1) batched SQL.
    pub(crate) fn snippets_batch(
        &self,
        root: &Path,
        items: &[(String, &str, Option<&str>)],
        opts: &SnippetReadOptions<'_>,
        validate_path: impl Fn(&str) -> anyhow::Result<()>,
    ) -> Vec<(String, Result<Value, String>)> {
        batch::load_snippets_batch(self.conn(), root, items, opts, validate_path)
    }

    /// Resolve defining file paths for distinct `(path_filter, symbol)` queries in one `json_each` batch.
    pub fn resolve_symbol_defining_paths_batch<'a>(
        &self,
        queries: &[(Option<&'a str>, &'a str)],
    ) -> SymbolDefiningPathMap<'a> {
        batch::resolve_batch_nodes(self.conn(), queries)
            .into_iter()
            .zip(queries)
            .map(|(res, &key)| {
                let mapped = res.map(|hit| (!hit.path.is_empty()).then_some(hit.path));
                (key, mapped)
            })
            .collect()
    }

    /// Query inbound covering tests for all `selectors` in one wave-batched BFS (`INV-SINGLE-OWNER`).
    pub fn tests_inbound_batch(
        &self,
        selectors: &[&str],
        page: &QueryOptions,
    ) -> Vec<(String, Result<Value, IndexError>)> {
        batch::tests_inbound_batch(self.conn(), selectors, page)
            .into_iter()
            .map(|(sel, res)| {
                (
                    sel,
                    res.map_err(|e| IndexError::from_anyhow(anyhow::anyhow!(e))),
                )
            })
            .collect()
    }
}
