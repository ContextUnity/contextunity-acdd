//! Search, AST grep, and `get_doc` RPC handlers delegating to canonical `acdd_code` owners.

use super::codec::{open_reader, rpc_schema_err, storage_err};
use acdd_code::store::reader::DocSearchOptions;
use acdd_code::store::symbols::{FederatedSearch, SearchOptions, SearchScope};
use acdd_core::errors::AcddError;
use acdd_core::ports::code_client::{
    CodeDocDetail, CodeResponse, CodeSearchScope, SearchBucketPageView, SearchHitView,
    SearchResultView,
};
use acdd_core::response::{Detail, QueryOptions, SymbolClassification};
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
        reader
            .search_docs_with_options(
                args.query,
                &DocSearchOptions {
                    doc_type: args.doc_type,
                    component: args.path,
                    include_excerpt: args.include_excerpt,
                    page: &page,
                },
            )
            .map_err(storage_err)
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

    let federated = reader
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
    let nodes = federated.nodes;
    let docs = if matches!(fed_scope, SearchScope::All)
        && (args.include_excerpt || args.doc_type.is_some())
    {
        Some(doc_search_bucket()?)
    } else {
        federated.docs
    };
    let rules = federated.rules;
    let config = federated.config;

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
    let view = reader
        .search_paged_languages_with_adapter(root, &adapter, pattern, &lang_refs, path, &page)
        .map_err(storage_err)?;
    if view.diagnostic.is_none() && view.matches.is_none() {
        return Err(rpc_schema_err(
            "ast_grep response missing both matches and diagnostic",
        ));
    }
    Ok(CodeResponse::AstGrep(view))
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
    let doc = reader
        .get_doc_paged(args.target, args.section, args.include_candidates, &page)
        .map_err(storage_err)?;
    Ok(CodeResponse::GetDoc(doc))
}
