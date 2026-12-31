//! Read-only governance and reference projections consumed by claim-context lenses.

use super::facade::CodeMapReader;
use crate::reader::governance::CanonicalOwnerCard;
use crate::store::facade::codemap_handle::IndexError;
use crate::store::reader::selectors::parse_node_details_view;
use acdd_core::ports::code_client::ReferenceOutlineWire;
use std::collections::BTreeMap;

impl CodeMapReader {
    /// Canonical owners of the active `single_owner` rules relevant to `scope` (all rules when `scope` is empty).
    pub fn canonical_owners(
        &self,
        lint: Option<&crate::lint_contract::ArchitectureConfig>,
        scope: &[String],
    ) -> Result<Vec<CanonicalOwnerCard>, IndexError> {
        use crate::reader::governance::{canonical_owners, load_governance};
        let validated = load_governance(self.conn(), lint).map_err(IndexError::from_anyhow)?;
        canonical_owners(self.conn(), &validated, scope).map_err(IndexError::from_anyhow)
    }

    /// Compact signature outlines of reference `selectors` in request order, each distinct selector resolved once by
    /// the canonical `acdd read --selector` resolver; a selector resolving to no or several declarations yields
    /// [`ReferenceOutlineWire::Unresolved`].
    pub fn reference_outlines(
        &self,
        selectors: &[String],
        max_sig_chars: usize,
    ) -> Result<Vec<ReferenceOutlineWire>, IndexError> {
        let conn = self.conn();
        if selectors.is_empty() {
            return Ok(Vec::new());
        }
        let queries: Vec<(Option<&str>, &str)> =
            selectors.iter().map(|s| (None, s.as_str())).collect();
        let hits = crate::store::reader::batch::resolve_batch_nodes_checked(conn, &queries)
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
                        return ReferenceOutlineWire::Unresolved {
                            selector: selector.clone(),
                        };
                    };
                    let signature = parse_node_details_view(Some(raw_details))
                        .and_then(|d| d.signature)
                        .unwrap_or_default();
                    let line_u = usize::try_from(*line).unwrap_or(0);
                    let end_line_u = usize::try_from(*end_line).unwrap_or(line_u);
                    ReferenceOutlineWire::Resolved {
                        selector: selector.clone(),
                        qualname: qualname.clone(),
                        line: line_u,
                        end_line: end_line_u,
                        signature: signature.chars().take(max_sig_chars).collect(),
                    }
                }
                Err(_) => ReferenceOutlineWire::Unresolved {
                    selector: selector.clone(),
                },
            })
            .collect();
        Ok(outlines)
    }
}
