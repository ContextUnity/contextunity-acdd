use super::preview::{resolve_source_preview, SourcePreviewMode};
use super::types::{InspectOptions, SymbolExplainOptions, SymbolSnippet};
use crate::languages::types::path_separators;
use crate::models::{
    details::NodeDetailKey,
    stable_hash64,
    tags::{EdgeKind, NodeKind},
};
use crate::store::paging;
use crate::store::reader::{
    inspect as reader_inspect, selectors::select_detail_with_path, sql::QueryBudget,
    types as reader_types,
};
use acdd_core::contracts::facts;
use acdd_core::ports::code_client::common::{
    AnalysisGapView, CodeNodeRefView, CodePageView, GoverningInvariantsView,
};
use acdd_core::ports::code_client::nav::{
    CallDirectionSummaryView, DocumentedInRowView, ExplainImplementedView, ExplainImplementorView,
    ExplainResultView, InspectResultView, SymbolCallsSummaryView, SymbolContainerView,
    SymbolMethodSummaryView, SymbolSummaryView,
};
use acdd_core::response::{CoverageOptions, Detail, QueryOptions, SourceOptions};
use anyhow::{Context, Result};
use rusqlite::{Connection, Row};
use std::path::Path;

pub(crate) type GoverningInvariantsFn =
    dyn Fn(&Connection, &str) -> Result<GoverningInvariantsView>;

/// Inspects a symbol with path scoping and presentation options.
#[cfg(any(test, feature = "test-support"))]
pub fn inspect_with_path_options(
    conn: &Connection,
    root: &Path,
    selector: &str,
    path: Option<&str>,
    options: &InspectOptions<'_>,
) -> Result<InspectResultView> {
    inspect_with_path_options_inner(conn, root, selector, path, options, None)
}

pub(crate) fn inspect_with_path_options_inner(
    conn: &Connection,
    root: &Path,
    selector: &str,
    path: Option<&str>,
    options: &InspectOptions<'_>,
    governing_invariants_fn: Option<&GoverningInvariantsFn>,
) -> Result<InspectResultView> {
    let mut result = inspect_paged_response_inner(
        conn,
        selector,
        path,
        options.show_doc,
        options.page,
        options.coverage,
        governing_invariants_fn,
    )?;
    let (source, source_preview) = resolve_source_preview(
        conn,
        root,
        &result.node,
        options.source,
        options.page,
        SourcePreviewMode::Configured,
    )?;
    result.source = source;
    result.source_preview = source_preview;
    Ok(result)
}

/// Pages symbol snippet matches bounded by response byte budget.
pub fn snippet_paged_with_response_budget(
    conn: &Connection,
    root: &Path,
    selector: &str,
    path: Option<&str>,
    source: &SourceOptions,
    options: &QueryOptions,
    response_bytes: usize,
) -> Result<SymbolSnippet> {
    let mode = SourcePreviewMode::CompleteSymbol { response_bytes };
    snippet_paged_with_mode(conn, root, selector, path, source, options, mode)
}

fn snippet_paged_with_mode(
    conn: &Connection,
    root: &Path,
    selector: &str,
    path: Option<&str>,
    source: &SourceOptions,
    options: &QueryOptions,
    mode: SourcePreviewMode,
) -> Result<SymbolSnippet> {
    let generation = paging::generation(conn, options)?;
    let node = select_detail_with_path(conn, selector, path, options.detail)?;
    let (source, source_preview) =
        resolve_source_preview(conn, root, &node, source, options, mode)?;
    Ok(SymbolSnippet {
        node,
        generation,
        source,
        source_preview,
        header: None,
    })
}

/// Explains incoming/outgoing symbol relations with path scoping.
pub fn explain_with_path_options(
    conn: &Connection,
    root: &Path,
    selector: &str,
    path: Option<&str>,
    options: &SymbolExplainOptions<'_>,
) -> Result<ExplainResultView> {
    let mut result =
        explain_paged_response(conn, selector, path, &options.explain, options.coverage)?;
    let (source, source_preview) = resolve_source_preview(
        conn,
        root,
        &result.node,
        options.source,
        options.explain.page,
        SourcePreviewMode::Configured,
    )?;
    result.source = source;
    result.source_preview = source_preview;
    Ok(result)
}

pub(crate) fn inspect_paged_response(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    show_doc: bool,
    options: &QueryOptions,
    coverage: CoverageOptions,
) -> Result<InspectResultView> {
    inspect_paged_response_inner(conn, selector, path, show_doc, options, coverage, None)
}

pub(crate) fn inspect_paged_response_inner(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    show_doc: bool,
    options: &QueryOptions,
    coverage: CoverageOptions,
    governing_invariants_fn: Option<&GoverningInvariantsFn>,
) -> Result<InspectResultView> {
    let base = if coverage.include_coverage {
        reader_inspect::inspect_paged_with_path(conn, selector, path, show_doc, options)?
    } else {
        inspect_without_coverage(conn, selector, path, show_doc, options)?
    };
    let documented_in = paging::query_typed_page(
        conn,
        &format!(
            "SELECT d.doc_id,d.path,d.section_title,d.doc_type,n.line doc_line,e.line FROM edges e JOIN nodes n ON n.node_hash=e.dst_hash JOIN doc_sections d ON d.doc_id=n.id WHERE e.kind='{}' AND e.src_hash=?1 ORDER BY d.path,d.doc_id,e.line",
            EdgeKind::ReferencesDoc.as_str(),
        ),
        &[&stable_hash64(&base.node.id)],
        options,
        |row, start| {
            Ok(DocumentedInRowView {
                doc_key: row.get(start)?,
                path: row.get(start + 1)?,
                section_title: row.get(start + 2)?,
                doc_type: row.get(start + 3)?,
                doc_line: row.get(start + 4)?,
                line: row.get(start + 5)?,
            })
        },
    )?;
    let governing_invariants = match governing_invariants_fn {
        Some(f) => f(conn, &base.node.id)?,
        None => GoverningInvariantsView {
            direct: Vec::new(),
            omitted_direct: 0,
            transitive_ids: Vec::new(),
            omitted_transitive: 0,
            omitted_sources: Vec::new(),
        },
    };
    let analysis_gaps = query_analysis_gaps(conn, &base.node, options)?;
    let summary = (options.detail == Detail::Compact)
        .then(|| compact_summary(conn, &base.node))
        .transpose()?;
    Ok(InspectResultView {
        generation: base.generation,
        node: base.node,
        documents: base.documents,
        documented_in,
        governing_invariants,
        analysis_gaps,
        coverage: if coverage.include_coverage {
            base.coverage
        } else {
            None
        },
        summary,
        source: None,
        source_preview: None,
    })
}

pub(crate) fn explain_paged_response(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    explain: &reader_types::ExplainOptions<'_>,
    coverage: CoverageOptions,
) -> Result<ExplainResultView> {
    let base = if coverage.include_coverage {
        reader_inspect::explain_with_path_options(conn, selector, path, explain)?
    } else {
        explain_without_coverage(conn, selector, path, explain)?
    };
    let node_hash = stable_hash64(&base.node.id);
    let implementors = query_hierarchy_edges(conn, node_hash, "src_hash", "dst_hash", |row| {
        Ok(ExplainImplementorView {
            src_symbol: row.get(0)?,
            kind: row.get(1)?,
            path: row.get(2)?,
            line: row.get(3)?,
            evidence: row.get(4)?,
            name: row.get(5)?,
            node_kind: row.get(6)?,
        })
    })?;
    let implements = query_hierarchy_edges(conn, node_hash, "dst_hash", "src_hash", |row| {
        Ok(ExplainImplementedView {
            dst_symbol: row.get(0)?,
            kind: row.get(1)?,
            path: row.get(2)?,
            line: row.get(3)?,
            evidence: row.get(4)?,
            name: row.get(5)?,
            node_kind: row.get(6)?,
        })
    })?;
    let analysis_gaps = query_analysis_gaps(conn, &base.node, explain.page)?;
    let summary = (explain.page.detail == Detail::Compact)
        .then(|| compact_summary(conn, &base.node))
        .transpose()?;
    Ok(ExplainResultView {
        generation: base.generation,
        direction: base.direction,
        node: base.node,
        documents: base.documents,
        incoming: base.incoming,
        outgoing: base.outgoing,
        summary,
        analysis_gaps,
        coverage: if coverage.include_coverage {
            base.coverage
        } else {
            None
        },
        implementors,
        implements,
        source: None,
        source_preview: None,
        relations: Vec::new(),
    })
}

fn query_hierarchy_edges<T>(
    conn: &Connection,
    node_hash: i64,
    join_col: &str,
    filter_col: &str,
    map_row: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    paging::query_typed_rows(
        conn,
        &format!(
            "SELECT n.id,e.kind,p.path,e.line,v.evidence,n.name,n.kind AS node_kind \
             FROM edges e JOIN nodes n ON n.node_hash=e.{join_col} \
             JOIN path_dictionary p ON p.path_id=e.path_id \
             JOIN coverage_evidence v ON v.evidence_id=e.evidence_id \
             WHERE e.{filter_col}=?1 AND e.kind IN('{implements}','{overrides}','{extends}') \
             ORDER BY p.path,e.line",
            implements = EdgeKind::Implements.as_str(),
            overrides = EdgeKind::Overrides.as_str(),
            extends = EdgeKind::Extends.as_str(),
        ),
        &[&node_hash],
        50,
        map_row,
    )
}

fn query_analysis_gaps(
    conn: &Connection,
    node: &CodeNodeRefView,
    options: &QueryOptions,
) -> Result<CodePageView<AnalysisGapView>> {
    let end = node.end_line.context("invalid selected end line")?;
    paging::query_typed_page(
        conn,
        &format!(
            "SELECT p.path,c.line,x.expression AS reason,v.evidence,?4 AS scope_symbol \
         FROM resolution_coverage c \
         JOIN path_dictionary p ON p.path_id=c.path_id \
         JOIN coverage_expressions x ON x.expression_id=c.expression_id \
         JOIN coverage_evidence v ON v.evidence_id=c.evidence_id \
         WHERE c.path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) \
           AND c.line BETWEEN ?2 AND ?3 \
           AND x.expression IN ('{}','{}') \
         ORDER BY c.line,x.expression,v.evidence",
            facts::TRAIT_OBJECT_DISPATCH_MARKER,
            facts::MACRO_EXPANSION_NOT_ANALYZED_MARKER
        ),
        &[&node.path, &node.line, &end, &node.id],
        options,
        |row, start| {
            Ok(AnalysisGapView {
                path: row.get(start)?,
                line: row.get(start + 1)?,
                reason: row.get(start + 2)?,
                evidence: row.get(start + 3)?,
                scope_symbol: row.get(start + 4)?,
            })
        },
    )
}

fn inspect_without_coverage(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    show_doc: bool,
    options: &QueryOptions,
) -> Result<reader_inspect::InspectBase> {
    let generation = paging::generation(conn, options)?;
    let node = select_detail_with_path(conn, selector, path, options.detail)?;
    let documents = reader_inspect::load_inspect_documents(conn, &node.id, show_doc, options)?;
    Ok(reader_inspect::InspectBase {
        node,
        documents,
        coverage: None,
        generation,
    })
}

fn explain_without_coverage(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    explain: &reader_types::ExplainOptions<'_>,
) -> Result<reader_inspect::ExplainBase> {
    let base = inspect_without_coverage(conn, selector, path, explain.show_doc, explain.page)?;
    let node_hash = stable_hash64(&base.node.id);
    let (incoming, outgoing) =
        reader_inspect::load_edge_relations(conn, node_hash, explain.direction, explain.page)?;
    Ok(reader_inspect::ExplainBase {
        generation: base.generation,
        direction: explain.direction.to_wire(),
        node: base.node,
        documents: base.documents,
        incoming,
        outgoing,
        coverage: None,
    })
}

fn decode_container_row(row: &Row<'_>) -> rusqlite::Result<SymbolContainerView> {
    Ok(SymbolContainerView {
        id: row.get(0)?,
        kind: row.get(1)?,
        name: row.get(2)?,
        qualname: row.get(3)?,
        path: row.get(4)?,
        line: row.get(5)?,
    })
}

fn resolve_method_receiver_container(
    conn: &Connection,
    node: &CodeNodeRefView,
    container: Option<&SymbolContainerView>,
    receiver: &str,
) -> Result<Option<SymbolContainerView>> {
    let candidates = paging::query_typed_rows(
        conn,
        &format!(
            "SELECT n.id,n.kind,n.name,n.qualname,p.path,n.line FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path=?1 AND n.name=?2 COLLATE NOCASE AND n.name=?2 COLLATE BINARY AND n.kind IN('{}','{}','{}','record','{}','{}','{}') ORDER BY n.line,n.id LIMIT 101",
            NodeKind::Class.as_str(),
            NodeKind::Enum.as_str(),
            NodeKind::Interface.as_str(),
            NodeKind::Struct.as_str(),
            NodeKind::Trait.as_str(),
            NodeKind::Type.as_str(),
        ),
        &[&node.path, &receiver],
        101,
        decode_container_row,
    )?;
    if candidates.len() == 1 {
        return Ok(candidates.into_iter().next());
    }
    if !(2..=100).contains(&candidates.len()) {
        return Ok(None);
    }
    let method_qualname = node.qualname.as_str();
    let module_qualname = container.and_then(|c| c.qualname.as_deref()).unwrap_or("");
    let mut scoped = candidates
        .into_iter()
        .filter(|candidate| {
            let qualname = candidate.qualname.as_deref().unwrap_or("");
            let impl_owner = !module_qualname.is_empty() && qualname == module_qualname;
            let method_owner = path_separators()
                .iter()
                .any(|separator| method_qualname.starts_with(&format!("{qualname}{separator}")));
            let module_owner = path_separators()
                .iter()
                .any(|separator| qualname == format!("{module_qualname}{separator}{receiver}"));
            impl_owner || method_owner || module_owner
        })
        .collect::<Vec<_>>();
    if scoped.len() > 1 {
        let method_line = u64::try_from(node.line).unwrap_or_default();
        if let Some(nearest_line) = scoped
            .iter()
            .filter_map(|candidate| u64::try_from(candidate.line).ok())
            .map(|line| line.abs_diff(method_line))
            .min()
        {
            scoped.retain(|candidate| {
                u64::try_from(candidate.line)
                    .ok()
                    .is_some_and(|line| line.abs_diff(method_line) == nearest_line)
            });
        }
    }
    Ok((scoped.len() == 1).then(|| scoped.remove(0)))
}

fn compact_summary(conn: &Connection, node: &CodeNodeRefView) -> Result<SymbolSummaryView> {
    const PREVIEW_LIMIT: usize = 5;
    let id = node.id.as_str();
    let (
        signature,
        docstring,
        receiver_type,
        receiver,
        receiver_name,
        is_method,
        is_static,
    ) = conn.query_row(
        &format!(
            "SELECT json_extract(details,'$.{}'),json_extract(details,'$.{}'),json_extract(details,'$.receiver_type.text'),json_extract(details,'$.receiver'),json_extract(details,'$.receiver_name'),json_extract(details,'$.is_method'),json_extract(details,'$.is_static') FROM nodes WHERE id=?1",
            NodeDetailKey::SIGNATURE,
            NodeDetailKey::DOC,
        ),
        [id],
        |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<bool>>(5)?,
                row.get::<_, Option<bool>>(6)?,
            ))
        },
    )?;
    let contains = EdgeKind::Contains.as_str();
    let module = NodeKind::Module.as_str();
    let mut container = paging::query_typed_rows(
        conn,
        &format!(
            "SELECT n.id,n.kind,n.name,n.qualname,p.path,n.line FROM edges e JOIN nodes n ON n.node_hash=e.src_hash JOIN path_dictionary p ON p.path_id=n.path_id WHERE e.dst_hash=?1 AND e.kind='{contains}' ORDER BY CASE WHEN n.kind IN('{module}','file') THEN 1 ELSE 0 END,n.line DESC,n.end_line,n.id LIMIT 1"
        ),
        &[&stable_hash64(id)],
        1,
        decode_container_row,
    )?
    .into_iter()
    .next();
    let receiver = receiver_type.or(receiver);
    let is_method = node.kind == NodeKind::Method.as_str() || is_method.unwrap_or(false);
    let is_type_container = matches!(
        container.as_ref().map(|c| c.kind.as_str()),
        Some(kind)
            if kind == NodeKind::Class.as_str()
                || kind == NodeKind::Enum.as_str()
                || kind == NodeKind::Interface.as_str()
                || kind == "record"
                || kind == NodeKind::Struct.as_str()
                || kind == NodeKind::Trait.as_str()
                || kind == NodeKind::Type.as_str()
    );
    if let Some(receiver) = receiver
        .as_deref()
        .filter(|_| is_method && !is_type_container)
    {
        container = Some(
            resolve_method_receiver_container(conn, node, container.as_ref(), receiver)?
                .unwrap_or_else(|| SymbolContainerView {
                    id: None,
                    kind: "receiver".to_owned(),
                    name: receiver.to_owned(),
                    qualname: None,
                    path: node.path.clone(),
                    line: node.line,
                }),
        );
    }
    let inbound = direct_call_summary(conn, id, true, PREVIEW_LIMIT)?;
    let outbound = direct_call_summary(conn, id, false, PREVIEW_LIMIT)?;
    let method = is_method.then_some(SymbolMethodSummaryView {
        receiver,
        receiver_name,
        is_static,
    });
    Ok(SymbolSummaryView {
        signature,
        docstring,
        container,
        calls: SymbolCallsSummaryView { inbound, outbound },
        method,
    })
}

pub(super) fn direct_call_summary(
    conn: &Connection,
    id: &str,
    inbound: bool,
    preview_limit: usize,
) -> Result<CallDirectionSummaryView> {
    let calls = EdgeKind::Calls.as_str();
    let (filter_col, join_col) = if inbound {
        ("dst_hash", "src_hash")
    } else {
        ("src_hash", "dst_hash")
    };
    let count_sql = format!(
        "SELECT count(*),coalesce(sum(occurrence_count),0) FROM edges WHERE {filter_col}=?1 AND kind='{calls}'"
    );
    let preview_sql = format!(
        "SELECT n.id,n.kind,n.name,n.qualname,p.path,n.line FROM edges e JOIN nodes n ON n.node_hash=e.{join_col} JOIN path_dictionary p ON p.path_id=n.path_id WHERE e.{filter_col}=?1 AND e.kind='{calls}' ORDER BY p.path,n.line,n.id LIMIT ?2"
    );
    let (count, occurrences) = {
        let budget = QueryBudget::inherit_or(
            conn,
            acdd_core::contracts::limits::QueryBudgetClass::Interactive,
        );
        let counts = conn
            .query_row(&count_sql, [stable_hash64(id)], |row| {
                Ok((row.get::<_, u64>(0)?, row.get::<_, u64>(1)?))
            })
            .map_err(|e| budget.classify_err(e.into()))?;
        budget.check()?;
        counts
    };
    let preview = paging::query_typed_rows(
        conn,
        &preview_sql,
        &[&stable_hash64(id), &preview_limit],
        preview_limit,
        |row| {
            Ok(CodeNodeRefView {
                node_id: None,
                id: row.get(0)?,
                kind: row.get(1)?,
                name: row.get(2)?,
                qualname: row.get(3)?,
                path_id: None,
                path: row.get(4)?,
                line: row.get(5)?,
                end_line: None,
                is_test: None,
                language: None,
                generated: None,
                details: None,
                node_hash: None,
                owner_path_id: None,
            })
        },
    )?;
    Ok(CallDirectionSummaryView {
        count,
        occurrences,
        preview,
    })
}
