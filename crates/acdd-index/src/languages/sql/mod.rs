//! Dependency-free SQL declaration and table-reference extraction.
use super::profile::language_profile::LanguageProfile;
use super::types::{ImportPath, SyntaxContext};
use crate::ast::syntax::text;
use crate::models::{Edge, Facts, Node, Reference};
use anyhow::Result;

/// SQL scanner profile.
pub(crate) struct Sql;
/// The built-in SQL profile.
pub(crate) static SQL: Sql = Sql;

impl LanguageProfile for Sql {
    fn id(&self) -> &'static str {
        "sql"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["sql"]
    }
    fn has_grammar(&self) -> bool {
        false
    }
    fn grammar(&self, _: &str) -> tree_sitter::Language {
        unreachable!("SQL does not use a Tree-sitter grammar")
    }
    fn symbol_kind(&self, _: &str) -> Option<&'static str> {
        None
    }
    fn node_prefix(&self, _: &str) -> &'static str {
        "sql"
    }
    fn normalize_import(&self, _: &str, _: &str) -> Option<ImportPath> {
        None
    }
    fn extract_file(&self, path: &str, source: &str, _: &str, facts: &mut Facts) -> Result<()> {
        extract_schema(path, source, facts);
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Token<'a> {
    text: &'a str,
    line: usize,
}

fn tokens(source: &str) -> Vec<Token<'_>> {
    let bytes = source.as_bytes();
    let mut output = Vec::with_capacity((bytes.len() / 8).min(1024));
    let (mut i, mut line) = (0, 1);
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            line += usize::from(bytes[i] == b'\n');
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"--") {
            i = skip_line_comment(bytes, i);
            continue;
        }
        if bytes[i..].starts_with(b"/*") {
            let (next_i, newlines) = skip_block_comment(bytes, i + 2);
            line += newlines;
            i = next_i;
            continue;
        }
        let (start, token_line) = (i, line);
        if bytes[i] == b'$' {
            if let Some((next_i, newlines)) = scan_dollar_quoted(source, i) {
                line += newlines;
                i = next_i;
            } else {
                i = scan_identifier(bytes, i);
            }
        } else if matches!(bytes[i], b'\'' | b'"' | b'`' | b'[') {
            let (next_i, newlines) = scan_quoted_literal(bytes, i);
            line += newlines;
            i = next_i;
        } else if bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' {
            i = scan_identifier(bytes, i);
        } else {
            i += source[i..].chars().next().map_or(1, char::len_utf8);
        }
        output.push(Token {
            text: &source[start..i],
            line: token_line,
        });
    }
    output
}

fn skip_line_comment(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    i
}

fn skip_block_comment(bytes: &[u8], mut i: usize) -> (usize, usize) {
    let mut newlines = 0;
    while i < bytes.len() && !bytes[i..].starts_with(b"*/") {
        newlines += usize::from(bytes[i] == b'\n');
        i += 1;
    }
    ((i + 2).min(bytes.len()), newlines)
}

fn scan_dollar_quoted(source: &str, i: usize) -> Option<(usize, usize)> {
    let tag_end = source[i + 1..].find('$')?;
    if !source[i + 1..i + 1 + tag_end]
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    let delimiter = &source[i..=i + 1 + tag_end];
    let body_start = i + 2 + tag_end;
    let Some(close) = source[body_start..].find(delimiter) else {
        return Some((source.len(), 0));
    };
    let next = body_start + close + delimiter.len();
    let newlines = source[body_start..next]
        .bytes()
        .filter(|b| *b == b'\n')
        .count();
    Some((next, newlines))
}

fn scan_identifier(bytes: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$')) {
        i += 1;
    }
    i
}

fn is_sql_statement_starter(word: &[u8]) -> bool {
    [
        b"SELECT".as_slice(),
        b"WITH",
        b"INSERT",
        b"UPDATE",
        b"DELETE",
        b"CREATE",
        b"ALTER",
    ]
    .iter()
    .any(|keyword| word.eq_ignore_ascii_case(keyword))
}

fn scan_quoted_literal(bytes: &[u8], mut i: usize) -> (usize, usize) {
    let close = if bytes[i] == b'[' { b']' } else { bytes[i] };
    let mut newlines = 0usize;
    i += 1;
    while i < bytes.len() {
        newlines += usize::from(bytes[i] == b'\n');
        if bytes[i] == close {
            i += 1;
            if i < bytes.len() && bytes[i] == close {
                i += 1;
                continue;
            }
            break;
        }
        i += 1;
    }
    (i, newlines)
}

fn keyword(token: Option<&Token<'_>>, value: &str) -> bool {
    token.is_some_and(|t| {
        !t.text.starts_with(['\'', '"', '`', '[', '$']) && t.text.eq_ignore_ascii_case(value)
    })
}

fn name_at(tokens: &[Token<'_>], mut i: usize) -> Option<(String, usize)> {
    let component = |text: &str| {
        let unquoted = text.trim_matches(['"', '`', '[', ']']);
        if text.starts_with(['"', '`', '[']) {
            format!("\"{unquoted}\"")
        } else {
            unquoted.to_owned()
        }
    };
    if tokens.get(i)?.text.starts_with(['\'', '$']) {
        return None;
    }
    let mut name = component(tokens.get(i)?.text);
    if !name
        .trim_start_matches('"')
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
    {
        return None;
    }
    i += 1;
    while tokens.get(i).is_some_and(|t| t.text == ".") {
        name.push('.');
        name.push_str(&component(tokens.get(i + 1)?.text));
        i += 2;
    }
    Some((name, i))
}

/// Canonicalize segment identity: quoting controls case, not equality.
pub fn identifier_keys(name: &str) -> (String, String, bool) {
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut chars = name.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                part.push('"');
            }
            '"' => quoted = !quoted,
            '.' if !quoted => {
                parts.push(std::mem::take(&mut part));
            }
            _ if quoted => part.push(ch),
            _ => part.push(ch.to_ascii_lowercase()),
        }
    }
    parts.push(part);
    let encode = |part: &str| format!("{}:{part}", part.len());
    let short = encode(parts.last().expect("one identifier segment"));
    let qualified = parts.len() > 1;
    let full = parts.iter().map(|part| encode(part)).collect();
    (full, short, qualified)
}

fn short_name(name: &str) -> &str {
    let mut quoted = false;
    let mut start = 0;
    for (i, ch) in name.char_indices() {
        if ch == '"' {
            quoted = !quoted;
        }
        if ch == '.' && !quoted {
            start = i + 1;
        }
    }
    name[start..].trim_matches('"')
}

fn matching_parens(tokens: &[Token<'_>]) -> Option<Vec<Option<usize>>> {
    let mut matching = vec![None; tokens.len()];
    let mut stack = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        if token.text == "(" {
            stack.push(i);
        }
        if token.text == ")" {
            let open = stack.pop()?;
            matching[open] = Some(i);
        }
    }
    stack.is_empty().then_some(matching)
}

fn cte_definition(
    tokens: &[Token<'_>],
    matching: &[Option<usize>],
    pos: usize,
    end: usize,
) -> Option<(String, usize, usize)> {
    let (name, mut next) = name_at(tokens, pos)?;
    let (key, _, qualified) = identifier_keys(&name);
    if qualified {
        return None;
    }
    if tokens.get(next).is_some_and(|token| token.text == "(") {
        next = matching[next]? + 1;
    }
    if !keyword(tokens.get(next), "AS") {
        return None;
    }
    next += 1;
    next += usize::from(keyword(tokens.get(next), "NOT"));
    next += usize::from(keyword(tokens.get(next), "MATERIALIZED"));
    if !tokens.get(next).is_some_and(|token| token.text == "(") {
        return None;
    }
    let close = matching[next].filter(|close| *close < end)?;
    Some((key, next, close))
}

fn cte_events(
    tokens: &[Token<'_>],
) -> Option<std::collections::HashMap<usize, Vec<(String, bool)>>> {
    let matching = matching_parens(tokens)?;
    let mut stack = Vec::new();
    let mut events: std::collections::HashMap<usize, Vec<(String, bool)>> =
        std::collections::HashMap::new();
    for (i, token) in tokens.iter().enumerate() {
        if token.text == "(" {
            stack.push(i);
            continue;
        }
        if token.text == ")" {
            stack.pop();
            continue;
        }
        if !keyword(Some(token), "WITH") || (i > 0 && tokens[i - 1].text != "(") {
            continue;
        }
        let end = stack
            .last()
            .and_then(|open| matching[*open])
            .unwrap_or(tokens.len());
        let recursive = keyword(tokens.get(i + 1), "RECURSIVE");
        let mut pos = i + 1 + usize::from(recursive);
        loop {
            let (key, body, close) = cte_definition(tokens, &matching, pos, end)?;
            let visible = if recursive { body + 1 } else { close + 1 };
            events.entry(visible).or_default().push((key.clone(), true));
            events.entry(end).or_default().push((key, false));
            pos = close + 1;
            if !tokens.get(pos).is_some_and(|token| token.text == ",") {
                break;
            }
            pos += 1;
        }
    }
    Some(events)
}

fn find_with_operation_index(tokens: &[Token<'_>]) -> usize {
    if !keyword(tokens.first(), "WITH") {
        return 0;
    }
    let mut nesting = 0usize;
    for (i, token) in tokens.iter().enumerate().skip(1) {
        if token.text == "(" {
            nesting += 1;
        } else if token.text == ")" {
            nesting = nesting.saturating_sub(1);
        } else if nesting == 0
            && ["SELECT", "INSERT", "UPDATE", "DELETE"]
                .iter()
                .any(|word| keyword(Some(token), word))
        {
            return i;
        }
    }
    0
}

fn collect_update_mutation_use(
    tokens: &[Token<'_>],
    operation: usize,
    uses: &mut Vec<(String, &'static str, usize)>,
) -> bool {
    if !keyword(tokens.get(operation), "UPDATE") {
        return true;
    }
    let mut start = operation + 1 + usize::from(keyword(tokens.get(operation + 1), "ONLY"));
    let wrapped = tokens.get(start).is_some_and(|token| token.text == "(");
    start += usize::from(wrapped);
    if let Some((name, mut end)) = name_at(tokens, start) {
        if wrapped {
            if !tokens.get(end).is_some_and(|token| token.text == ")") {
                return false;
            }
            end += 1;
        }
        if keyword(tokens.get(end), "AS") {
            end += 2;
        } else if !keyword(tokens.get(end), "SET") && name_at(tokens, end).is_some() {
            end += 1;
        }
        if keyword(tokens.get(end), "SET") {
            uses.push((name, "mutates_table", tokens[operation].line));
        }
    }
    true
}

fn table_uses(tokens: &[Token<'_>]) -> Vec<(String, &'static str, usize)> {
    let mut uses = Vec::new();
    let has_with = tokens.iter().any(|t| keyword(Some(t), "WITH"));
    let (events, mut ctes) = if has_with {
        let Some(events) = cte_events(tokens) else {
            return uses;
        };
        (
            Some(events),
            std::collections::HashMap::<String, usize>::new(),
        )
    } else {
        (None, std::collections::HashMap::new())
    };
    let operation = find_with_operation_index(tokens);
    let mut relations = vec![false];
    let mut depth = 0usize;
    if !collect_update_mutation_use(tokens, operation, &mut uses) {
        return uses;
    }
    fn apply_cte_scope_events(
        events: Option<&std::collections::HashMap<usize, Vec<(String, bool)>>>,
        index: usize,
        ctes: &mut std::collections::HashMap<String, usize>,
    ) {
        let Some(changes) = events.and_then(|map| map.get(&index)) else {
            return;
        };
        for (key, add) in changes {
            let count = ctes.entry(key.clone()).or_default();
            if *add {
                *count += 1;
            } else {
                *count = count.saturating_sub(1);
            }
        }
    }

    fn push_sql_token_use(
        tokens: &[Token<'_>],
        i: usize,
        operation: usize,
        relations: &mut [bool],
        depth: usize,
        ctes: &std::collections::HashMap<String, usize>,
        uses: &mut Vec<(String, &'static str, usize)>,
    ) {
        let token = &tokens[i];
        let from = keyword(Some(token), "FROM");
        let join = keyword(Some(token), "JOIN");
        if from {
            relations[depth] = true;
        }
        if [
            "WHERE",
            "GROUP",
            "ORDER",
            "HAVING",
            "LIMIT",
            "UNION",
            "RETURNING",
            "SET",
        ]
        .iter()
        .any(|word| keyword(Some(token), word))
        {
            relations[depth] = false;
        }
        let kind = if from || join || (token.text == "," && relations[depth]) {
            Some(if from && i > 0 && keyword(tokens.get(i - 1), "DELETE") {
                "mutates_table"
            } else {
                "queries_table"
            })
        } else if keyword(Some(token), "INTO")
            && (keyword(tokens.get(operation), "INSERT")
                || keyword(tokens.get(operation), "REPLACE"))
        {
            Some("mutates_table")
        } else if keyword(Some(token), "REFERENCES") {
            Some("references_table")
        } else {
            None
        };
        let Some(kind) = kind else {
            return;
        };
        let mut next = i + 1;
        if keyword(tokens.get(next), "ONLY") {
            next += 1;
        }
        if let Some((name, _)) = name_at(tokens, next) {
            if ctes.is_empty() || {
                let (key, _, qualified) = identifier_keys(&name);
                qualified || ctes.get(&key).copied().unwrap_or_default() == 0
            } {
                uses.push((name, kind, token.line));
            }
        }
    }

    for (i, token) in tokens.iter().enumerate() {
        apply_cte_scope_events(events.as_ref(), i, &mut ctes);
        if token.text == "(" {
            depth += 1;
            relations.push(false);
            continue;
        }
        if token.text == ")" {
            if depth == 0 {
                return Vec::new();
            }
            depth -= 1;
            relations.pop();
            continue;
        }
        push_sql_token_use(
            tokens,
            i,
            operation,
            &mut relations,
            depth,
            &ctes,
            &mut uses,
        );
    }
    if depth > 0 {
        return Vec::new();
    }
    uses
}

/// Extract table names and relation kinds from an SQL statement.
fn extract_embedded_sql_tables(literal: &str) -> Vec<(String, &'static str)> {
    if literal.len() < 12 || !has_sql_statement(literal) {
        return Vec::new();
    }
    let tokens = tokens(literal);
    let statements = tokens.split(|token| token.text == ";");
    let mut output: Vec<_> = statements
        .clone()
        .filter(|statement| {
            statement
                .first()
                .is_some_and(|token| is_sql_statement_starter(token.text.as_bytes()))
        })
        .flat_map(table_uses)
        .map(|(name, kind, _)| (name, kind))
        .collect();
    for statement in statements {
        if !keyword(statement.first(), "CREATE") {
            continue;
        }
        let mut j = 1;
        if keyword(statement.get(j), "TEMP") || keyword(statement.get(j), "TEMPORARY") {
            j += 1;
        }
        if !keyword(statement.get(j), "TABLE") {
            continue;
        }
        j += 1;
        if keyword(statement.get(j), "IF")
            && keyword(statement.get(j + 1), "NOT")
            && keyword(statement.get(j + 2), "EXISTS")
        {
            j += 3;
        }
        if let Some((name, _)) = name_at(statement, j) {
            output.push((name.to_owned(), "defines_table"));
        }
    }
    output
}

fn skip_dollar_or_ident(bytes: &[u8], mut i: usize) -> usize {
    let start = i;
    i += 1;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'$' {
        i += 1;
        let delimiter = &bytes[start..i];
        while i < bytes.len() && !bytes[i..].starts_with(delimiter) {
            i += 1;
        }
        return (i + delimiter.len()).min(bytes.len());
    }
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$')) {
        i += 1;
    }
    i
}

// Match the statement boundaries used by `tokens`, without allocating tokens for
// ordinary prose. Comments and quoted values can contain semicolons.
fn has_sql_statement(source: &str) -> bool {
    let bytes = source.as_bytes();
    let mut i = 0;
    let mut first = true;
    while i < bytes.len() {
        let was_first = first;
        if bytes[i].is_ascii_whitespace() {
            i += 1;
        } else if bytes[i..].starts_with(b"--") {
            i = skip_line_comment(bytes, i);
        } else if bytes[i..].starts_with(b"/*") {
            i = skip_block_comment(bytes, i + 2).0;
        } else if bytes[i] == b';' {
            first = true;
            i += 1;
        } else if matches!(bytes[i], b'\'' | b'"' | b'`' | b'[') {
            i = scan_quoted_literal(bytes, i).0;
            first = false;
        } else if bytes[i] == b'$' {
            i = skip_dollar_or_ident(bytes, i);
            first = false;
        } else if bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' {
            let start = i;
            i = scan_identifier(bytes, i);
            if first && is_sql_statement_starter(&bytes[start..i]) {
                return true;
            }
            first = false;
        } else {
            first = false;
            i += 1;
        }
        if was_first && !first && !bytes[i..].contains(&b';') {
            return false;
        }
    }
    false
}

pub(super) fn extract_literal(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if !matches!(
        ctx.node.kind(),
        "string_literal" | "raw_string_literal" | "string" | "template_string"
    ) {
        return;
    }
    let raw = text(ctx.node, ctx.source);
    if raw.len() < 14 {
        return;
    }
    let Some(start) = raw.find(['\'', '"', '`']) else {
        return;
    };
    let quote = raw.as_bytes()[start] as char;
    let Some(end) = raw.rfind(quote).filter(|end| *end > start) else {
        return;
    };
    let literal = &raw[start + 1..end];
    let literal = if literal.len() >= 4
        && literal.as_bytes()[..2] == [quote as u8; 2]
        && literal.as_bytes()[literal.len() - 2..] == [quote as u8; 2]
    {
        &literal[2..literal.len() - 2]
    } else {
        literal
    };
    if raw[..start].contains('f') || (quote == '`' && literal.contains("${")) {
        return;
    }
    for (name, kind) in extract_embedded_sql_tables(literal) {
        if kind == "defines_table" {
            if let Some(owner) = facts.nodes.iter().find(|node| node.id == ctx.owner) {
                let (path, is_test) = (owner.path.clone(), owner.is_test);
                let id = format!("{path}:table:{name}");
                if !facts.nodes.iter().any(|node| node.id == id) {
                    facts.push_node(Node {
                        id: id.clone(),
                        kind: crate::models::tags::NodeKind::Table,
                        name: short_name(&name).to_owned(),
                        qualname: name.clone(),
                        path: path.clone(),
                        line: ctx.line(),
                        end_line: ctx.line(),
                        is_test,
                        language: crate::models::tags::LanguageId::Sql,
                        generated: true,
                        details: serde_json::Value::Null,
                        native_semantic: None,
                    });
                    facts.push_edge(Edge {
                        src: ctx.owner.into(),
                        dst: id,
                        kind: "contains".into(),
                        path,
                        line: ctx.line(),
                        evidence: "embedded SQL".into(),
                        confidence: "exact".into(),
                        in_loop: false,
                    });
                }
            }
        }
        reference(facts, ctx.owner, name, kind, ctx.line());
    }
}

/// Records a configured Rust macro's literal query and result-type candidate.
pub(super) fn extract_macro_type(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if ctx.node.kind() != "macro_invocation" {
        return;
    }
    let Some(name) = ctx.node.child_by_field_name("macro") else {
        return;
    };
    let macro_path = text(name, ctx.source);
    let Some(tree) = ctx
        .node
        .named_children(&mut ctx.node.walk())
        .find(|node| node.kind() == "token_tree")
    else {
        return;
    };
    let mut cursor = tree.walk();
    let mut children = tree.named_children(&mut cursor);
    let Some(ty) = children
        .next()
        .filter(|node| matches!(node.kind(), "identifier" | "type_identifier"))
    else {
        return;
    };
    let Some(literal) = children
        .next()
        .filter(|node| matches!(node.kind(), "string_literal" | "raw_string_literal"))
    else {
        return;
    };
    let raw = text(literal, ctx.source);
    let Some(start) = raw.find('"') else { return };
    let Some(end) = raw.rfind('"').filter(|end| *end > start) else {
        return;
    };
    for (name, kind) in extract_embedded_sql_tables(&raw[start + 1..end]) {
        if kind == "queries_table" {
            facts.push_reference(Reference {
                source: ctx.owner.into(),
                expression: name,
                kind: "sql_type_queries_table".into(),
                line: ctx.line(),
                column: ctx.node.start_position().column,
                alias: Some(text(ty, ctx.source).into()),
                module: Some(macro_path.into()),
                dynamic: false,
                receiver_hint: None,
                in_loop: false,
            });
        }
    }
}

fn reference(facts: &mut Facts, owner: &str, name: String, kind: &str, line: usize) {
    facts.push_reference(Reference {
        source: owner.into(),
        expression: name,
        kind: kind.into(),
        line,
        column: 0,
        alias: None,
        module: None,
        dynamic: false,
        receiver_hint: None,
        in_loop: false,
    });
}

fn extract_create_table_columns(
    statement: &[Token<'_>],
    after: usize,
) -> (Vec<String>, Vec<usize>, Vec<String>) {
    let mut columns = Vec::new();
    let mut column_lines = Vec::new();
    let mut primary = Vec::new();
    if !statement.get(after).is_some_and(|t| t.text == "(") {
        return (columns, column_lines, primary);
    }
    let mut depth = 0usize;
    let mut start = after + 1;
    for (end, token) in statement.iter().enumerate().skip(after + 1) {
        let value = token.text;
        if value == "(" {
            depth += 1;
            continue;
        }
        if value == ")" && depth > 0 {
            depth -= 1;
            continue;
        }
        if depth == 0 && matches!(value, "," | ")") {
            record_create_table_chunk(
                &statement[start..end],
                &mut columns,
                &mut column_lines,
                &mut primary,
            );
            start = end + 1;
            if value == ")" {
                break;
            }
        }
    }
    (columns, column_lines, primary)
}

fn record_create_table_chunk(
    chunk: &[Token<'_>],
    columns: &mut Vec<String>,
    column_lines: &mut Vec<usize>,
    primary: &mut Vec<String>,
) {
    if keyword(chunk.first(), "PRIMARY") && keyword(chunk.get(1), "KEY") {
        primary.extend(chunk.iter().skip(2).filter_map(|token| {
            let name = token.text.trim_matches(['"', '`', '[', ']']);
            name.as_bytes()
                .first()
                .filter(|b| b.is_ascii_alphabetic() || **b == b'_')
                .map(|_| name.to_owned())
        }));
    }
    let Some((column, _)) = name_at(chunk, 0) else {
        return;
    };
    if ["PRIMARY", "FOREIGN", "CONSTRAINT", "UNIQUE", "CHECK"]
        .iter()
        .any(|word| column.eq_ignore_ascii_case(word))
    {
        return;
    }
    columns.push(column.to_owned());
    column_lines.push(chunk[0].line);
    if chunk
        .windows(2)
        .any(|pair| keyword(pair.first(), "PRIMARY") && keyword(pair.get(1), "KEY"))
    {
        primary.push(column.to_owned());
    }
}

fn extract_create_statement(
    path: &str,
    module_owner: &str,
    statement: &[Token<'_>],
    facts: &mut Facts,
) {
    let mut pos = 1;
    if keyword(statement.get(pos), "TEMP") || keyword(statement.get(pos), "TEMPORARY") {
        pos += 1;
    }
    let kind = if keyword(statement.get(pos), "TABLE") {
        "table"
    } else if keyword(statement.get(pos), "VIEW") {
        "view"
    } else {
        return;
    };
    pos += 1;
    if keyword(statement.get(pos), "IF")
        && keyword(statement.get(pos + 1), "NOT")
        && keyword(statement.get(pos + 2), "EXISTS")
    {
        pos += 3;
    }
    let Some((name, after)) = name_at(statement, pos) else {
        return;
    };
    let id = format!("{path}:{kind}:{name}");
    let line = statement[pos].line;
    let (columns, column_lines, primary) = if kind == "table" {
        extract_create_table_columns(statement, after)
    } else {
        (Vec::new(), Vec::new(), Vec::new())
    };
    facts.push_node(Node {
        id: id.clone(),
        kind: crate::models::tags::NodeKind::parse(kind).expect("recognized SQL declaration kind"),
        name: short_name(&name).into(),
        qualname: name.clone(),
        path: path.into(),
        line,
        end_line: statement.last().map_or(line, |t| t.line),
        is_test: false,
        language: crate::models::tags::LanguageId::Sql,
        generated: false,
        details: serde_json::json!({"columns": columns, "primary_key": primary}),
        native_semantic: None,
    });
    facts.push_edge(Edge {
        src: module_owner.to_owned(),
        dst: id.clone(),
        kind: "contains".into(),
        path: path.into(),
        line,
        evidence: kind.into(),
        confidence: "exact".into(),
        in_loop: false,
    });
    for (column, column_line) in columns.iter().zip(column_lines) {
        let column_id = format!("{path}:column:{name}.{column}");
        facts.push_node(Node {
            id: column_id.clone(),
            kind: crate::models::tags::NodeKind::Column,
            name: column.clone(),
            qualname: format!("{name}.{column}"),
            path: path.into(),
            line: column_line,
            end_line: column_line,
            is_test: false,
            language: crate::models::tags::LanguageId::Sql,
            generated: false,
            details: serde_json::Value::Null,
            native_semantic: None,
        });
        facts.push_edge(Edge {
            src: id.clone(),
            dst: column_id,
            kind: "contains".into(),
            path: path.into(),
            line: column_line,
            evidence: "column".into(),
            confidence: "exact".into(),
            in_loop: false,
        });
    }
    for (name, relation, line) in table_uses(statement) {
        reference(facts, &id, name, relation, line);
    }
}

fn extract_alter_statement(
    path: &str,
    module_owner: &str,
    statement: &[Token<'_>],
    facts: &mut Facts,
) {
    if !keyword(statement.first(), "ALTER") || !keyword(statement.get(1), "TABLE") {
        return;
    }
    let Some((name, after)) = name_at(statement, 2) else {
        return;
    };
    reference(
        facts,
        module_owner,
        name.clone(),
        "mutates_table",
        statement[0].line,
    );
    if !keyword(statement.get(after), "ADD") {
        return;
    }
    let column_index = after + 1 + usize::from(keyword(statement.get(after + 1), "COLUMN"));
    let Some((column, _)) = name_at(statement, column_index) else {
        return;
    };
    if ["CONSTRAINT", "PRIMARY", "FOREIGN", "UNIQUE", "CHECK"]
        .iter()
        .any(|word| column.eq_ignore_ascii_case(word))
    {
        return;
    }
    let column_id = format!("{path}:column:{name}.{column}");
    let line = statement[column_index].line;
    facts.push_node(Node {
        id: column_id.clone(),
        kind: crate::models::tags::NodeKind::Column,
        name: column.clone(),
        qualname: format!("{name}.{column}"),
        path: path.into(),
        line,
        end_line: line,
        is_test: false,
        language: crate::models::tags::LanguageId::Sql,
        generated: false,
        details: serde_json::Value::Null,
        native_semantic: None,
    });
    facts.push_edge(Edge {
        src: module_owner.to_owned(),
        dst: column_id,
        kind: "contains".into(),
        path: path.into(),
        line,
        evidence: "alter column".into(),
        confidence: "exact".into(),
        in_loop: false,
    });
}

fn extract_schema(path: &str, source: &str, facts: &mut Facts) {
    let module_owner = format!("module:{path}");
    let tokens = tokens(source);
    for statement in tokens.split(|t| t.text == ";").filter(|s| !s.is_empty()) {
        if keyword(statement.first(), "CREATE") {
            extract_create_statement(path, &module_owner, statement, facts);
        } else {
            extract_alter_statement(path, &module_owner, statement, facts);
            for (name, relation, line) in table_uses(statement) {
                reference(facts, &module_owner, name, relation, line);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::extract_embedded_sql_tables;

    const TABLE_RELATION_CASES: &[(&str, &str, &str)] = &[
        ("SELECT * FROM public.orders", "public.orders", "queries_table"),
        ("SELECT * FROM orders, customers", "customers", "queries_table"),
        ("BEGIN; PRAGMA x=1; SELECT * FROM orders", "orders", "queries_table"),
        ("SET search_path TO shop; CREATE TABLE batch_table (id INT)", "batch_table", "defines_table"),
        ("INSERT OR REPLACE INTO orders VALUES (1)", "orders", "mutates_table"),
        ("UPDATE orders SET id = 1", "orders", "mutates_table"),
        ("COMMIT; SELECT * FROM orders", "orders", "queries_table"),
        ("ROLLBACK; UPDATE orders AS o SET id = 1", "orders", "mutates_table"),
        ("UPDATE ONLY orders o SET id = 1", "orders", "mutates_table"),
        ("WITH source AS (SELECT * FROM customers) UPDATE ONLY (orders) AS o SET id=1", "orders", "mutates_table"),
        ("SELECT * FROM orders o JOIN customers c ON c.id=o.id, inventory i", "inventory", "queries_table"),
        ("SELECT * FROM orders o, inventory i JOIN customers c ON c.id=i.id", "customers", "queries_table"),
        ("WITH temporary AS (SELECT * FROM orders) SELECT * FROM temporary JOIN inventory ON 1=1", "orders", "queries_table"),
        ("COMMIT; SELECT * FROM orders WHERE note = $$semi;colon$$", "orders", "queries_table"),
        ("SET x='semi;SELECT fake'; /* ; UPDATE ignored */ SELECT * FROM orders", "orders", "queries_table"),
        ("BEGIN; -- ; UPDATE ignored\nWITH rows AS (SELECT * FROM orders) SELECT * FROM rows", "orders", "queries_table"),
        ("SET x=$tag$; UPDATE ignored$tag$; SELECT * FROM orders", "orders", "queries_table"),
        ("DELETE FROM orders", "orders", "mutates_table"),
        ("CREATE TABLE IF NOT EXISTS orders (id INT)", "orders", "defines_table"),
    ];

    #[test]
    fn sql_statement_relation_matrix() {
        let mut cases: Vec<_> = TABLE_RELATION_CASES
            .iter()
            .map(|&(sql, name, relation)| (sql, vec![(name.to_owned(), relation)], false))
            .collect();
        cases.extend(
            [
                ("WITH temporary(id) AS (SELECT * FROM temporary) SELECT * FROM temporary", vec!["temporary"]),
                ("WITH RECURSIVE temporary(id) AS (SELECT * FROM temporary) SELECT * FROM temporary", vec![]),
                ("WITH temporary(id) AS (SELECT * FROM orders) SELECT * FROM public.temporary", vec!["orders", "public.temporary"]),
                ("WITH first_cte AS (SELECT * FROM orders), second_cte(id) AS (SELECT * FROM first_cte) SELECT * FROM second_cte", vec!["orders"]),
            ]
            .into_iter()
            .map(|(sql, names)| {
                (
                    sql,
                    names.into_iter().map(|name| (name.to_owned(), "queries_table")).collect(),
                    true,
                )
            }),
        );
        for (sql, expected, exact) in cases {
            let actual = extract_embedded_sql_tables(sql);
            if exact {
                assert_eq!(actual, expected, "{sql}");
            } else {
                for relation in expected {
                    assert!(actual.contains(&relation), "{sql}: {actual:?}");
                }
            }
        }
    }
}
