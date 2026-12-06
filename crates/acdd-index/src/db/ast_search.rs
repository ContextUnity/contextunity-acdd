use crate::{
    ast::{self, PatternSearchDiagnostic},
    db::{paging, reader},
    languages, scanner,
};
use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::Path;

/// Executes an unpaged structural AST pattern search across `languages` under `root`.
pub fn search_languages_with_adapter(
    conn: &rusqlite::Connection,
    root: &Path,
    adapter: &scanner::Adapter,
    pattern: &str,
    languages: &[&str],
    path: Option<&str>,
    limit: usize,
) -> Result<Value> {
    if limit == 0 || limit > 10000 {
        bail!("limit must be 1..=10000");
    }
    let mut matches = Vec::new();
    let mut offset = 0;
    let mut generation = None;
    let mut truncated = false;
    while matches.len() < limit {
        let page_limit = (limit - matches.len()).min(100);
        let options = QueryOptions::resolve(
            &ResponsePolicy::default(),
            Some(page_limit),
            offset,
            Some(Detail::Compact),
            generation.clone(),
        )?;
        let page = search_paged_languages_with_adapter(
            conn, root, adapter, pattern, languages, path, &options,
        )?;
        if page.get("diagnostic").is_some() {
            return Ok(page);
        }
        let payload = &page["matches"];
        if let Some(items) = payload["items"].as_array() {
            matches.extend(items.iter().cloned());
        }
        if payload["computation_truncated"] == true {
            truncated = true;
            break;
        }
        if payload["has_more"] != true {
            break;
        }
        if matches.len() >= limit {
            truncated = true;
            break;
        }
        generation = payload["generation"].as_str().map(str::to_owned);
        offset = payload["next_offset"]
            .as_u64()
            .and_then(|value| usize::try_from(value).ok())
            .context("AST continuation offset is missing")?;
    }
    Ok(json!({"matches": matches, "limit": limit, "truncated": truncated}))
}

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

fn try_pattern_diagnostic(error: anyhow::Error) -> Result<Value> {
    if let Some(diagnostic) = error.downcast_ref::<PatternSearchDiagnostic>() {
        return Ok(json!({"diagnostic": diagnostic}));
    }
    Err(error)
}

fn is_config_data_language(language: &str) -> bool {
    matches!(language, "yaml" | "json" | "toml")
}

/// Resolves an explicit AST language or infers compatible language(s) from `path` or `pattern`.
pub fn resolve_ast_languages(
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
    let abs_path = match trimmed_path {
        None => None,
        Some(p) => Some(scanner::resolve_file_path(root, adapter, p)?),
    };
    if let Some(p) = trimmed_path {
        if let Some(profile) = languages::for_path(Path::new(p)) {
            return Ok(vec![profile.id().to_owned()]);
        }
    }

    let is_dir_scope = abs_path.as_ref().is_none_or(|abs| abs.is_dir());

    if is_dir_scope {
        let scope = trimmed_path.map(|p| p.trim_end_matches('/')).unwrap_or("");
        let (path_start, path_end) = reader::path_bounds(scope);
        let rows = reader::rows(
            conn,
            "SELECT DISTINCT language FROM files WHERE status='indexed' AND (?1='' OR path=?1 OR (path>=?2 AND path<?3)) ORDER BY language",
            &[&scope, &path_start, &path_end],
            1000,
        )?;
        let detected: std::collections::BTreeSet<String> = rows
            .into_iter()
            .filter_map(|row| row["language"].as_str().map(str::to_owned))
            .filter(|lang| languages::require(lang).is_ok())
            .collect();
        if detected.len() == 1 {
            return Ok(detected.into_iter().collect());
        }
        if detected.len() > 1 {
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
                if !programming.is_empty() {
                    return Ok(programming);
                }
                return Ok(compatible);
            }
            let compiled = compiled_languages_summary();
            let listed = detected.into_iter().collect::<Vec<_>>().join(", ");
            let display_scope = if scope.is_empty() { "." } else { scope };
            bail!(
                "AST pattern does not parse in any detected language for '{display_scope}' ({listed}); specify 'language' explicitly or rewrite 'pattern'.\nCompiled languages: {compiled}.\nExamples: language='python' with pattern='class Widget', or path='src/example.py' with pattern='class Widget'.\nCall acdd_guide(topic='ast') for profile capabilities and examples."
            );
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

/// Performs paged AST search across one or more compiled languages using an already-loaded [`scanner::Adapter`].
pub fn search_paged_languages_with_adapter(
    conn: &rusqlite::Connection,
    root: &Path,
    adapter: &scanner::Adapter,
    pattern: &str,
    languages: &[&str],
    path: Option<&str>,
    options: &QueryOptions,
) -> Result<Value> {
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
    let single_language = languages.len() == 1;
    let mut files: Vec<(String, String, &str)> = Vec::new();
    let mut matchers = std::collections::HashMap::with_capacity(languages.len());
    for &language in languages {
        let declaration = match ast::pattern_symbol_name(pattern, language) {
            Ok(declaration) => declaration,
            Err(error) => {
                let diag = try_pattern_diagnostic(error)?;
                if single_language {
                    return Ok(diag);
                }
                continue;
            }
        };
        let lang_files = if let Some(name) = declaration.as_deref() {
            let candidate_files = reader::rows(
                conn,
                "SELECT DISTINCT f.path,f.digest FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id JOIN files f ON f.path=p.path WHERE n.name=?1 COLLATE NOCASE AND f.status='indexed' AND f.language=?2 AND (?3='' OR f.path=?3 OR (f.path>=?4 AND f.path<?5)) ORDER BY f.path",
                &[&name, &language, &path, &path_start, &path_end],
                500000,
            )?;
            if candidate_files.is_empty() {
                // Local syntax can bind a name without creating an indexed symbol.
                reader::rows(
                    conn,
                    "SELECT path,digest FROM files WHERE status='indexed' AND language=?1 AND (?2='' OR path=?2 OR (path>=?3 AND path<?4)) ORDER BY path",
                    &[&language, &path, &path_start, &path_end],
                    500000,
                )?
            } else {
                candidate_files
            }
        } else {
            reader::rows(
                conn,
                "SELECT path,digest FROM files WHERE status='indexed' AND language=?1 AND (?2='' OR path=?2 OR (path>=?3 AND path<?4)) ORDER BY path",
                &[&language, &path, &path_start, &path_end],
                500000,
            )?
        };
        let matcher = match ast::search::PreparedAstMatcher::new(language, pattern) {
            Ok(matcher) => matcher,
            Err(error) => {
                let diag = try_pattern_diagnostic(error)?;
                if single_language {
                    return Ok(diag);
                }
                continue;
            }
        };
        matchers.insert(language, matcher);
        for row in lang_files {
            if let (Some(file_path), Some(file_digest)) =
                (row["path"].as_str(), row["digest"].as_str())
            {
                files.push((file_path.to_owned(), file_digest.to_owned(), language));
            }
        }
    }
    if !single_language {
        files.sort_by(|left, right| left.0.cmp(&right.0));
    }
    let mut items = Vec::new();
    let mut matched = 0;
    let mut complete = true;
    let mut work_limited = false;
    let mut seen_compatible_file = false;
    let mut deferred_diagnostic = None;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    for (file_path, file_digest, file_lang) in files {
        if std::time::Instant::now() >= deadline {
            complete = false;
            work_limited = true;
            break;
        }
        let abs = scanner::resolve_file_path(&root, adapter, &file_path)?;
        let source = if let Ok(rel) = abs.strip_prefix(&root) {
            acdd_core::fs::read_confined_utf8(&root, rel)?
        } else {
            let parent = abs.parent().unwrap_or(&root);
            let name = abs
                .file_name()
                .map(Path::new)
                .unwrap_or_else(|| Path::new(""));
            acdd_core::fs::read_confined_utf8(parent, name)?
        };
        anyhow::ensure!(
            scanner::digest(source.as_bytes()) == file_digest,
            "source changed during AST query; retry"
        );
        let remaining = limit - items.len();
        if remaining == 0 {
            complete = false;
            break;
        }
        let matcher = matchers.get_mut(file_lang).expect("matcher initialized");
        let page = match matcher.search_page(
            &source,
            &file_path,
            options.offset.saturating_sub(matched),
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
        items.extend(page.items);
        if !page.complete {
            complete = false;
            work_limited = page.work_limited;
            break;
        }
    }
    if !seen_compatible_file {
        if let Some(diagnostic) = deferred_diagnostic {
            return Ok(diagnostic);
        }
    }
    let next = options.offset + items.len();
    let has_more = !complete;
    work_limited |= has_more && next >= ast::SEARCH_MATCH_HORIZON;
    let can_continue = has_more && !work_limited;
    let hint = if work_limited {
        Some(
            "AST computation limit reached; narrow path or pattern. Totals are unavailable and continuation cannot advance beyond this work horizon.",
        )
    } else {
        None
    };
    Ok(
        json!({"matches":{"total":if complete {Some(matched)} else {None},"total_status":if complete {"exact"} else {"unavailable"},"offset":options.offset,"limit":limit,"items":items,"has_more":has_more,"next_offset":if can_continue {Some(next)} else {None},"generation":generation,"computation_truncated":work_limited,"continuation_hint":hint},"generation":generation}),
    )
}
