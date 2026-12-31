//! Search, AST grep, and `get_doc` RPC handlers delegating to canonical `acdd_code` owners.

use super::codec::{decode_typed, open_reader, paged_with_gen, storage_err};
use acdd_code::reader::{acdd_read_tool, ReadConfig, ReadRequest};
use acdd_code::store::reader::DocSearchOptions;
use acdd_code::store::symbols::SearchOptions;
use acdd_core::contracts::model::ReadMode;
use acdd_core::errors::AcddError;
use acdd_core::ports::code_client::{
    AstGrepHitView, AstGrepResultView, CodeDocDetail, CodeResponse, CodeSearchScope, DocResultView,
    SearchHitView, SearchResultView,
};
use acdd_core::response::{Detail, QueryOptions, ResponsePolicy, SourceOptions};
use serde::Deserialize;
use std::path::Path;

pub(super) fn handle_search(
    root: &Path,
    db: &Path,
    query: &str,
    scope: CodeSearchScope,
    path: Option<&str>,
    kind: Option<&str>,
    limit: Option<usize>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let page = paged_with_gen(limit, None, None)?;
    if matches!(scope, CodeSearchScope::Docs) {
        let raw = reader
            .search_docs_with_options(
                query,
                &DocSearchOptions {
                    doc_type: None,
                    component: None,
                    include_excerpt: true,
                    page: &page,
                },
            )
            .map_err(storage_err)?;
        #[derive(Deserialize)]
        struct RawDocHit {
            path: String,
            #[serde(default)]
            line: usize,
            #[serde(default)]
            doc_type: String,
            #[serde(default)]
            section_title: String,
            #[serde(default)]
            excerpt: String,
        }
        #[derive(Deserialize)]
        struct RawDocSearch {
            #[serde(default)]
            generation: String,
            total: u64,
            items: Vec<RawDocHit>,
        }
        #[derive(Deserialize)]
        struct RawDocWrap {
            sections: RawDocSearch,
        }
        let s: RawDocWrap = decode_typed(raw, "search docs")?;
        return Ok(CodeResponse::Search(SearchResultView {
            generation: s.sections.generation,
            total: s.sections.total,
            matches: s
                .sections
                .items
                .into_iter()
                .map(|h| SearchHitView {
                    path: h.path,
                    line: h.line,
                    kind: h.doc_type,
                    name: h.section_title,
                    snippet: h.excerpt,
                })
                .collect(),
        }));
    }
    let raw = reader
        .search_results_with_navigation(
            root,
            query,
            &SearchOptions {
                kind,
                classification: None,
                path,
                include_docs: matches!(scope, CodeSearchScope::All),
                exact: false,
                page: &page,
            },
            true,
            false,
        )
        .map_err(storage_err)?;
    #[derive(Deserialize)]
    struct RawNodeHit {
        path: String,
        #[serde(default)]
        line: usize,
        #[serde(default)]
        kind: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        signature: Option<String>,
    }
    #[derive(Deserialize)]
    struct RawNodeSearch {
        #[serde(default)]
        generation: String,
        total: u64,
        items: Vec<RawNodeHit>,
    }
    #[derive(Deserialize)]
    struct RawNodeWrap {
        nodes: RawNodeSearch,
    }
    let s: RawNodeWrap = decode_typed(raw, "search code")?;
    Ok(CodeResponse::Search(SearchResultView {
        generation: s.nodes.generation,
        total: s.nodes.total,
        matches: s
            .nodes
            .items
            .into_iter()
            .map(|h| SearchHitView {
                path: h.path,
                line: h.line,
                kind: h.kind,
                name: h.name,
                snippet: h.signature.unwrap_or_default(),
            })
            .collect(),
    }))
}

pub(super) fn handle_ast_grep(
    root: &Path,
    db: &Path,
    pattern: &str,
    language: Option<&str>,
    path: Option<&str>,
    limit: Option<usize>,
) -> Result<CodeResponse, AcddError> {
    let (adapter, _) = acdd_code::scanner::load_workspace(root, None)?;
    let reader = open_reader(db, root)?;
    let langs = reader
        .resolve_ast_languages(root, &adapter, pattern, language, path)
        .map_err(storage_err)?;
    let lang_refs: Vec<&str> = langs.iter().map(String::as_str).collect();
    let page = paged_with_gen(limit, None, None)?;
    let raw = reader
        .search_paged_languages_with_adapter(root, &adapter, pattern, &lang_refs, path, &page)
        .map_err(storage_err)?;
    #[derive(Deserialize)]
    struct RawAstMatch {
        path: String,
        line: usize,
        #[serde(default)]
        text: String,
    }
    #[derive(Deserialize)]
    struct RawAstMatches {
        #[serde(default)]
        total: Option<u64>,
        items: Vec<RawAstMatch>,
    }
    #[derive(Deserialize)]
    struct RawAstPage {
        #[serde(default)]
        generation: String,
        matches: RawAstMatches,
    }
    let p: RawAstPage = decode_typed(raw, "ast_grep")?;
    let total = p.matches.total.unwrap_or(p.matches.items.len() as u64);
    Ok(CodeResponse::AstGrep(AstGrepResultView {
        generation: p.generation,
        total,
        matches: p
            .matches
            .items
            .into_iter()
            .map(|m| AstGrepHitView {
                path: m.path,
                line: m.line,
                text: m.text,
            })
            .collect(),
    }))
}

pub(super) fn handle_get_doc(
    root: &Path,
    db: &Path,
    path_or_id: &str,
    section: Option<&str>,
    detail: CodeDocDetail,
) -> Result<CodeResponse, AcddError> {
    let (adapter, lint_cfg) = acdd_code::scanner::load_workspace(root, None)?;
    let reader = open_reader(db, root)?;
    let q_detail = match detail {
        CodeDocDetail::Compact => Detail::Compact,
        CodeDocDetail::Full => Detail::Full,
    };
    let page = QueryOptions::resolve(&ResponsePolicy::default(), None, 0, Some(q_detail), None)?;
    let raw = reader
        .get_doc_paged(path_or_id, section, false, &page)
        .map_err(storage_err)?;
    #[derive(Deserialize)]
    struct RawDocSection {
        #[serde(default)]
        path: String,
        #[serde(default)]
        section_title: String,
        #[serde(default)]
        line: Option<usize>,
        #[serde(default)]
        end_line: Option<usize>,
    }
    #[derive(Deserialize)]
    struct RawDocSections {
        items: Vec<RawDocSection>,
        #[serde(default)]
        has_more: bool,
    }
    #[derive(Deserialize)]
    struct RawDocPage {
        sections: RawDocSections,
    }
    let doc: RawDocPage = decode_typed(raw, "get_doc")?;
    let first = doc.sections.items.first();
    let path = first
        .filter(|s| !s.path.is_empty())
        .map_or_else(|| path_or_id.to_owned(), |s| s.path.clone());
    let title = first.map_or_else(String::new, |s| s.section_title.clone());
    let start_line = first.and_then(|s| s.line).unwrap_or(1);
    let end_line = doc
        .sections
        .items
        .last()
        .and_then(|s| s.end_line)
        .unwrap_or(start_line);
    let line_count = end_line
        .saturating_sub(start_line)
        .saturating_add(1)
        .min(200);
    let read_req = ReadRequest {
        path: Some(path.clone()),
        paths: None,
        selector: None,
        mode: ReadMode::Lines,
        start_line: Some(start_line),
        line_count: Some(line_count),
        pattern: None,
        regex: false,
        context: None,
        baseline: None,
        include_hints: false,
    };
    let source = SourceOptions::resolve(&ResponsePolicy::default(), None, None, None, 0)?;
    let body_raw = acdd_read_tool(
        root,
        ReadConfig {
            adapter: &adapter,
            lint: &lint_cfg,
        },
        &read_req,
        &page,
        &source,
        Some(&reader),
        None,
    )
    .map_err(storage_err)?;
    #[derive(Deserialize)]
    struct RawBody {
        #[serde(default)]
        content: Option<String>,
        #[serde(default)]
        truncated: bool,
    }
    let body: RawBody = decode_typed(body_raw, "get_doc body")?;
    Ok(CodeResponse::GetDoc(DocResultView {
        path,
        title,
        content: body.content.unwrap_or_default(),
        truncated: doc.sections.has_more || body.truncated,
    }))
}
