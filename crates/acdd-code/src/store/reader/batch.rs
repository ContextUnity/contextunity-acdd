//! Genuine batched SQLite read helpers using `json_each` to avoid N+1 queries.

use super::{
    projection,
    selectors::{decode_code_node_ref, select_detail_with_path},
};
use crate::models::{
    stable_hash64,
    tags::{EdgeKind, NodeKind},
};
use crate::store::{paging, source::VerifiedSourceCache, symbols::SymbolSnippet};
use acdd_core::contracts::facts::TestRole;
use acdd_core::ports::code_client::common::CodeNodeRefView;
use acdd_core::response::{Detail, QueryOptions, SourceOptions};
use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const MAX_BATCH_CALL_GRAPH_DEPTH: usize = 32;
type InboundTestHit = (usize, String, i64, String, InboundTestNode);

/// One inbound covering test symbol returned in a wave-batched BFS page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundTestNode {
    pub id: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: usize,
}

/// Paginated slice of inbound covering test symbols for one selector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundTestsBatchPage {
    pub items: Vec<InboundTestNode>,
    pub total: usize,
}

/// Paging, source, and byte-budget options for snippet facade resolution.
pub(crate) struct SnippetReadOptions<'a> {
    pub(crate) page: &'a QueryOptions,
    pub(crate) source: &'a SourceOptions,
    pub(crate) max_output_bytes: usize,
}

/// Compact node hit returned by [`resolve_batch_nodes`].
#[derive(Clone, Debug)]
pub(crate) struct BatchNodeHit {
    pub(crate) id: String,
    pub(crate) path: String,
    pub(crate) node_hash: i64,
}

#[derive(Serialize)]
struct BatchNodeReq<'a> {
    i: usize,
    s: &'a str,
    p: &'a str,
}

#[derive(Serialize)]
struct PrevEndTarget<'a> {
    p: &'a str,
    s: u64,
}

/// Read indexed SHA-256 digests for all requested `rel_paths` in a single `json_each` query.
pub(crate) fn file_digests(
    conn: &Connection,
    rel_paths: &[&str],
) -> Result<HashMap<String, String>> {
    if rel_paths.is_empty() {
        return Ok(HashMap::new());
    }
    let mut unique: Vec<&str> = rel_paths.to_vec();
    unique.sort_unstable();
    unique.dedup();
    let paths_json = serde_json::to_string(&unique)?;
    let mut stmt = conn.prepare_cached(
        "SELECT path, digest FROM files WHERE status = 'indexed' AND path IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = stmt.query_map([&paths_json], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Resolve `(path_filter, selector)` pairs via one `json_each` query, falling back only for
/// complex/ambiguous selectors to preserve single-item `select_detail_with_path` parity.
pub(crate) fn resolve_batch_nodes(
    conn: &Connection,
    queries: &[(Option<&str>, &str)],
) -> Vec<Result<BatchNodeHit, String>> {
    resolve_batch_nodes_checked(conn, queries).unwrap_or_else(|err| {
        let msg = err.to_string();
        vec![Err(msg); queries.len()]
    })
}

/// Like [`resolve_batch_nodes`], but propagates non-`SelectorError` SQLite failures.
pub(crate) fn resolve_batch_nodes_checked(
    conn: &Connection,
    queries: &[(Option<&str>, &str)],
) -> Result<Vec<Result<BatchNodeHit, String>>> {
    if queries.is_empty() {
        return Ok(Vec::new());
    }
    let (mut unique, mut index_of, mut map_idx) = (
        Vec::new(),
        HashMap::new(),
        Vec::with_capacity(queries.len()),
    );
    for &q in queries {
        let idx = *index_of.entry(q).or_insert_with(|| {
            let next = unique.len();
            unique.push(q);
            next
        });
        map_idx.push(idx);
    }
    let req_payload: Vec<BatchNodeReq<'_>> = unique
        .iter()
        .enumerate()
        .filter(|(_, (_, sel))| {
            let t = sel.trim();
            !t.is_empty() && !t.ends_with(".md")
        })
        .map(|(i, (path, sel))| BatchNodeReq {
            i,
            s: sel.trim(),
            p: path.unwrap_or(""),
        })
        .collect();
    let mut grouped: HashMap<usize, Vec<(i64, BatchNodeHit)>> = HashMap::new();
    if !req_payload.is_empty() {
        let sql_str = "WITH req(idx, sel, scope) AS ( \
            SELECT CAST(json_extract(value,'$.i') AS INTEGER), json_extract(value,'$.s'), json_extract(value,'$.p') FROM json_each(?1) \
          ) \
          SELECT req.idx, n.id, p.path, n.node_hash, CASE WHEN n.id=req.sel THEN 0 ELSE 2 END AS rank \
          FROM req JOIN nodes n ON (n.id=req.sel OR n.name=req.sel COLLATE BINARY OR n.qualname=req.sel COLLATE BINARY) \
          JOIN path_dictionary p ON p.path_id=n.path_id \
          WHERE (req.scope='' OR p.path=req.scope OR substr(p.path,1,length(req.scope)+1)=req.scope||'/') \
          UNION ALL \
          SELECT req.idx, n.id, p.path, n.node_hash, 1 AS rank \
          FROM req JOIN path_dictionary p ON p.path=req.sel JOIN nodes n ON n.path_id=p.path_id AND n.kind='module' \
          WHERE (req.scope='' OR p.path=req.scope OR substr(p.path,1,length(req.scope)+1)=req.scope||'/') \
          ORDER BY 1, 5, 2";
        let payload_json = serde_json::to_string(&req_payload)?;
        let mut stmt = conn.prepare_cached(sql_str)?;
        let rows = stmt.query_map([&payload_json], |r| {
            Ok((
                r.get::<_, usize>(0)?,
                r.get::<_, i64>(4)?,
                BatchNodeHit {
                    id: r.get(1)?,
                    path: r.get(2)?,
                    node_hash: r.get(3)?,
                },
            ))
        })?;
        for row in rows {
            let (idx, rank, hit) = row?;
            grouped.entry(idx).or_default().push((rank, hit));
        }
    }
    let mut resolved = Vec::with_capacity(unique.len());
    for (i, &(path, sel)) in unique.iter().enumerate() {
        if let Some(cands) = grouped.get(&i) {
            let best_rank = cands[0].0;
            let best: Vec<&BatchNodeHit> = cands
                .iter()
                .take_while(|(r, _)| *r == best_rank)
                .map(|(_, h)| h)
                .collect();
            if best.len() == 1 && (best_rank == 0 || !sel.contains(':')) {
                resolved.push(Ok(best[0].clone()));
                continue;
            }
        }
        match select_detail_with_path(conn, sel, path, Detail::Compact) {
            Ok(node) => {
                let node_hash = stable_hash64(&node.id);
                resolved.push(Ok(BatchNodeHit {
                    id: node.id,
                    path: node.path,
                    node_hash,
                }));
            }
            Err(err) if err.is::<super::SelectorError>() => resolved.push(Err(err.to_string())),
            Err(err) => return Err(err),
        }
    }
    Ok(map_idx.into_iter().map(|i| resolved[i].clone()).collect())
}

struct SnippetSourceBatch<'a> {
    digests: HashMap<String, String>,
    prev_ends: HashMap<(String, u64), usize>,
    source_cache: VerifiedSourceCache,
    text_cache: HashMap<String, String>,
    root: &'a Path,
    opts: &'a SnippetReadOptions<'a>,
}

impl<'a> SnippetSourceBatch<'a> {
    fn preload(
        conn: &Connection,
        root: &'a Path,
        hits: &[Result<BatchNodeHit, String>],
        node_rows: &HashMap<String, CodeNodeRefView>,
        opts: &'a SnippetReadOptions<'a>,
    ) -> Result<Self> {
        let (digests, prev_ends) = if opts.source.enabled {
            let mut unique_paths: Vec<&str> = hits
                .iter()
                .filter_map(|r| Some(r.as_ref().ok()?.path.as_str()))
                .collect();
            unique_paths.sort_unstable();
            unique_paths.dedup();
            let mut unique_starts: Vec<(&str, u64)> = node_rows
                .values()
                .filter_map(|n| Some((n.path.as_str(), u64::try_from(n.line).ok()?)))
                .collect();
            unique_starts.sort_unstable();
            unique_starts.dedup();
            (
                file_digests(conn, &unique_paths)?,
                preload_previous_end_lines(conn, &unique_starts)?,
            )
        } else {
            (HashMap::new(), HashMap::new())
        };
        Ok(Self {
            digests,
            prev_ends,
            source_cache: VerifiedSourceCache::new(),
            text_cache: HashMap::new(),
            root,
            opts,
        })
    }

    fn attach(
        &mut self,
        conn: &Connection,
        path: &str,
        snippet: &mut SymbolSnippet,
    ) -> Result<(), String> {
        if !self.opts.source.enabled {
            return Ok(());
        }
        if self.opts.source.offset > 0 && self.opts.page.generation.is_none() {
            return Err("source continuation requires generation from the previous page; pass the previous page's generation or restart at source_offset=0".to_owned());
        }
        if self.opts.source.leading_lines > 20 || self.opts.source.max_body_lines == 0 {
            return Err("invalid source preview bounds".to_owned());
        }
        if !self.text_cache.contains_key(path) {
            let expected = self
                .digests
                .get(path)
                .ok_or_else(|| format!("source file '{path}' missing from index"))?;
            let text = self
                .source_cache
                .read_with_digest(conn, self.root, path, expected)
                .map_err(|e| e.to_string())?;
            self.text_cache.insert(path.to_owned(), text);
        }
        let start = u64::try_from(snippet.node.line).unwrap_or(0);
        let prev = self
            .prev_ends
            .get(&(path.to_owned(), start))
            .copied()
            .unwrap_or(0);
        let (source, preview) = crate::store::symbols::source_preview_with_previous(
            &snippet.node,
            &self.text_cache[path],
            self.opts.source,
            self.opts.max_output_bytes,
            prev,
        )
        .map_err(|e| e.to_string())?;
        snippet.source = Some(source);
        snippet.source_preview = Some(preview);
        Ok(())
    }
}

/// Resolve multiple snippet entries with O(1) SQL metadata loads and one confined read per unique file.
pub(crate) fn load_snippets_batch(
    conn: &Connection,
    root: &Path,
    items: &[(String, &str, Option<&str>)],
    opts: &SnippetReadOptions<'_>,
    validate_path: impl Fn(&str) -> anyhow::Result<()>,
) -> Vec<(String, Result<SymbolSnippet, String>)> {
    if items.is_empty() {
        return Vec::new();
    }
    let queries: Vec<(Option<&str>, &str)> = items.iter().map(|(_, s, p)| (*p, *s)).collect();
    let hits = resolve_batch_nodes(conn, &queries);
    let mut unique_ids: Vec<&str> = hits
        .iter()
        .filter_map(|r| Some(r.as_ref().ok()?.id.as_str()))
        .collect();
    unique_ids.sort_unstable();
    unique_ids.dedup();
    let preloaded = (|| -> Result<_> {
        let node_rows = load_nodes_by_ids(conn, &unique_ids, opts.page.detail)?;
        let generation = paging::generation(conn, opts.page)?;
        let source_batch = SnippetSourceBatch::preload(conn, root, &hits, &node_rows, opts)?;
        Ok((node_rows, generation, source_batch))
    })();
    let (node_rows, generation, mut source_batch) = match preloaded {
        Ok(parts) => parts,
        Err(e) => {
            let msg = e.to_string();
            return items
                .iter()
                .map(|(k, _, _)| (k.clone(), Err(msg.clone())))
                .collect();
        }
    };
    items
        .iter()
        .zip(hits)
        .map(|((key, sel, _), hit_res)| {
            let res = (|| -> Result<SymbolSnippet, String> {
                let hit = hit_res?;
                validate_path(&hit.path).map_err(|e| e.to_string())?;
                let node = node_rows
                    .get(&hit.id)
                    .cloned()
                    .ok_or_else(|| format!("selected symbol '{}' missing from index", hit.id))?;
                let mut snippet = SymbolSnippet {
                    node,
                    generation: generation.clone(),
                    source: None,
                    source_preview: None,
                    header: None,
                };
                source_batch.attach(conn, &hit.path, &mut snippet)?;
                snippet.header = format_snippet_header(&snippet, &hit.path, sel);
                Ok(snippet)
            })();
            (key.clone(), res)
        })
        .collect()
}

pub(crate) fn format_snippet_header(
    snippet: &SymbolSnippet,
    path: &str,
    fallback_label: &str,
) -> Option<String> {
    let (start, end) = snippet
        .source_preview
        .as_ref()
        .and_then(|preview| preview.start_line.zip(preview.end_line))?;
    let kind = if snippet.node.kind.is_empty() {
        "symbol"
    } else {
        snippet.node.kind.as_str()
    };
    let display_name = if !snippet.node.qualname.is_empty() {
        snippet.node.qualname.as_str()
    } else if !snippet.node.name.is_empty() {
        snippet.node.name.as_str()
    } else {
        fallback_label
    };
    Some(format!("{kind} {display_name} in {path}:{start}-{end}"))
}

fn preload_previous_end_lines(
    conn: &Connection,
    targets: &[(&str, u64)],
) -> Result<HashMap<(String, u64), usize>> {
    if targets.is_empty() {
        return Ok(HashMap::new());
    }
    let payload: Vec<PrevEndTarget<'_>> = targets
        .iter()
        .map(|&(p, s)| PrevEndTarget { p, s })
        .collect();
    let sql_str = format!(
        "WITH req(path, start_line) AS (SELECT json_extract(value,'$.p'), CAST(json_extract(value,'$.s') AS INTEGER) FROM json_each(?1)) \
         SELECT req.path, req.start_line, coalesce(max(n.end_line), 0) FROM req \
         LEFT JOIN path_dictionary p ON p.path=req.path \
         LEFT JOIN nodes n ON n.path_id=p.path_id AND n.end_line<req.start_line AND n.kind NOT IN('file','{}','{}') \
         GROUP BY req.path, req.start_line",
        NodeKind::Module.as_str(),
        NodeKind::Component.as_str(),
    );
    let payload_json = serde_json::to_string(&payload)?;
    let mut stmt = conn.prepare_cached(&sql_str)?;
    let rows = stmt.query_map([&payload_json], |r| {
        Ok((
            (r.get::<_, String>(0)?, r.get::<_, u64>(1)?),
            r.get::<_, usize>(2)?,
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn load_nodes_by_ids(
    conn: &Connection,
    ids: &[&str],
    detail: Detail,
) -> Result<HashMap<String, CodeNodeRefView>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let query = format!(
        "SELECT {} FROM json_each(?1) req JOIN nodes n ON n.id=req.value JOIN path_dictionary p ON p.path_id=n.path_id",
        projection::nodes_with_path("n", detail, "p.path")
    );
    let ids_json = serde_json::to_string(ids)?;
    let fetched = paging::query_typed_rows(conn, &query, &[&ids_json], ids.len().max(1), |row| {
        decode_code_node_ref(row, 0, detail)
    })?;
    Ok(fetched
        .into_iter()
        .map(|node| (node.id.clone(), node))
        .collect())
}

fn expand_inbound_wave(
    conn: &Connection,
    sql_str: &str,
    frontier: &[(i64, i64)],
    depth: usize,
    visited: &mut HashSet<(i64, i64)>,
    found: &mut HashMap<i64, Vec<InboundTestHit>>,
) -> Result<Vec<(i64, i64)>> {
    let payload_json = serde_json::to_string(frontier)?;
    let mut stmt = conn.prepare_cached(sql_str)?;
    let rows = stmt.query_map([&payload_json], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, bool>(7)?,
            r.get::<_, Option<String>>(8)?,
        ))
    })?;
    let mut next_frontier = Vec::new();
    for row in rows {
        let (root_hash, src_hash, id, name, qualname, path, line, is_test, role) = row?;
        if !visited.insert((root_hash, src_hash)) {
            continue;
        }
        if is_test && role.as_deref() == Some(TestRole::TestCase.as_str()) && src_hash != root_hash
        {
            let line_usize = usize::try_from(line.max(0)).unwrap_or(0);
            found.entry(root_hash).or_default().push((
                depth,
                path.clone(),
                line,
                id.clone(),
                InboundTestNode {
                    id,
                    name,
                    qualname,
                    path,
                    line: line_usize,
                },
            ));
        }
        next_frontier.push((root_hash, src_hash));
    }
    Ok(next_frontier)
}

/// Discover inbound covering test cases for all `selectors` in one wave-batched BFS (`O(depth)` SQL).
pub(crate) fn tests_inbound_batch(
    conn: &Connection,
    selectors: &[&str],
    page: &QueryOptions,
) -> Vec<(String, Result<InboundTestsBatchPage, String>)> {
    if selectors.is_empty() {
        return Vec::new();
    }
    let queries: Vec<(Option<&str>, &str)> = selectors.iter().map(|s| (None, *s)).collect();
    let hits = resolve_batch_nodes(conn, &queries);
    let (mut visited, mut frontier) = (HashSet::new(), Vec::new());
    for hit in hits.iter().filter_map(|r| r.as_ref().ok()) {
        if visited.insert((hit.node_hash, hit.node_hash)) {
            frontier.push((hit.node_hash, hit.node_hash));
        }
    }
    let mut found: HashMap<i64, Vec<InboundTestHit>> = HashMap::new();
    let sql_str = format!(
        "SELECT CAST(json_extract(f.value,'$[0]') AS INTEGER), e.src_hash, n.id, n.name, n.qualname, p.path, n.line, n.is_test, json_extract(n.details,'$.test_role') \
         FROM json_each(?1) f JOIN edges e ON e.dst_hash=CAST(json_extract(f.value,'$[1]') AS INTEGER) AND e.kind='{}' \
         JOIN nodes n ON n.node_hash=e.src_hash JOIN path_dictionary p ON p.path_id=n.path_id",
        EdgeKind::Calls.as_str()
    );
    for depth in 1..=MAX_BATCH_CALL_GRAPH_DEPTH {
        if frontier.is_empty() {
            break;
        }
        match expand_inbound_wave(conn, &sql_str, &frontier, depth, &mut visited, &mut found) {
            Ok(next) => frontier = next,
            Err(e) => {
                let msg = e.to_string();
                return selectors
                    .iter()
                    .map(|&sel| (sel.to_owned(), Err(msg.clone())))
                    .collect();
            }
        }
    }
    selectors
        .iter()
        .zip(hits)
        .map(|(&sel, hit_res)| {
            let res = hit_res.map(|hit| {
                let mut entries = found.get(&hit.node_hash).cloned().unwrap_or_default();
                entries.sort_by(|a, b| (&a.0, &a.1, &a.2, &a.3).cmp(&(&b.0, &b.1, &b.2, &b.3)));
                let total = entries.len();
                let items: Vec<InboundTestNode> = entries
                    .into_iter()
                    .skip(page.offset)
                    .take(page.limit)
                    .map(|(_, _, _, _, node)| node)
                    .collect();
                InboundTestsBatchPage { items, total }
            });
            (sel.to_owned(), res)
        })
        .collect()
}
