use super::projection::{
    batched_inbound_caller_counts, bounded_signature, indexed_node_metadata, IndexedNodeMetadata,
    TypedSearchHit,
};
use super::query::search_typed_with_graph;
use crate::models::{
    stable_hash64,
    tags::{EdgeKind, LanguageId},
};
use crate::store::reader::sql::QueryBudget;
use crate::store::source::VerifiedSourceCache;
use crate::store::symbols::inspect::direct_call_summary;
use crate::store::symbols::preview::{
    first_docstring_sentence, resolve_indexed_text_match, source_preview,
};
use crate::store::symbols::types::{SearchNodesResult, SearchOptions};
use acdd_core::ports::code_client::common::{CodeNodeRefView, SourcePreviewView};
use acdd_core::ports::code_client::graph::TestsQueryView;
use acdd_core::ports::code_client::read_search::{
    SearchBucketHitView, SearchGraphPulseView, SearchInspectSelectorView, SearchPulseCallersView,
    SearchPulseCoveringTestsView, SearchPulseImplView,
};
use acdd_core::response::{
    Detail, QueryOptions, ResponsePolicy, SourceOptions, SymbolClassification,
};
use anyhow::Result;
use rusqlite::Connection;
use std::{collections::HashMap, path::Path};

struct SearchSourceCache<'a> {
    conn: &'a Connection,
    root: &'a Path,
    files: HashMap<String, Option<String>>,
    loader: VerifiedSourceCache,
}

impl<'a> SearchSourceCache<'a> {
    fn new(conn: &'a Connection, root: &'a Path) -> Self {
        Self {
            conn,
            root,
            files: HashMap::new(),
            loader: VerifiedSourceCache::new(),
        }
    }

    fn read(&mut self, path: &str) -> Option<&str> {
        self.files
            .entry(path.to_owned())
            .or_insert_with(|| self.loader.read(self.conn, self.root, path).ok()) // allow-discard: unreadable preview source returns None
            .as_deref()
    }
}

fn apply_indexed_text_match_preview(
    sources: &mut SearchSourceCache<'_>,
    item: &mut SearchBucketHitView,
    pattern: &str,
    include_preview: bool,
    preview_bytes_per_hit: usize,
) -> Result<Option<(String, SourcePreviewView)>> {
    let (Some(start), Some(end), Some(path)) = (item.line, item.end_line, item.path.as_deref())
    else {
        return Ok(None);
    };
    let Some(text) = sources.read(path) else {
        return Ok(None);
    };
    let Some(matched) =
        resolve_indexed_text_match(text, start, end, pattern, preview_bytes_per_hit)?
    else {
        return Ok(None);
    };
    item.line = Some(matched.line);
    item.match_snippet = Some(matched.snippet);
    if !include_preview {
        return Ok(None);
    }
    let Some((preview_src, win_start, win_end)) = matched.preview else {
        return Ok(None);
    };
    Ok(Some((
        preview_src,
        SourcePreviewView {
            start_line: Some(win_start),
            end_line: Some(win_end),
            body_lines: Some(win_end.saturating_sub(win_start) + 1),
            has_more: false,
            ..SourcePreviewView::default()
        },
    )))
}

/// Searches and adds indexed signatures and bounded navigation previews in page order.
#[cfg(any(test, feature = "test-support"))]
pub fn search_results_with_navigation(
    conn: &Connection,
    root: &Path,
    pattern: &str,
    options: &SearchOptions<'_>,
    include_preview: bool,
    include_pulse: bool,
) -> Result<SearchNodesResult> {
    search_code_with_navigation(
        conn,
        root,
        pattern,
        options,
        include_preview,
        include_pulse,
        None,
    )
}

fn build_navigation_hit(
    hit: TypedSearchHit,
    detail: Detail,
    metadata: &HashMap<String, IndexedNodeMetadata>,
    caller_counts: Option<&HashMap<String, u64>>,
    markdown: &str,
    signature_char_limit: usize,
) -> SearchBucketHitView {
    let inbound_callers = caller_counts.map(|counts| counts.get(&hit.id).copied().unwrap_or(0));
    let IndexedNodeMetadata {
        signature,
        is_test,
        docstring,
    } = metadata.get(&hit.id).cloned().unwrap_or_default();
    let hit_id = hit.id.clone();
    let mut item = hit.into_bucket_hit(detail, inbound_callers);
    if let Some(is_test) = is_test {
        let class = if item.language.as_deref() == Some(markdown) {
            SymbolClassification::Documentation
        } else if is_test {
            SymbolClassification::Test
        } else {
            SymbolClassification::Production
        };
        item.is_test = Some(is_test);
        item.classification = Some(class.as_str().to_owned());
    }
    item.signature = signature.map(|value| bounded_signature(&value, signature_char_limit));
    item.inspect_selector = Some(SearchInspectSelectorView {
        selector: hit_id,
        show_source: true,
    });
    item.docstring_first_sentence = docstring.as_deref().and_then(first_docstring_sentence);
    item
}

fn attach_navigation_preview(
    conn: &Connection,
    sources: &mut SearchSourceCache<'_>,
    item: &mut SearchBucketHitView,
    matched_window: Option<(String, SourcePreviewView)>,
    preview_bytes: usize,
) {
    if let Some((preview_src, preview_meta)) = matched_window {
        item.source = Some(preview_src);
        item.source_preview = Some(preview_meta);
    } else if item.kind.as_deref() != Some("file") {
        let (
            Some(id),
            Some(kind),
            Some(name),
            Some(qualname),
            Some(path),
            Some(line),
            Some(end_line),
        ) = (
            item.id.clone(),
            item.kind.clone(),
            item.name.clone(),
            item.qualname.clone(),
            item.path.clone(),
            item.line.and_then(|v| i64::try_from(v).ok()),
            item.end_line.and_then(|v| i64::try_from(v).ok()),
        )
        else {
            return;
        };
        let node = CodeNodeRefView {
            node_id: None,
            id,
            kind,
            name,
            qualname,
            path_id: None,
            path,
            line,
            end_line: Some(end_line),
            is_test: None,
            language: item.language.clone(),
            generated: None,
            details: None,
            node_hash: None,
            owner_path_id: None,
        };
        if let Some(text) = sources.read(&node.path) {
            let options = SourceOptions {
                enabled: true,
                leading_lines: 5,
                max_body_lines: 15,
                offset: 0,
            };
            if let Ok((source, preview)) =
                // allow-discard: optional source preview omitted when unavailable
                source_preview(conn, &node, text, &options, preview_bytes)
            {
                item.source = Some(source);
                item.source_preview = Some(preview);
            }
        }
    }
}

pub(crate) type CoveringTestsFn =
    dyn Fn(&Connection, &str, &QueryOptions) -> Result<TestsQueryView>;

pub(crate) fn search_code_with_navigation(
    conn: &Connection,
    root: &Path,
    pattern: &str,
    options: &SearchOptions<'_>,
    include_preview: bool,
    include_pulse: bool,
    covering_tests_fn: Option<&CoveringTestsFn>,
) -> Result<SearchNodesResult> {
    const SIGNATURE_CHAR_LIMIT: usize = 512;
    const PREVIEW_HIT_LIMIT: usize = 3;
    const PREVIEW_BYTES_PER_HIT: usize = 4096;

    let (pattern, mut page) = search_typed_with_graph(conn, pattern, options, include_pulse)?;
    let has_small_total = page
        .total
        .is_some_and(|total| total <= PREVIEW_HIT_LIMIT as u64);
    if page.items.is_empty() {
        return Ok(SearchNodesResult {
            pattern,
            nodes: page.into_bucket_page(Vec::new()),
        });
    }

    let mut sources = SearchSourceCache::new(conn, root);
    let ids: Vec<&str> = page.items.iter().map(|hit| hit.id.as_str()).collect();
    let metadata = indexed_node_metadata(conn, &ids)?;
    let caller_counts = if !options.exact && include_pulse {
        batched_inbound_caller_counts(conn, &ids).ok() // allow-discard: caller counts are optional pulse enrichment
    } else {
        None
    };

    let detail = options.page.detail;
    let previews_enabled = include_preview || has_small_total;
    let markdown = LanguageId::Markdown.as_str();
    let raw_hits = std::mem::take(&mut page.items);
    let mut rendered_items = Vec::with_capacity(raw_hits.len());
    for (index, hit) in raw_hits.into_iter().enumerate() {
        let mut item = build_navigation_hit(
            hit,
            detail,
            &metadata,
            caller_counts.as_ref(),
            markdown,
            SIGNATURE_CHAR_LIMIT,
        );
        let is_indexed_text = item.match_reason.as_deref() == Some("indexed_text");
        let is_markdown = item.language.as_deref() == Some(markdown);
        let matched_window = if is_indexed_text && !is_markdown && !pattern.is_empty() {
            apply_indexed_text_match_preview(
                &mut sources,
                &mut item,
                &pattern,
                previews_enabled,
                PREVIEW_BYTES_PER_HIT,
            )?
        } else {
            None
        };
        if index == 0 && !options.exact && include_pulse {
            item.graph_pulse = item
                .id
                .as_deref()
                .map(|id| search_graph_pulse(conn, id, covering_tests_fn));
        }
        if previews_enabled && index < PREVIEW_HIT_LIMIT {
            attach_navigation_preview(
                conn,
                &mut sources,
                &mut item,
                matched_window,
                PREVIEW_BYTES_PER_HIT,
            );
        }
        rendered_items.push(item);
    }
    Ok(SearchNodesResult {
        pattern,
        nodes: page.into_bucket_page(rendered_items),
    })
}

fn search_graph_pulse(
    conn: &Connection,
    id: &str,
    covering_tests_fn: Option<&CoveringTestsFn>,
) -> SearchGraphPulseView {
    let callers = match direct_call_summary(conn, id, true, 3) {
        Ok(summary) => SearchPulseCallersView {
            count: Some(summary.count),
            occurrences: Some(summary.occurrences),
            preview: summary.preview,
            ..SearchPulseCallersView::default()
        },
        Err(_) => SearchPulseCallersView {
            availability: Some("unavailable".to_owned()),
            cause: Some("caller relationships exceeded the indexed query budget".to_owned()),
            ..SearchPulseCallersView::default()
        },
    };
    let implementations = (|| -> Result<usize> {
        let budget = QueryBudget::inherit_or(
            conn,
            acdd_core::contracts::limits::QueryBudgetClass::Interactive,
        );
        let count = conn
            .query_row(
                &format!(
                    "SELECT count(*) FROM edges WHERE kind='{}' AND (src_hash=?1 OR dst_hash=?1)",
                    EdgeKind::Implements.as_str(),
                ),
                [stable_hash64(id)],
                |row| row.get::<_, usize>(0),
            )
            .map_err(|e| budget.classify_err(e.into()))?;
        budget.check()?;
        Ok(count)
    })()
    .map(|count| SearchPulseImplView {
        availability: "available".to_owned(),
        cause: None,
        count: Some(count),
    })
    .unwrap_or_else(|_| SearchPulseImplView {
        availability: "unavailable".to_owned(),
        cause: Some(
            "implementation relationships are unavailable within the indexed query budget"
                .to_owned(),
        ),
        count: None,
    });

    let covering_tests = covering_tests_fn
        .and_then(|f| {
            QueryOptions::resolve(
                &ResponsePolicy::default(),
                Some(3),
                0,
                Some(Detail::Compact),
                None,
            )
            .map_err(anyhow::Error::from)
            .and_then(|page| f(conn, id, &page))
            .ok()
        })
        .map(|result| SearchPulseCoveringTestsView {
            availability: "available".to_owned(),
            cause: None,
            discovery_method: Some(result.discovery_method),
            total: Some(result.nodes.total),
            items: result.nodes.items,
            unresolved_references: Some(result.unresolved_references),
        })
        .unwrap_or_else(|| SearchPulseCoveringTestsView {
            availability: "unavailable".to_owned(),
            cause: Some(
                "test relationships are unavailable within the indexed query budget".to_owned(),
            ),
            discovery_method: None,
            total: None,
            items: Vec::new(),
            unresolved_references: None,
        });

    SearchGraphPulseView {
        availability: "available".to_owned(),
        callers: Some(callers),
        implementations: Some(implementations),
        covering_tests: Some(covering_tests),
    }
}
