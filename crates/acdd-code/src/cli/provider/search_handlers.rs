//! Search, AST grep, and `get_doc` RPC handlers delegating to canonical `acdd_code` owners.

use super::codec::{decode_typed, open_reader, rpc_schema_err, storage_err};
use acdd_code::store::reader::DocSearchOptions;
use acdd_code::store::symbols::{FederatedSearch, SearchOptions, SearchScope};
use acdd_core::errors::AcddError;
use acdd_core::ports::code_client::{
    AstGrepHitView, AstGrepMatchesPageView, AstGrepResultView, CodeDocDetail, CodeResponse,
    CodeSearchScope, DocResultView, NodeDetailsView, SearchBucketHitView, SearchBucketPageView,
    SearchGraphPulseView, SearchHitView, SearchInspectSelectorView, SearchResultView,
};
use acdd_core::response::{Detail, QueryOptions, SymbolClassification};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

/// Borrowed arguments unpacked from `CodeRequest::Search`.
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors CodeRequest::Search wire fields verbatim"
)]
pub(super) struct SearchArgs<'a> {
    pub query: &'a str,
    pub scope: CodeSearchScope,
    pub path: Option<&'a str>,
    pub kind: Option<&'a str>,
    pub limit: Option<usize>,
    pub exact: bool,
    pub offset: Option<usize>,
    pub generation: Option<&'a str>,
    pub detail: Option<&'a str>,
    pub scope_name: Option<&'a str>,
    pub include_preview: bool,
    pub classification: Option<&'a str>,
    pub include_pulse: bool,
    pub include_excerpt: bool,
    pub doc_type: Option<&'a str>,
}

fn de_opt_bool_or_int<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum BoolOrInt {
        Bool(bool),
        Int(i64),
    }
    Ok(
        Option::<BoolOrInt>::deserialize(deserializer)?.map(|v| match v {
            BoolOrInt::Bool(b) => b,
            BoolOrInt::Int(n) => n != 0,
        }),
    )
}

#[derive(Deserialize)]
struct RawBucketHit {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    qualname: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    line: Option<usize>,
    #[serde(default)]
    end_line: Option<usize>,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default)]
    snippet: Option<String>,
    #[serde(default, deserialize_with = "de_opt_bool_or_int")]
    is_test: Option<bool>,
    #[serde(default)]
    classification: Option<String>,
    #[serde(default)]
    docstring_first_sentence: Option<String>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    inspect_selector: Option<SearchInspectSelectorView>,
    #[serde(default)]
    details: Option<NodeDetailsView>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    source_preview: Option<acdd_core::ports::code_client::common::SourcePreviewView>,
    #[serde(default)]
    source_error: Option<String>,
    #[serde(default)]
    match_reason: Option<String>,
    #[serde(default)]
    match_snippet: Option<String>,
    #[serde(default)]
    inbound_callers: Option<u64>,
    #[serde(default)]
    graph_pulse: Option<SearchGraphPulseView>,
    #[serde(default, rename = "doc_id")]
    doc_key: Option<String>,
    #[serde(default)]
    doc_type: Option<String>,
    #[serde(default)]
    section_title: Option<String>,
    #[serde(default)]
    excerpt: Option<String>,
    #[serde(default, rename = "rule_id")]
    rule_key: Option<String>,
    #[serde(default)]
    rule: Option<String>,
    #[serde(default)]
    severity: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    key: Option<String>,
}

#[derive(Deserialize)]
struct RawBucketPage {
    #[serde(default)]
    total: Option<u64>,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    limit: usize,
    #[serde(default)]
    has_more: bool,
    #[serde(default)]
    next_offset: Option<usize>,
    #[serde(default)]
    generation: Option<String>,
    #[serde(default)]
    items: Vec<RawBucketHit>,
}

#[derive(Deserialize)]
struct RawFederatedSearch {
    #[serde(default)]
    nodes: Option<RawBucketPage>,
    #[serde(default)]
    docs: Option<RawBucketPage>,
    #[serde(default)]
    rules: Option<RawBucketPage>,
    #[serde(default)]
    config: Option<RawBucketPage>,
}

fn parse_search_detail(raw: Option<&str>) -> Result<Option<Detail>, AcddError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) if s.eq_ignore_ascii_case("compact") => Ok(Some(Detail::Compact)),
        Some(s) if s.eq_ignore_ascii_case("full") => Ok(Some(Detail::Full)),
        Some(other) => Err(rpc_schema_err(format!(
            "unsupported search detail '{other}'; expected 'compact' or 'full'"
        ))),
    }
}

fn resolve_federated_scope(
    scope: CodeSearchScope,
    scope_name: Option<&str>,
) -> Result<SearchScope, AcddError> {
    if let Some(raw) = scope_name.map(str::trim).filter(|s| !s.is_empty()) {
        return raw
            .parse::<SearchScope>()
            .map_err(|e| rpc_schema_err(e.to_string()));
    }
    Ok(match scope {
        CodeSearchScope::All => SearchScope::All,
        CodeSearchScope::Code => SearchScope::Code,
        CodeSearchScope::Docs => SearchScope::Docs,
    })
}

fn convert_bucket(raw: RawBucketPage, ensure_node_details: bool) -> SearchBucketPageView {
    SearchBucketPageView {
        total: raw.total.unwrap_or(0),
        offset: raw.offset,
        limit: raw.limit,
        has_more: raw.has_more,
        next_offset: raw.next_offset,
        generation: raw.generation,
        items: raw
            .items
            .into_iter()
            .map(|h| SearchBucketHitView {
                id: h.id,
                kind: h.kind,
                name: h.name,
                qualname: h.qualname,
                path: h.path,
                line: h.line,
                end_line: h.end_line,
                signature: h.signature,
                snippet: h.snippet,
                is_test: h.is_test,
                classification: h.classification,
                docstring_first_sentence: h.docstring_first_sentence,
                language: h.language,
                inspect_selector: h.inspect_selector,
                details: if ensure_node_details {
                    h.details.or_else(|| Some(NodeDetailsView::default()))
                } else {
                    h.details
                },
                source: h.source,
                source_preview: h.source_preview,
                source_error: h.source_error,
                match_reason: h.match_reason,
                match_snippet: h.match_snippet,
                inbound_callers: h.inbound_callers,
                graph_pulse: h.graph_pulse,
                doc_key: h.doc_key,
                doc_type: h.doc_type,
                section_title: h.section_title,
                excerpt: h.excerpt,
                rule_key: h.rule_key,
                severity: h.severity,
                message: h.message.or(h.rule),
                key: h.key,
            })
            .collect(),
    }
}

fn push_flat_matches(out: &mut Vec<SearchHitView>, bucket: Option<&SearchBucketPageView>) {
    let Some(page) = bucket else {
        return;
    };
    for h in &page.items {
        let kind = h
            .kind
            .clone()
            .or_else(|| h.doc_type.clone())
            .unwrap_or_default();
        let name = h
            .name
            .clone()
            .or_else(|| h.section_title.clone())
            .or_else(|| h.rule_key.clone())
            .or_else(|| h.id.clone())
            .or_else(|| h.key.clone())
            .unwrap_or_default();
        let snippet = h
            .snippet
            .clone()
            .or_else(|| h.signature.clone())
            .or_else(|| h.excerpt.clone())
            .or_else(|| h.message.clone())
            .unwrap_or_default();
        out.push(SearchHitView {
            path: h.path.clone().unwrap_or_default(),
            line: h.line.unwrap_or(0),
            kind,
            name,
            snippet,
        });
    }
}

pub(super) fn handle_search(
    root: &Path,
    db: &Path,
    args: SearchArgs<'_>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let (adapter, loaded_lint_cfg) = acdd_code::scanner::load_workspace(root, None)?;
    let fed_scope = resolve_federated_scope(args.scope, args.scope_name)?;
    let detail = parse_search_detail(args.detail)?;
    let page = QueryOptions::resolve(
        &adapter.response,
        args.limit,
        args.offset.unwrap_or(0),
        detail,
        args.generation.map(str::to_owned),
    )?;
    let lint_cfg = if matches!(
        fed_scope,
        SearchScope::Rules | SearchScope::Config | SearchScope::All
    ) {
        Some(loaded_lint_cfg)
    } else {
        None
    };
    let classification = match args.classification.map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(raw) => Some(
            raw.parse::<SymbolClassification>()
                .map_err(|e| rpc_schema_err(e.to_string()))?,
        ),
    };
    let doc_search_bucket = || -> Result<SearchBucketPageView, AcddError> {
        #[derive(Deserialize)]
        struct RawDocSearch {
            sections: RawBucketPage,
        }
        let raw_docs = reader
            .search_docs_with_options(
                args.query,
                &DocSearchOptions {
                    doc_type: args.doc_type,
                    component: args.path,
                    include_excerpt: args.include_excerpt,
                    page: &page,
                },
            )
            .map_err(storage_err)?;
        let decoded: RawDocSearch = decode_typed(raw_docs, "search docs")?;
        Ok(convert_bucket(decoded.sections, false))
    };

    if matches!(fed_scope, SearchScope::Docs) {
        if let Some(p) = args.path.map(str::trim).filter(|s| !s.is_empty()) {
            if acdd_core::path_policy::normalize_rel_path(p).is_none() {
                return Err(rpc_schema_err(format!("invalid search path '{p}'")));
            }
        }
        let sections = doc_search_bucket()?;
        let generation = sections
            .generation
            .clone()
            .filter(|g| !g.is_empty())
            .unwrap_or_else(|| reader.generation(&page).unwrap_or_default());
        let total = sections.total;
        let mut matches = Vec::new();
        push_flat_matches(&mut matches, Some(&sections));
        return Ok(CodeResponse::Search(SearchResultView {
            generation,
            total,
            matches,
            nodes: None,
            docs: Some(sections.clone()),
            sections: Some(sections),
            rules: None,
            config: None,
        }));
    }

    let raw = reader
        .search_federated(
            root,
            args.query,
            &SearchOptions {
                kind: args.kind,
                classification,
                path: args.path,
                include_docs: matches!(fed_scope, SearchScope::All),
                exact: args.exact,
                page: &page,
            },
            &FederatedSearch {
                scope: fed_scope,
                include_preview: args.include_preview,
                include_pulse: args.include_pulse,
                lint: lint_cfg.as_ref(),
            },
        )
        .map_err(storage_err)?;
    let decoded: RawFederatedSearch = decode_typed(raw, "search federated")?;
    let full_detail = page.detail == Detail::Full;
    let nodes = decoded.nodes.map(|b| convert_bucket(b, full_detail));
    let docs = if matches!(fed_scope, SearchScope::All)
        && (args.include_excerpt || args.doc_type.is_some())
    {
        Some(doc_search_bucket()?)
    } else {
        decoded.docs.map(|b| convert_bucket(b, false))
    };
    let rules = decoded.rules.map(|b| convert_bucket(b, false));
    let config = decoded.config.map(|b| convert_bucket(b, false));

    let generation = [
        nodes.as_ref(),
        docs.as_ref(),
        rules.as_ref(),
        config.as_ref(),
    ]
    .into_iter()
    .flatten()
    .find_map(|b| b.generation.clone().filter(|g| !g.is_empty()))
    .unwrap_or_else(|| reader.generation(&page).unwrap_or_default());

    let total = [
        nodes.as_ref(),
        docs.as_ref(),
        rules.as_ref(),
        config.as_ref(),
    ]
    .into_iter()
    .flatten()
    .map(|b| b.total)
    .sum();

    let mut matches = Vec::new();
    push_flat_matches(&mut matches, nodes.as_ref());
    push_flat_matches(&mut matches, docs.as_ref());
    push_flat_matches(&mut matches, rules.as_ref());
    push_flat_matches(&mut matches, config.as_ref());

    Ok(CodeResponse::Search(SearchResultView {
        generation,
        total,
        matches,
        nodes,
        docs,
        sections: None,
        rules,
        config,
    }))
}

#[expect(
    clippy::too_many_arguments,
    reason = "mirrors CodeRequest::AstGrep wire fields"
)]
pub(super) fn handle_ast_grep(
    root: &Path,
    db: &Path,
    pattern: &str,
    language: Option<&str>,
    path: Option<&str>,
    limit: Option<usize>,
    offset: Option<usize>,
    generation: Option<&str>,
) -> Result<CodeResponse, AcddError> {
    let (adapter, _) = acdd_code::scanner::load_workspace(root, None)?;
    let reader = open_reader(db, root)?;
    let langs = reader
        .resolve_ast_languages(root, &adapter, pattern, language, path)
        .map_err(storage_err)?;
    let lang_refs: Vec<&str> = langs.iter().map(String::as_str).collect();
    let page = QueryOptions::resolve(
        &adapter.response,
        limit,
        offset.unwrap_or(0),
        None,
        generation.map(str::to_owned),
    )?;
    let raw = reader
        .search_paged_languages_with_adapter(root, &adapter, pattern, &lang_refs, path, &page)
        .map_err(storage_err)?;
    #[derive(Deserialize)]
    struct RawAstMatch {
        path: String,
        line: usize,
        #[serde(default)]
        end_line: Option<usize>,
        #[serde(default)]
        text: String,
        #[serde(default)]
        captures: BTreeMap<String, String>,
    }
    #[derive(Deserialize)]
    struct RawAstMatches {
        #[serde(default)]
        total: Option<u64>,
        #[serde(default)]
        total_status: Option<String>,
        #[serde(default)]
        offset: usize,
        #[serde(default)]
        limit: usize,
        #[serde(default)]
        has_more: bool,
        #[serde(default)]
        next_offset: Option<usize>,
        #[serde(default)]
        computation_truncated: Option<bool>,
        #[serde(default)]
        continuation_hint: Option<String>,
        #[serde(default)]
        generation: String,
        items: Vec<RawAstMatch>,
    }
    #[derive(Deserialize)]
    struct RawAstPage {
        #[serde(default)]
        language: Option<String>,
        #[serde(default)]
        generation: String,
        #[serde(default)]
        matches: Option<RawAstMatches>,
        #[serde(default)]
        diagnostic: Option<acdd_core::ports::code_client::AstGrepDiagnosticView>,
    }
    let p: RawAstPage = decode_typed(raw, "ast_grep")?;
    if let Some(diagnostic) = p.diagnostic {
        return Ok(CodeResponse::AstGrep(AstGrepResultView {
            language: diagnostic.language.clone(),
            generation: p.generation,
            matches: None,
            diagnostic: Some(diagnostic),
        }));
    }
    let m_page = p
        .matches
        .ok_or_else(|| rpc_schema_err("ast_grep response missing both matches and diagnostic"))?;
    let resolved_lang = p
        .language
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| langs.join(", "));
    let top_gen = if p.generation.is_empty() {
        m_page.generation.clone()
    } else {
        p.generation
    };
    Ok(CodeResponse::AstGrep(AstGrepResultView {
        language: resolved_lang,
        generation: top_gen,
        matches: Some(AstGrepMatchesPageView {
            total: m_page.total,
            total_status: m_page.total_status,
            offset: m_page.offset,
            limit: m_page.limit,
            has_more: m_page.has_more,
            next_offset: m_page.next_offset,
            computation_truncated: m_page.computation_truncated,
            continuation_hint: m_page.continuation_hint,
            generation: m_page.generation,
            items: m_page
                .items
                .into_iter()
                .map(|m| AstGrepHitView {
                    path: m.path,
                    line: m.line,
                    end_line: m.end_line,
                    text: m.text,
                    captures: m.captures,
                })
                .collect(),
        }),
        diagnostic: None,
    }))
}

pub(super) struct GetDocArgs<'a> {
    pub target: &'a str,
    pub section: Option<&'a str>,
    pub detail: CodeDocDetail,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub generation: Option<&'a str>,
    pub include_candidates: bool,
}

pub(super) fn handle_get_doc(
    root: &Path,
    db: &Path,
    args: GetDocArgs<'_>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let (adapter, _) = acdd_code::scanner::load_workspace(root, None)?;
    let q_detail = match args.detail {
        CodeDocDetail::Compact => Detail::Compact,
        CodeDocDetail::Full => Detail::Full,
    };
    let page = QueryOptions::resolve(
        &adapter.response,
        args.limit,
        args.offset.unwrap_or(0),
        Some(q_detail),
        args.generation.map(str::to_owned),
    )?;
    let raw = reader
        .get_doc_paged(args.target, args.section, args.include_candidates, &page)
        .map_err(storage_err)?;
    #[derive(Deserialize)]
    struct RawDocFull {
        sections: acdd_core::ports::code_client::DocPageView<
            acdd_core::ports::code_client::DocSectionItemView,
        >,
        #[serde(default)]
        cites_doc: Option<
            acdd_core::ports::code_client::DocPageView<
                acdd_core::ports::code_client::DocEdgeItemView,
            >,
        >,
        #[serde(default)]
        cited_by_doc: Option<
            acdd_core::ports::code_client::DocPageView<
                acdd_core::ports::code_client::DocEdgeItemView,
            >,
        >,
        #[serde(default)]
        referenced_symbols: Option<
            acdd_core::ports::code_client::DocPageView<
                acdd_core::ports::code_client::DocRefSymbolView,
            >,
        >,
        #[serde(default)]
        referenced_symbol_candidates: Option<acdd_core::ports::code_client::DocRefCandidatesView>,
    }
    let doc: RawDocFull = decode_typed(raw, "get_doc")?;
    let first = doc.sections.items.first();
    let path = first
        .and_then(|s| s.path.as_deref())
        .filter(|p| !p.is_empty())
        .unwrap_or(args.target)
        .to_owned();
    let title = first
        .and_then(|s| s.section_title.clone())
        .unwrap_or_default();
    let truncated = doc.sections.has_more;
    Ok(CodeResponse::GetDoc(DocResultView {
        path,
        title,
        content: String::new(),
        truncated,
        sections: Some(doc.sections),
        cites_doc: doc.cites_doc,
        cited_by_doc: doc.cited_by_doc,
        referenced_symbols: doc.referenced_symbols,
        referenced_symbol_candidates: doc.referenced_symbol_candidates,
    }))
}
