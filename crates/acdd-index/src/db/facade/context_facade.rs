//! Read-only governance and reference projections consumed by claim-context lenses.

use super::codemap::CodeMapReader;
use super::codemap_handle::IndexError;
use crate::db::reader::CanonicalOwnerCard;
use crate::lint_config::LintConfig;
use crate::models::details::NodeDetailKey;
use serde_json::{json, Value};
use std::collections::BTreeMap;

impl CodeMapReader {
    /// Canonical owners of the active `single_owner` rules relevant to `scope` (all rules when `scope` is empty).
    pub fn canonical_owners(
        &self,
        lint: Option<&LintConfig>,
        scope: &[String],
    ) -> Result<Vec<CanonicalOwnerCard>, IndexError> {
        #[cfg(not(feature = "lint"))]
        {
            let _ = (lint, scope);
            Ok(Vec::new())
        }
        #[cfg(feature = "lint")]
        {
            use crate::db::reader::governance::{canonical_owners, load_governance};
            let validated = load_governance(self.conn(), lint).map_err(IndexError::from_anyhow)?;
            canonical_owners(self.conn(), &validated, scope).map_err(IndexError::from_anyhow)
        }
    }

    /// Compact signature outlines of reference `selectors` in request order, each distinct selector resolved once by
    /// the canonical `acdd read --selector` resolver; a selector resolving to no or several declarations yields
    /// `{"selector", "unresolved": true}`.
    pub fn reference_outlines(
        &self,
        selectors: &[String],
        max_sig_chars: usize,
    ) -> Result<Vec<Value>, IndexError> {
        let conn = self.conn();
        if selectors.is_empty() {
            return Ok(Vec::new());
        }
        let queries: Vec<(Option<&str>, &str)> =
            selectors.iter().map(|s| (None, s.as_str())).collect();
        let hits = crate::db::reader::batch::resolve_batch_nodes_checked(conn, &queries)
            .map_err(IndexError::from_anyhow)?;
        let mut hashes: Vec<i64> = hits
            .iter()
            .filter_map(|r| r.as_ref().ok().map(|h| h.node_hash))
            .collect();
        hashes.sort_unstable();
        hashes.dedup();
        let mut details_by_hash: BTreeMap<i64, (String, i64, i64, String)> = BTreeMap::new();
        if !hashes.is_empty() {
            let hashes_json = serde_json::to_string(&hashes)
                .map_err(|err| IndexError::from_anyhow(err.into()))?;
            let mut stmt = conn
                .prepare_cached(
                    "SELECT node_hash, qualname, line, end_line, details \
                     FROM nodes \
                     WHERE node_hash IN (SELECT CAST(value AS INTEGER) FROM json_each(?1))",
                )
                .map_err(|err| IndexError::from_anyhow(err.into()))?;
            let rows = stmt
                .query_map([&hashes_json], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        (
                            row.get::<_, String>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, i64>(3)?,
                            row.get::<_, String>(4)?,
                        ),
                    ))
                })
                .map_err(|err| IndexError::from_anyhow(err.into()))?;
            for row in rows {
                let (hash, data) = row.map_err(|err| IndexError::from_anyhow(err.into()))?;
                details_by_hash.insert(hash, data);
            }
        }
        let outlines = selectors
            .iter()
            .zip(hits)
            .map(|(selector, hit)| match hit {
                Ok(node) => {
                    let Some((qualname, line, end_line, raw_details)) =
                        details_by_hash.get(&node.node_hash)
                    else {
                        return json!({ "selector": selector, "unresolved": true });
                    };
                    let details: Value = serde_json::from_str(raw_details).unwrap_or(Value::Null);
                    let signature = details[NodeDetailKey::SIGNATURE]
                        .as_str()
                        .unwrap_or_default();
                    json!({
                        "selector": selector,
                        "qualname": qualname,
                        "line": line,
                        "end_line": end_line,
                        "signature": signature.chars().take(max_sig_chars).collect::<String>(),
                    })
                }
                Err(_) => json!({ "selector": selector, "unresolved": true }),
            })
            .collect();
        Ok(outlines)
    }
}
