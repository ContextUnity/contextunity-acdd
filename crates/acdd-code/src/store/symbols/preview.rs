use crate::models::tags::NodeKind;
use crate::store::source::verified_source;
use acdd_core::ports::code_client::common::{CodeNodeRefView, SourcePreviewView};
use acdd_core::response::{QueryOptions, SourceOptions};
use anyhow::{Context, Result};
use rusqlite::Connection;
use std::{
    path::Path,
    sync::{Mutex, OnceLock},
};

pub(super) struct IndexedTextMatch {
    pub(super) line: usize,
    pub(super) snippet: String,
    pub(super) preview: Option<(String, usize, usize)>,
}

fn line_fts_slot() -> &'static Mutex<Option<Connection>> {
    static LINE_FTS: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();
    LINE_FTS.get_or_init(|| Mutex::new(None))
}

fn with_line_fts<T>(f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    let mut guard = line_fts_slot().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(
            "CREATE VIRTUAL TABLE _line USING fts5(body, tokenize='unicode61 separators ''._-/''');",
        )?;
        *guard = Some(conn);
    }
    let conn = guard.as_mut().expect("LINE_FTS initialized above");
    let result = f(conn);
    if conn.execute("DELETE FROM _line", []).is_err() {
        *guard = None;
    }
    result
}

pub(super) fn resolve_indexed_text_match(
    text: &str,
    start_line: usize,
    end_line: usize,
    pattern: &str,
    max_bytes: usize,
) -> Result<Option<IndexedTextMatch>> {
    const SNIPPET_CHAR_LIMIT: usize = 180;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if lines.is_empty() {
        return Ok(None);
    }
    let lo = start_line.max(1).min(lines.len());
    let hi = end_line.max(lo).min(lines.len());
    let trimmed_pattern = pattern.trim();
    let is_natural_query =
        !trimmed_pattern.starts_with('@') && trimmed_pattern.chars().any(char::is_whitespace);
    let tokens: Vec<String> = trimmed_pattern
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    if tokens.is_empty() {
        return Ok(None);
    }

    let quoted: Vec<String> = tokens
        .iter()
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    let and_query = quoted.join(" AND ");
    let or_query = quoted.join(" OR ");

    // Delegate line matching to a reusable thread-local SQLite FTS5 handle with identical
    // `unicode61 separators '._-/'` tokenization so diacritics, Unicode case folding, and
    // separator boundaries match `node_search` identically without per-hit DDL.
    let fts_res = with_line_fts(
        |fts: &mut rusqlite::Connection| -> rusqlite::Result<Option<usize>> {
            fts.execute("DELETE FROM _line", [])?;
            let tx = fts.transaction()?;
            {
                let mut insert =
                    tx.prepare_cached("INSERT INTO _line(rowid, body) VALUES (?1, ?2)")?;
                for ln in lo..=hi {
                    insert.execute(rusqlite::params![ln, lines[ln - 1]])?;
                }
            }
            tx.commit()?;
            let mut query_stmt = fts.prepare_cached(
                "SELECT rowid FROM _line WHERE _line MATCH ?1 ORDER BY rowid LIMIT 1",
            )?;
            let query_one = |stmt: &mut rusqlite::CachedStatement<'_>, q: &str| match stmt
                .query_row([q], |row| row.get::<_, usize>(0))
            {
                Ok(line) => Ok(Some(line)),
                Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                Err(err) => Err(err),
            };
            if let Some(line) = query_one(&mut query_stmt, and_query.as_str())? {
                return Ok(Some(line));
            }
            if is_natural_query && tokens.len() > 1 {
                return query_one(&mut query_stmt, or_query.as_str());
            }
            Ok(None)
        },
    );
    let Some(matched_line) = fts_res.context("preview line FTS5 match failed")? else {
        return Ok(None);
    };

    let raw_line = lines[matched_line - 1].trim();
    let mut snippet: String = raw_line.chars().take(SNIPPET_CHAR_LIMIT).collect();
    if raw_line.chars().count() > SNIPPET_CHAR_LIMIT {
        snippet.push('…');
    }

    let preview = build_centered_preview(&lines, matched_line, max_bytes);
    Ok(Some(IndexedTextMatch {
        line: matched_line,
        snippet,
        preview,
    }))
}

fn build_centered_preview(
    lines: &[&str],
    matched_line: usize,
    max_bytes: usize,
) -> Option<(String, usize, usize)> {
    let center = format!("{matched_line}: {}", lines[matched_line - 1]);
    let center_bytes = center.len() + usize::from(!center.ends_with('\n'));
    if center_bytes > max_bytes {
        return None;
    }

    let mut total_bytes = center_bytes;
    let mut win_start = matched_line;
    let mut win_end = matched_line;
    let min_start = matched_line.saturating_sub(2).max(1);
    let max_end = (matched_line + 4).min(lines.len());

    let try_expand = |edge: &mut usize, candidate_ln: usize, total_bytes: &mut usize| -> bool {
        let entry = format!("{candidate_ln}: {}", lines[candidate_ln - 1]);
        let extra = entry.len() + usize::from(!entry.ends_with('\n'));
        if *total_bytes + extra <= max_bytes {
            *edge = candidate_ln;
            *total_bytes += extra;
            true
        } else {
            false
        }
    };

    loop {
        let mut expanded = false;
        if win_start > min_start {
            let prev = win_start - 1;
            expanded |= try_expand(&mut win_start, prev, &mut total_bytes);
        }
        if win_end < max_end {
            let next = win_end + 1;
            expanded |= try_expand(&mut win_end, next, &mut total_bytes);
        }
        if !expanded {
            break;
        }
    }

    let mut preview = String::with_capacity(total_bytes);
    for ln in win_start..=win_end {
        preview.push_str(&format!("{ln}: {}", lines[ln - 1]));
        if !preview.ends_with('\n') {
            preview.push('\n');
        }
    }
    Some((preview, win_start, win_end))
}

pub(super) fn first_docstring_sentence(docstring: &str) -> Option<String> {
    const MAX_CHARS: usize = 240;
    let literal = docstring.trim();
    let prefix_len = literal
        .char_indices()
        .take_while(|(_, character)| {
            matches!(character, 'r' | 'R' | 'u' | 'U' | 'b' | 'B' | 'f' | 'F')
        })
        .take(3)
        .last()
        .map_or(0, |(index, character)| index + character.len_utf8());
    let content = (prefix_len > 0)
        .then(|| strip_string_literal_delimiters(&literal[prefix_len..]))
        .flatten()
        .or_else(|| strip_string_literal_delimiters(literal))
        .unwrap_or(literal);
    let sentence = content.trim().lines().next()?.trim();
    if sentence.is_empty() {
        return None;
    }
    let end = sentence
        .char_indices()
        .find_map(|(index, character)| {
            (matches!(character, '.' | '!' | '?')
                && sentence[index + character.len_utf8()..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace))
            .then_some(index + character.len_utf8())
        })
        .unwrap_or(sentence.len());
    let sentence = sentence.get(..end)?;
    let mut bounded = sentence.chars().take(MAX_CHARS).collect::<String>();
    if sentence.chars().count() > MAX_CHARS {
        bounded.push('…');
    }
    Some(bounded)
}

fn strip_string_literal_delimiters(literal: &str) -> Option<&str> {
    ["\"\"\"", "'''", "\"", "'"].iter().find_map(|delimiter| {
        literal
            .strip_prefix(delimiter)
            .and_then(|body| body.strip_suffix(delimiter))
    })
}

#[derive(Clone, Copy)]
pub(super) enum SourcePreviewMode {
    Configured,
    CompleteSymbol { response_bytes: usize },
}

pub(crate) fn resolve_source_preview(
    conn: &Connection,
    root: &Path,
    node: &CodeNodeRefView,
    source: &SourceOptions,
    options: &QueryOptions,
    mode: SourcePreviewMode,
) -> Result<(Option<String>, Option<SourcePreviewView>)> {
    anyhow::ensure!(
        source.offset == 0 || options.generation.is_some(),
        "source continuation requires generation from the previous page; pass the previous page's generation or restart at source_offset=0"
    );
    if !source.enabled {
        return Ok((None, None));
    }
    anyhow::ensure!(
        source.leading_lines <= 20 && source.max_body_lines > 0,
        "invalid source preview bounds"
    );
    let source_bytes = match mode {
        SourcePreviewMode::Configured => {
            anyhow::ensure!(
                source.max_body_lines <= 500,
                "invalid source preview bounds"
            );
            8192
        }
        SourcePreviewMode::CompleteSymbol { response_bytes } => response_bytes,
    };
    let text = verified_source(conn, root, &node.path)?;
    let (snippet, preview) = source_preview(conn, node, &text, source, source_bytes)?;
    Ok((Some(snippet), Some(preview)))
}

fn collect_leading_preview(
    lines: &[&str],
    leading_start: usize,
    start_idx: usize,
    source_bytes: usize,
) -> (String, usize) {
    let mut leading = String::new();
    let mut leading_cost = 0usize;
    let mut leading_count = 0;
    for line in lines[leading_start..start_idx].iter().rev() {
        let line_cost: usize = line.chars().map(escaped_char_cost).sum();
        if line_cost + leading_cost > source_bytes / 4 {
            break;
        }
        leading.insert_str(0, line);
        leading_cost += line_cost;
        leading_count += 1;
    }
    (leading, leading_count)
}

fn emit_preview_body(
    body: &[&str],
    options: &SourceOptions,
    source_bytes: usize,
    path: &str,
    start: usize,
    output: &mut String,
    leading_count: &mut usize,
) -> Result<usize> {
    let mut cost: usize = output.chars().map(escaped_char_cost).sum();
    let mut emitted = 0;
    for line in body
        .iter()
        .skip(options.offset)
        .take(options.max_body_lines)
    {
        let line_cost: usize = line.chars().map(escaped_char_cost).sum();
        if emitted == 0 && cost.saturating_add(line_cost) > source_bytes.saturating_sub(2) {
            output.clear();
            *leading_count = 0;
            cost = 0;
        }
        if cost.saturating_add(line_cost) > source_bytes.saturating_sub(2) {
            anyhow::ensure!(
                emitted > 0,
                "snippet line exceeds source preview byte budget at {path}:{}; use a larger response budget or read the local file",
                start.checked_add(options.offset).context("source line overflow")?
            );
            break;
        }
        output.push_str(line);
        cost += line_cost;
        emitted += 1;
    }
    Ok(emitted)
}

pub(crate) fn source_preview(
    conn: &Connection,
    node: &CodeNodeRefView,
    text: &str,
    options: &SourceOptions,
    source_bytes: usize,
) -> Result<(String, SourcePreviewView)> {
    let start = usize::try_from(node.line).context("invalid start line")?;
    let previous: usize = conn.query_row(
        &format!(
            "SELECT coalesce(max(n.end_line),0) FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path=?1 AND n.end_line<?2 AND n.kind NOT IN('file','{}','{}')",
            NodeKind::Module.as_str(),
            NodeKind::Component.as_str(),
        ),
        rusqlite::params![&node.path, start],
        |r| r.get(0),
    )?;
    source_preview_with_previous(node, text, options, source_bytes, previous)
}

/// Pure variant of [`source_preview`] using a caller-preloaded previous sibling `end_line`.
pub(crate) fn source_preview_with_previous(
    node: &CodeNodeRefView,
    text: &str,
    options: &SourceOptions,
    source_bytes: usize,
    previous: usize,
) -> Result<(String, SourcePreviewView)> {
    let path = node.path.as_str();
    let start = usize::try_from(node.line).context("invalid start line")?;
    let end =
        usize::try_from(node.end_line.context("invalid end line")?).context("invalid end line")?;
    let lines: Vec<_> = text.split_inclusive('\n').collect();
    anyhow::ensure!(
        start > 0 && end >= start && end <= lines.len(),
        "node has no valid source range"
    );
    let line_start: usize = lines[..start - 1].iter().map(|line| line.len()).sum();
    let line_end: usize = line_start
        + lines[start - 1..end]
            .iter()
            .map(|line| line.len())
            .sum::<usize>();
    let mut range = symbol_range(node, text)?.unwrap_or(line_start..line_end);
    anyhow::ensure!(
        range.start >= line_start && range.end <= line_end,
        "source boundary differs from indexed symbol"
    );
    let starts_on_clean_line = text[line_start..range.start].trim().is_empty();
    if starts_on_clean_line {
        range.start = line_start;
    }
    if text[range.end..line_end].trim().is_empty() {
        range.end = line_end;
    }
    let body: Vec<_> = text[range].split_inclusive('\n').collect();
    anyhow::ensure!(
        options.offset <= body.len(),
        "source_offset exceeds symbol body"
    );
    let leading_start = (start - 1)
        .saturating_sub(options.leading_lines)
        .max(previous);
    let include_leading = options.offset == 0 && starts_on_clean_line;
    let available_leading = if include_leading {
        start - 1 - leading_start
    } else {
        0
    };
    let (mut output, mut leading_count) = if include_leading {
        collect_leading_preview(&lines, leading_start, start - 1, source_bytes)
    } else {
        (String::new(), 0)
    };
    let emitted = emit_preview_body(
        &body,
        options,
        source_bytes,
        path,
        start,
        &mut output,
        &mut leading_count,
    )?;
    let next = options
        .offset
        .checked_add(emitted)
        .context("source continuation offset overflow")?;
    let has_more = next < body.len();
    let hint = has_more.then(|| {
        "Continue with show_source=true, source_offset=next_source_offset, and generation."
            .to_owned()
    });
    let symbol_line = start
        .checked_add(options.offset)
        .context("source start line overflow")?;
    let source_start_line = symbol_line
        .checked_sub(leading_count)
        .context("source leading line overflow")?;
    let end_line = if output.is_empty() {
        None
    } else if emitted == 0 {
        Some(symbol_line)
    } else {
        Some(
            start
                .checked_add(next - 1)
                .context("source end line overflow")?,
        )
    };
    let start_line = (!output.is_empty()).then_some(source_start_line);
    let preview = SourcePreviewView {
        start_line,
        end_line,
        total_body_lines: Some(body.len()),
        body_offset: Some(options.offset),
        body_lines: Some(emitted),
        leading_lines: Some(leading_count),
        next_source_offset: has_more.then_some(next),
        has_more,
        omitted_leading_lines: Some(available_leading.saturating_sub(leading_count)),
        omitted_body_lines: Some(body.len().saturating_sub(next)),
        truncated_line: false,
        continuation_hint: hint,
    };
    Ok((output, preview))
}

fn escaped_char_cost(ch: char) -> usize {
    match ch {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{08}' | '\u{0c}' => 2,
        ch if ch <= '\u{1f}' => 6,
        ch => ch.len_utf8(),
    }
}

fn symbol_range(node: &CodeNodeRefView, text: &str) -> Result<Option<std::ops::Range<usize>>> {
    let kind = node.kind.as_str();
    if kind == "file" || kind == NodeKind::Module.as_str() || kind == NodeKind::Component.as_str() {
        return Ok(None);
    }
    let path = node.path.as_str();
    let language = node.language.as_deref().context("invalid language")?;
    let profile = crate::languages::require(language)?;
    let start = usize::try_from(node.line).context("invalid start line")?;
    let name = node.name.as_str();
    let matches = crate::ast::default_extractor()
        .find_symbol_byte_ranges(profile, path, text, kind, start, name)?;
    let id = node.id.as_str();
    let selected = match crate::models::NodeId::stored_column(id, path, start, name) {
        None => matches.into_iter().next(),
        Some(column) => matches
            .into_iter()
            .find(|range| text[..range.start].rsplit('\n').next().unwrap_or("").len() == column),
    };
    if selected.is_none() && (id.starts_with("field:") || id.starts_with("template:")) {
        return Ok(None);
    }
    selected
        .map(Some)
        .context("indexed symbol boundary is unavailable; read the local file instead")
}

#[cfg(all(test, feature = "lang-python"))]
mod tests {
    use super::*;

    const FOREIGN_FIRST: &str = "mod foreign_first { impl crate::local_second::Store { pub fn foreign(&self) {} } } mod local_second { impl crate::local_second::Store { pub fn local(&self) {} }\n    pub struct Store;\n}\n";
    const LOCAL_FIRST: &str = "mod local_second { impl crate::local_second::Store { pub fn local(&self) {} } pub struct Store; } mod foreign_first { impl crate::local_second::Store { pub fn foreign(&self) {} } }\n";

    fn test_node(
        id: &str,
        kind: &str,
        name: &str,
        path: &str,
        end_line: usize,
        language: &str,
    ) -> CodeNodeRefView {
        CodeNodeRefView {
            node_id: None,
            id: id.to_owned(),
            kind: kind.to_owned(),
            name: name.to_owned(),
            qualname: name.to_owned(),
            path_id: None,
            path: path.to_owned(),
            line: 1,
            end_line: Some(i64::try_from(end_line).unwrap()),
            is_test: None,
            language: Some(language.to_owned()),
            generated: None,
            details: None,
            node_hash: None,
            owner_path_id: None,
        }
    }

    #[test]
    fn test_symbol_boundary_recovery_and_preview_resilience() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::store::schema::SCHEMA_DDL)
            .unwrap();
        let options = SourceOptions {
            enabled: true,
            leading_lines: 0,
            max_body_lines: 35,
            offset: 0,
        };
        for (id, kind, name, text, expected) in [
            (
                "type:case.py:1:Strategy",
                "type",
                "Strategy",
                "Strategy = Literal['direct']; neighbor = 1\n",
                "Strategy = Literal['direct']",
            ),
            (
                "py:case.py:1:pool_size",
                "variable",
                "pool_size",
                "pool_size = 3; neighbor = 1\n",
                "pool_size = 3",
            ),
            (
                "py:case.py:1:15:pool_size",
                "variable",
                "pool_size",
                "pool_size = 3; pool_size = 4; neighbor = 1\n",
                "pool_size = 4",
            ),
            (
                "type:case.py:1:Strategy",
                "type",
                "Strategy",
                "type Strategy = str; neighbor = 1\n",
                "type Strategy = str",
            ),
            (
                "field:case.py:1:Pool.size",
                "field",
                "size",
                "    self.size = (\n        3\n    )\n",
                "    self.size = (\n        3\n    )\n",
            ),
            (
                "rs:src/ops.rs:1:Store",
                "impl",
                "Store",
                "impl self::Store { fn get(&self) {} } pub struct Store;\n",
                "impl self::Store { fn get(&self) {} }",
            ),
            (
                "rs:src/ops.rs:1:Store",
                "impl",
                "Store",
                "impl crate::ops::Store {} pub struct Store;\n",
                "impl crate::ops::Store {}",
            ),
            // Same-line impls in sibling inline modules: each candidate is named in its own module.
            (
                "rs:src/lib.rs:1:Store",
                "impl",
                "Store",
                FOREIGN_FIRST,
                "impl crate::local_second::Store { pub fn local(&self) {} }",
            ),
            (
                "rs:src/lib.rs:1:crate::local_second::Store",
                "impl",
                "crate::local_second::Store",
                FOREIGN_FIRST,
                "impl crate::local_second::Store { pub fn foreign(&self) {} }",
            ),
            (
                "rs:src/lib.rs:1:Store",
                "impl",
                "Store",
                LOCAL_FIRST,
                "impl crate::local_second::Store { pub fn local(&self) {} }",
            ),
            (
                "rs:src/lib.rs:1:crate::local_second::Store",
                "impl",
                "crate::local_second::Store",
                LOCAL_FIRST,
                "impl crate::local_second::Store { pub fn foreign(&self) {} }",
            ),
        ] {
            let path = id.split(':').nth(1).unwrap();
            let language = match path.ends_with(".rs") {
                true if !cfg!(feature = "lang-rust") => continue,
                true => "rust",
                false => "python",
            };
            let node = test_node(id, kind, name, path, text.lines().count(), language);
            let (source, _) = source_preview(&conn, &node, text, &options, 8192).unwrap();
            assert_eq!(source, expected, "{id}");
        }
        if cfg!(feature = "lang-html") {
            let node = test_node(
                "template:case.html:1:strategy",
                "variable",
                "strategy",
                "case.html",
                1,
                "html",
            );
            let text = "{% set strategy = 'direct' %}\n";
            assert_eq!(
                source_preview(&conn, &node, text, &options, 8192)
                    .unwrap()
                    .0,
                text
            );
        }
        let unresolved = test_node(
            "py:case.py:1:missing",
            "function",
            "missing",
            "case.py",
            1,
            "python",
        );
        assert!(symbol_range(&unresolved, "# no declaration\n").is_err());
    }

    #[test]
    fn indexed_text_resolution_uses_whole_tokens_and_respects_preview_byte_cap() {
        let source = "fn prepared() {}\n// red line\n// red and blue\n";
        let resolved = resolve_indexed_text_match(source, 1, 3, "red blue", 4096)
            .unwrap()
            .expect("all-token line should match");
        assert_eq!(resolved.line, 3);
        assert_eq!(resolved.snippet, "// red and blue");
        assert!(resolved.preview.is_some());

        let split = "fn prepared() {}\nfn blue_later() {}\n";
        assert!(
            resolve_indexed_text_match(split, 1, 2, "red", 4096)
                .unwrap()
                .is_none(),
            "whole-token match must not hit substring 'red' in 'prepared'"
        );

        let accented = "fn cafeorder() {}\n// Caf\u{00e9}\n";
        let unicode_hit = resolve_indexed_text_match(accented, 1, 2, "cafe", 4096)
            .unwrap()
            .expect("unicode61 diacritic/case folding should match line 2");
        assert_eq!(unicode_hit.line, 2);

        for (sep, line) in [
            ('.', "a.needle.b\n"),
            ('_', "a_needle_b\n"),
            ('-', "a-needle-b\n"),
            ('/', "a/needle/b\n"),
        ] {
            let hit = resolve_indexed_text_match(line, 1, 1, "needle", 4096)
                .unwrap()
                .unwrap_or_else(|| {
                    panic!("separator '{sep}' must split token 'needle' in {line:?}")
                });
            assert_eq!(hit.line, 1);
        }

        let oversized = format!("// needle {}\n", "a".repeat(200));
        let capped = resolve_indexed_text_match(&oversized, 1, 1, "needle", 64)
            .unwrap()
            .unwrap();
        assert_eq!(capped.line, 1);
        assert!(capped.snippet.contains("needle"));
        assert!(
            capped.preview.is_none(),
            "oversized line must drop preview rather than exceed budget"
        );

        // Reuse of thread-local FTS5 handle must clear prior document lines cleanly and honor natural OR fallback.
        let second = "fn unrelated() {}\n// only blue here\n";
        assert!(
            resolve_indexed_text_match(second, 1, 2, "needle", 4096)
                .unwrap()
                .is_none(),
            "thread-local FTS5 table must not retain rows from prior calls"
        );
        let or_fallback = resolve_indexed_text_match(second, 1, 2, "red blue", 4096)
            .unwrap()
            .expect("natural query should fall back to OR without repopulating");
        assert_eq!(or_fallback.line, 2);

        // Corrupting the shared FTS5 table must propagate the SQLite error rather than
        // returning Ok(None), and subsequent calls must recover cleanly after slot reset.
        line_fts_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
            .expect("LINE_FTS initialized above")
            .execute_batch("DROP TABLE _line;")
            .unwrap();
        let err = resolve_indexed_text_match(source, 1, 3, "red blue", 4096)
            .err()
            .expect("missing _line FTS table must propagate SQLite error");
        assert!(
            err.to_string().contains("preview line FTS5 match failed"),
            "unexpected error context: {err:#}"
        );
        assert!(
            err.chain().any(|c| c.to_string().contains("_line")),
            "underlying SQLite error must mention _line: {err:#}"
        );
        assert_eq!(
            resolve_indexed_text_match(source, 1, 3, "red blue", 4096)
                .unwrap()
                .expect("recovery after reset FTS table should succeed")
                .line,
            3
        );
    }
}
