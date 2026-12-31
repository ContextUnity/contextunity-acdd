use crate::{
    ast::{self, PatternSearchDiagnostic},
    languages, scanner,
    store::{paging, reader},
};
use acdd_core::ports::code_client::wire::{
    AstGrepDiagnosticView, AstGrepHitView, AstGrepMatchesPageView, AstGrepResultView,
    AstGrepSpanView,
};
use acdd_core::response::QueryOptions;
use anyhow::{bail, Result};
use std::path::Path;

fn normalize_ast_scope(path: Option<&str>) -> Option<&str> {
    let mut trimmed = path?.trim();
    if trimmed.is_empty() {
        return Some("");
    }
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }
    (!matches!(trimmed, "" | ".")).then_some(trimmed)
}

fn try_pattern_diagnostic(error: anyhow::Error) -> Result<AstGrepResultView> {
    if let Some(diagnostic) = error.downcast_ref::<PatternSearchDiagnostic>() {
        return Ok(AstGrepResultView {
            language: diagnostic.language.clone(),
            generation: String::new(),
            matches: None,
            diagnostic: Some(AstGrepDiagnosticView {
                code: diagnostic.code.to_owned(),
                language: diagnostic.language.clone(),
                span: AstGrepSpanView {
                    start_byte: diagnostic.span.start_byte,
                    end_byte: diagnostic.span.end_byte,
                    start_line: diagnostic.span.start_line,
                    start_column: diagnostic.span.start_column,
                    end_line: diagnostic.span.end_line,
                    end_column: diagnostic.span.end_column,
                },
                hint: diagnostic.hint.to_owned(),
                examples: diagnostic
                    .examples
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect(),
            }),
        });
    }
    Err(error)
}

fn line_offsets(source: &str) -> Vec<usize> {
    source
        .bytes()
        .enumerate()
        .filter_map(|(idx, byte)| (byte == b'\n').then_some(idx))
        .collect()
}

fn line_for_byte(newlines: &[usize], byte: usize) -> usize {
    newlines.partition_point(|&nl| nl < byte) + 1
}

fn is_config_data_language(language: &str) -> bool {
    crate::languages::by_id(language).is_some_and(|p| {
        p.flags()
            .has(crate::languages::profile::language_profile::ProfileFlags::CONFIG_DATA)
    })
}

fn infer_directory_ast_languages(
    conn: &rusqlite::Connection,
    pattern: &str,
    scope: &str,
) -> Result<Option<Vec<String>>> {
    let (path_start, path_end) = reader::path_bounds(scope);
    let rows = paging::query_typed_rows(
        conn,
        "SELECT DISTINCT language FROM files WHERE status='indexed' AND (?1='' OR path=?1 OR (path>=?2 AND path<?3)) ORDER BY language",
        &[&scope, &path_start, &path_end],
        1000,
        |row| row.get::<_, Option<String>>(0),
    )?;
    let detected: std::collections::BTreeSet<String> = rows
        .into_iter()
        .flatten()
        .filter(|lang| languages::require(lang).is_ok())
        .collect();
    if detected.is_empty() {
        return Ok(None);
    }
    if detected.len() == 1 {
        return Ok(Some(detected.into_iter().collect()));
    }
    let mut compatible = Vec::new();
    for lang in &detected {
        match ast::pattern_symbol_name(pattern, lang) {
            Ok(_) => compatible.push(lang.clone()),
            Err(error) if error.downcast_ref::<PatternSearchDiagnostic>().is_some() => {}
            Err(error) => return Err(error),
        }
    }
    if !compatible.is_empty() {
        let programming: Vec<String> = compatible
            .iter()
            .filter(|lang| !is_config_data_language(lang))
            .cloned()
            .collect();
        return Ok(Some(if !programming.is_empty() {
            programming
        } else {
            compatible
        }));
    }
    let compiled = compiled_languages_summary();
    let listed = detected.into_iter().collect::<Vec<_>>().join(", ");
    let display_scope = if scope.is_empty() { "." } else { scope };
    bail!(
        "AST pattern does not parse in any detected language for '{display_scope}' ({listed}); specify 'language' explicitly or rewrite 'pattern'.\nCompiled languages: {compiled}.\nExamples: language='python' with pattern='class Widget', or path='src/example.py' with pattern='class Widget'.\nCall acdd_guide(topic='ast') for profile capabilities and examples."
    );
}

/// Resolves an explicit AST language or infers compatible language(s) from `path` or `pattern`.
pub(crate) fn resolve_ast_languages(
    conn: &rusqlite::Connection,
    root: &Path,
    adapter: &scanner::Adapter,
    pattern: &str,
    language: Option<&str>,
    path: Option<&str>,
) -> Result<Vec<String>> {
    if let Some(lang) = language.map(str::trim).filter(|l| !l.is_empty()) {
        return Ok(vec![lang.to_owned()]);
    }
    let trimmed_path = normalize_ast_scope(path);
    let abs_path = trimmed_path
        .map(|p| scanner::resolve_file_path(root, adapter, p))
        .transpose()?;
    if let Some(profile) = trimmed_path.and_then(|p| languages::for_path(Path::new(p))) {
        return Ok(vec![profile.id().to_owned()]);
    }

    if abs_path.as_ref().is_none_or(|abs| abs.is_dir()) {
        let scope = trimmed_path.map(|p| p.trim_end_matches('/')).unwrap_or("");
        if let Some(inferred) = infer_directory_ast_languages(conn, pattern, scope)? {
            return Ok(inferred);
        }
    }

    let compiled = compiled_languages_summary();
    bail!(
        "Cannot infer AST language. Specify 'language' or provide a file 'path' with a recognized extension.\nCompiled languages: {compiled}.\nExamples: language='python' with pattern='class Widget', or path='src/example.py' with pattern='class Widget'.\nCall acdd_guide(topic='ast') for profile capabilities and examples."
    );
}

fn compiled_languages_summary() -> String {
    let compiled = languages::profiles()
        .map(|p| p.id())
        .collect::<Vec<_>>()
        .join(", ");
    if compiled.is_empty() {
        "none (document-only build)".to_owned()
    } else {
        compiled
    }
}

enum PreparedAstSearch<'a> {
    Diagnostic(Box<AstGrepResultView>),
    Ready {
        files: Vec<(String, String, &'a str)>,
        matchers: std::collections::HashMap<&'a str, ast::search::PreparedAstMatcher>,
    },
}

fn prepare_ast_search_targets<'a>(
    conn: &rusqlite::Connection,
    pattern: &str,
    languages: &[&'a str],
    path: &str,
    path_start: &str,
    path_end: &str,
) -> Result<PreparedAstSearch<'a>> {
    let single_language = languages.len() == 1;
    let mut files: Vec<(String, String, &'a str)> = Vec::new();
    let mut matchers = std::collections::HashMap::with_capacity(languages.len());
    for &language in languages {
        let prepared = ast::pattern_symbol_name(pattern, language).and_then(|declaration| {
            Ok((
                declaration,
                ast::search::PreparedAstMatcher::new(language, pattern)?,
            ))
        });
        let (declaration, matcher) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                let diag = try_pattern_diagnostic(error)?;
                if single_language {
                    return Ok(PreparedAstSearch::Diagnostic(Box::new(diag)));
                }
                continue;
            }
        };
        let mut lang_files = match declaration.as_deref() {
            Some(name) => paging::query_typed_rows(
                conn,
                "SELECT DISTINCT f.path,f.digest FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id JOIN files f ON f.path=p.path WHERE n.name=?1 COLLATE NOCASE AND f.status='indexed' AND f.language=?2 AND (?3='' OR f.path=?3 OR (f.path>=?4 AND f.path<?5)) ORDER BY f.path",
                &[&name, &language, &path, &path_start, &path_end],
                500000,
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?,
            None => Vec::new(),
        };
        if lang_files.is_empty() {
            // Local syntax can bind a name without creating an indexed symbol.
            lang_files = paging::query_typed_rows(
                conn,
                "SELECT path,digest FROM files WHERE status='indexed' AND language=?1 AND (?2='' OR path=?2 OR (path>=?3 AND path<?4)) ORDER BY path",
                &[&language, &path, &path_start, &path_end],
                500000,
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?;
        }
        matchers.insert(language, matcher);
        files.extend(
            lang_files
                .into_iter()
                .map(|(file_path, digest)| (file_path, digest, language)),
        );
    }
    if !single_language {
        files.sort_by(|left, right| left.0.cmp(&right.0));
    }
    Ok(PreparedAstSearch::Ready { files, matchers })
}

enum AstScanOutcome {
    Diagnostic(Box<AstGrepResultView>),
    Completed {
        items: Vec<AstGrepHitView>,
        matched: usize,
        complete: bool,
        work_limited: bool,
    },
}

fn scan_ast_search_files(
    root: &Path,
    adapter: &scanner::Adapter,
    files: Vec<(String, String, &str)>,
    matchers: &mut std::collections::HashMap<&str, ast::search::PreparedAstMatcher>,
    single_language: bool,
    offset: usize,
    limit: usize,
) -> Result<AstScanOutcome> {
    let mut items = Vec::new();
    let mut matched = 0;
    let mut complete = true;
    let mut work_limited = false;
    let mut seen_compatible_file = false;
    let mut deferred_diagnostic = None;
    let deadline = std::time::Instant::now()
        + acdd_core::contracts::limits::QueryBudgetClass::AstSearch.duration();
    for (file_path, file_digest, file_lang) in files {
        if std::time::Instant::now() >= deadline {
            complete = false;
            work_limited = true;
            break;
        }
        let source = read_indexed_source(root, adapter, &file_path, &file_digest)?;
        let remaining = limit - items.len();
        if remaining == 0 {
            complete = false;
            break;
        }
        let matcher = matchers.get_mut(file_lang).expect("matcher initialized");
        let page = match matcher.search_page(
            &source,
            &file_path,
            offset.saturating_sub(matched),
            remaining,
            deadline,
        ) {
            Ok(page) => {
                seen_compatible_file = true;
                page
            }
            Err(error) => {
                let diag = try_pattern_diagnostic(error)?;
                if single_language && deferred_diagnostic.is_none() {
                    deferred_diagnostic = Some(diag);
                }
                continue;
            }
        };
        matched += page.matched;
        if !page.ast_matches.is_empty() {
            let newlines = line_offsets(&source);
            for ast_match in page.ast_matches {
                let start = ast_match.span.start.min(source.len());
                let end = ast_match.span.end.min(source.len()).max(start);
                let line = line_for_byte(&newlines, start);
                let end_line = line_for_byte(&newlines, end);
                let text = source.get(start..end).unwrap_or("").to_owned();
                items.push(AstGrepHitView {
                    path: file_path.clone(),
                    line,
                    end_line: Some(end_line),
                    text,
                    captures: ast_match.bindings,
                });
            }
        }
        if !page.complete {
            complete = false;
            work_limited = page.work_limited;
            break;
        }
    }
    if let Some(diagnostic) = deferred_diagnostic.filter(|_| !seen_compatible_file) {
        return Ok(AstScanOutcome::Diagnostic(Box::new(diagnostic)));
    }
    Ok(AstScanOutcome::Completed {
        items,
        matched,
        complete,
        work_limited,
    })
}

/// Performs paged AST search across one or more compiled languages using an already-loaded [`scanner::Adapter`].
pub fn search_paged_languages_with_adapter(
    conn: &rusqlite::Connection,
    root: &Path,
    adapter: &scanner::Adapter,
    pattern: &str,
    languages: &[&str],
    path: Option<&str>,
    options: &QueryOptions,
) -> Result<AstGrepResultView> {
    anyhow::ensure!(
        !languages.is_empty(),
        "at least one AST language is required"
    );
    for language in languages {
        languages::require(language)?;
    }
    anyhow::ensure!((1..=100).contains(&options.limit), "limit must be 1..=100");
    anyhow::ensure!(
        options.offset < ast::SEARCH_MATCH_HORIZON,
        "AST search offset must be below 10000; narrow path or pattern"
    );
    let limit = options
        .limit
        .min(ast::SEARCH_MATCH_HORIZON - options.offset);
    anyhow::ensure!(
        options.offset == 0 || options.generation.is_some(),
        "AST continuation requires generation"
    );
    let root = scanner::canonical_root(root)?;
    let generation = paging::generation(conn, options)?;
    let path = normalize_ast_scope(path);
    if let Some(path) = path {
        scanner::resolve_file_path(&root, adapter, path)?;
    }
    let path = path.map(|p| p.trim_end_matches('/')).unwrap_or("");
    let (path_start, path_end) = reader::path_bounds(path);
    let (files, mut matchers) =
        match prepare_ast_search_targets(conn, pattern, languages, path, &path_start, &path_end)? {
            PreparedAstSearch::Diagnostic(diag) => return Ok(*diag),
            PreparedAstSearch::Ready { files, matchers } => (files, matchers),
        };
    let (items, matched, complete, mut work_limited) = match scan_ast_search_files(
        &root,
        adapter,
        files,
        &mut matchers,
        languages.len() == 1,
        options.offset,
        limit,
    )? {
        AstScanOutcome::Diagnostic(diag) => return Ok(*diag),
        AstScanOutcome::Completed {
            items,
            matched,
            complete,
            work_limited,
        } => (items, matched, complete, work_limited),
    };
    let next = options.offset + items.len();
    let has_more = !complete;
    work_limited |= has_more && next >= ast::SEARCH_MATCH_HORIZON;
    let can_continue = has_more && !work_limited;
    let hint = work_limited.then(|| {
        "AST computation limit reached; narrow path or pattern. Totals are unavailable and continuation cannot advance beyond this work horizon.".to_owned()
    });
    Ok(AstGrepResultView {
        language: languages.join(", "),
        generation: generation.clone(),
        matches: Some(AstGrepMatchesPageView {
            total: complete.then_some(matched as u64),
            total_status: Some(if complete { "exact" } else { "unavailable" }.to_owned()),
            offset: options.offset,
            limit,
            has_more,
            next_offset: can_continue.then_some(next),
            computation_truncated: Some(work_limited),
            continuation_hint: hint,
            generation,
            items,
        }),
        diagnostic: None,
    })
}

fn read_indexed_source(
    root: &Path,
    adapter: &scanner::Adapter,
    file_path: &str,
    file_digest: &str,
) -> Result<String> {
    let abs = scanner::resolve_file_path(root, adapter, file_path)?;
    let source = if let Ok(rel) = abs.strip_prefix(root) {
        acdd_core::fs::confined_io::read_confined_utf8(root, rel)?
    } else {
        let parent = abs.parent().unwrap_or(root);
        let name = abs
            .file_name()
            .map(Path::new)
            .unwrap_or_else(|| Path::new(""));
        acdd_core::fs::confined_io::read_confined_utf8(parent, name)?
    };
    anyhow::ensure!(
        scanner::digest(source.as_bytes()) == file_digest,
        "source changed during AST query; retry"
    );
    Ok(source)
}
