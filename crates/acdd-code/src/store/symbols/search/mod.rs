mod navigation;
mod projection;
mod query;

use crate::store::symbols::types::{SearchNodesResult, SearchOptions};
use acdd_core::ports::code_client::read_search::SearchBucketHitView;
use anyhow::Result;
use rusqlite::Connection;

pub(crate) use navigation::search_code_with_navigation;
#[cfg(any(test, feature = "test-support"))]
pub use navigation::search_results_with_navigation;
pub use projection::SearchSignatureHit;
pub(crate) use query::normalize_search_path;

/// Search indexed symbols using one bounded options contract.
pub fn search_with_options(
    conn: &Connection,
    pattern: &str,
    options: &SearchOptions<'_>,
) -> Result<SearchNodesResult> {
    let (pattern, mut page) = query::search_typed(conn, pattern, options)?;
    let caller_counts = if !options.exact {
        let ids: Vec<&str> = page.items.iter().map(|hit| hit.id.as_str()).collect();
        Some(projection::batched_inbound_caller_counts(conn, &ids)?)
    } else {
        None
    };
    let detail = options.page.detail;
    let raw_hits = std::mem::take(&mut page.items);
    let items: Vec<SearchBucketHitView> = raw_hits
        .into_iter()
        .map(|hit| {
            let count = caller_counts
                .as_ref()
                .map(|counts| counts.get(&hit.id).copied().unwrap_or(0));
            hit.into_bucket_hit(detail, count)
        })
        .collect();
    Ok(SearchNodesResult {
        pattern,
        nodes: page.into_bucket_page(items),
    })
}

/// Runs the canonical RRF/FTS5 search ranking and projects hits with bounded indexed signatures.
pub fn search_signature_hits(
    conn: &Connection,
    pattern: &str,
    options: &SearchOptions<'_>,
    signature_char_limit: usize,
) -> Result<Vec<SearchSignatureHit>> {
    let (_, page) = query::search_typed(conn, pattern, options)?;
    if page.items.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<&str> = page.items.iter().map(|hit| hit.id.as_str()).collect();
    let metadata = projection::indexed_node_metadata(conn, &ids)?;
    // Distinct `calls` callers per hit in one batched query, so reuse candidates rank by inbound usage.
    let mut stmt = conn.prepare(&format!(
        "SELECT n.id, (SELECT count(DISTINCT e.src_hash) FROM edges e WHERE e.dst_hash = n.node_hash AND e.kind = '{}') \
         FROM nodes n JOIN json_each(?1) j ON j.value = n.id",
        crate::models::tags::EdgeKind::Calls.as_str()
    ))?;
    let callers = stmt
        .query_map([serde_json::to_string(&ids)?], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, u64>(1)?))
        })?
        .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
    Ok(page
        .items
        .into_iter()
        .filter(|hit| !hit.qualname.is_empty())
        .map(|hit| {
            let signature = metadata
                .get(&hit.id)
                .and_then(|meta| meta.signature.as_deref())
                .map(|sig| projection::bounded_signature(sig, signature_char_limit))
                .unwrap_or_default();
            SearchSignatureHit {
                callers: callers.get(&hit.id).copied().unwrap_or(0),
                qualname: hit.qualname,
                path: hit.path,
                line: hit.line,
                end_line: hit.end_line,
                signature,
            }
        })
        .collect())
}
