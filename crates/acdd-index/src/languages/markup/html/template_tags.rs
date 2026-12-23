use super::common::{source_node, NodeFields};
use crate::languages::manifests;
use crate::languages::template::TemplateTagKind;
use crate::models::{Facts, Reference};
use serde_json::json;

fn template_reference(path: &str, expression: String, kind: &str, line: usize) -> Reference {
    Reference {
        source: format!("module:{path}"),
        dynamic: false,
        expression,
        kind: kind.into(),
        line,
        column: 0,
        alias: None,
        module: None,
        receiver_hint: None,
        in_loop: false,
    }
}

fn emit_template_rule_reference(
    path: &str,
    kind: &str,
    name: &str,
    line: usize,
    facts: &mut Facts,
) {
    facts.push_reference(template_reference(
        path,
        format!("template.{kind}.{name}"),
        "references",
        line,
    ));
}

fn named_route_tag<'a>(content: &'a str, tag: &str) -> Option<&'a str> {
    let rest = content.strip_prefix(tag)?;
    if !rest.chars().next().is_some_and(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start();
    let quote = rest
        .chars()
        .next()
        .filter(|quote| matches!(quote, '\'' | '"'))?;
    let end = rest[quote.len_utf8()..].find(quote)? + quote.len_utf8();
    let name = &rest[quote.len_utf8()..end];
    if name.is_empty()
        || name.contains('\\')
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':'))
    {
        return None;
    }
    Some(name)
}

fn emit_named_route_reference(
    path: &str,
    name: &str,
    line: usize,
    facts: &mut Facts,
    rule: &manifests::syntax::SyntaxRule,
    expression_prefix: &str,
) {
    facts.push_reference(Reference {
        receiver_hint: Some(crate::models::ReceiverHint::NamedRoute {
            origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin {
                pack: rule.pack.clone(),
                rule: rule.id.to_string(),
            },
            key: name.to_owned(),
        }),
        ..template_reference(
            path,
            format!("{expression_prefix}{name}"),
            "references_route",
            line,
        )
    });
}

pub(super) fn emit_template_filters(content: &str, path: &str, line: usize, facts: &mut Facts) {
    let bytes = content.as_bytes();
    let mut quote = None;
    let mut offset = 0;
    while offset < bytes.len() {
        match (quote, bytes[offset]) {
            (Some(active), byte) if byte == active => quote = None,
            (Some(_), b'\\') => offset = (offset + 1).min(bytes.len() - 1),
            (None, b'\'' | b'"') => quote = Some(bytes[offset]),
            (None, b'|') if bytes.get(offset + 1) != Some(&b'|') => {
                let mut start = offset + 1;
                while bytes.get(start).is_some_and(u8::is_ascii_whitespace) {
                    start += 1;
                }
                let mut end = start;
                while bytes
                    .get(end)
                    .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                {
                    end += 1;
                }
                if let Some(name) = content
                    .get(start..end)
                    .filter(|name| valid_template_name(name))
                {
                    emit_template_rule_reference(path, "filter", name, line, facts);
                }
                offset = end.saturating_sub(1);
            }
            _ => {}
        }
        offset += 1;
    }
}

fn emit_template_load(
    path: &str,
    library: &str,
    selected: Option<&str>,
    line: usize,
    facts: &mut Facts,
) {
    facts.push_reference(Reference {
        alias: selected.map(str::to_owned),
        module: Some(library.to_owned()),
        ..template_reference(path, library.to_owned(), "template_loads", line)
    });
}

fn emit_template_loads(
    content: &str,
    path: &str,
    line: usize,
    facts: &mut Facts,
    dialect: &manifests::syntax::TemplateDialect,
) -> bool {
    let Some(rest) = after_directive(content, &dialect.load) else {
        return false;
    };
    let mut word_count = 0;
    let mut from_index = None;
    for (index, part) in rest.split_whitespace().enumerate() {
        if part == dialect.from && from_index.is_none() {
            from_index = Some(index);
        }
        word_count += 1;
    }
    if let Some(index) = from_index {
        if index == 0 || index + 2 != word_count {
            return false;
        }
        let Some(library) = rest.split_whitespace().nth(index + 1) else {
            return false;
        };
        if !valid_template_name(library)
            || !rest.split_whitespace().take(index).all(valid_template_name)
        {
            return false;
        }
        for name in rest.split_whitespace().take(index) {
            emit_template_load(path, library, Some(name), line, facts);
        }
    } else {
        if word_count == 0 || !rest.split_whitespace().all(valid_template_name) {
            return false;
        }
        for library in rest.split_whitespace() {
            emit_template_load(path, library, None, line, facts);
        }
    }
    true
}

fn emit_template_binding(
    path: &str,
    module: &str,
    name: &str,
    kind: &str,
    line: usize,
    facts: &mut Facts,
) {
    let id = crate::models::NodeId::new("template", path, line, name).to_string();
    facts.push_node(source_node(
        path,
        "html",
        NodeFields {
            id: id.clone(),
            kind: kind.into(),
            name: name.into(),
            qualname: format!("{module}.{name}"),
            line,
            end_line: line,
            details: json!({"template_binding": kind}),
        },
    ));
    facts.push_edge(crate::models::Edge {
        src: format!("module:{path}"),
        dst: id,
        kind: "contains".into(),
        path: path.into(),
        line,
        evidence: "template declaration".into(),
        confidence: "exact".into(),
        in_loop: false,
    });
}

fn emit_template_import_binding(
    path: &str,
    target: &str,
    name: &str,
    alias: &str,
    line: usize,
    facts: &mut Facts,
) {
    facts.push_reference(Reference {
        alias: Some(alias.into()),
        module: Some(target.into()),
        ..template_reference(path, name.into(), "template_bindings", line)
    });
}

fn quoted_template_target(input: &str) -> Option<(&str, &str)> {
    let input = input.trim_start();
    let quote = input
        .chars()
        .next()
        .filter(|quote| matches!(quote, '\'' | '"'))?;
    let remaining = &input[1..];
    let end = remaining.find(quote)?;
    let target = remaining.get(..end).filter(|target| !target.is_empty())?;
    Some((target, &remaining[end + 1..]))
}

fn emit_template_import_bindings(
    content: &str,
    path: &str,
    line: usize,
    facts: &mut Facts,
    dialect: &manifests::syntax::TemplateDialect,
) {
    if let Some(rest) = after_directive(content, &dialect.import) {
        let Some((target, suffix)) = quoted_template_target(rest) else {
            return;
        };
        if let Some(alias) = suffix
            .trim()
            .strip_prefix(dialect.alias.as_str())
            .and_then(|rest| rest.strip_prefix(' '))
            .map(str::trim)
            .filter(|alias| valid_template_name(alias))
        {
            emit_template_import_binding(path, target, "*", alias, line, facts);
        }
        return;
    }
    let Some(rest) = after_directive(content, &dialect.from) else {
        return;
    };
    let Some((target, suffix)) = quoted_template_target(rest) else {
        return;
    };
    let Some(imports) = after_directive(suffix.trim(), &dialect.import) else {
        return;
    };
    for entry in imports.split(',') {
        let mut words = entry.split_whitespace();
        let Some(name) = words.next().filter(|name| valid_template_name(name)) else {
            continue;
        };
        let alias = match words.next() {
            None => name,
            Some(keyword) if keyword == dialect.alias => {
                match words.next().filter(|alias| valid_template_name(alias)) {
                    Some(alias) if words.next().is_none() => alias,
                    _ => continue,
                }
            }
            _ => continue,
        };
        emit_template_import_binding(path, target, name, alias, line, facts);
    }
}

pub(super) fn emit_template_expression(path: &str, content: &str, line: usize, facts: &mut Facts) {
    let expression = content.trim();
    let expression = if valid_template_name(expression) {
        Some(format!("template.variable.{expression}"))
    } else if let Some((callee, arguments)) = expression.split_once('(') {
        let callee = callee.trim();
        let valid_callee = callee.split_once('.').map_or_else(
            || valid_template_name(callee),
            |(namespace, name)| valid_template_name(namespace) && valid_template_name(name),
        );
        (arguments.ends_with(')') && valid_callee).then(|| format!("template.macro.{callee}"))
    } else {
        None
    };
    if let Some(expression) = expression {
        facts.push_reference(template_reference(path, expression, "references", line));
    }
}

fn after_directive<'a>(content: &'a str, configured: &str) -> Option<&'a str> {
    let rest = content.strip_prefix(configured)?;
    rest.chars()
        .next()
        .is_some_and(char::is_whitespace)
        .then(|| rest.trim_start())
}

pub(super) fn directory_matches_path(path: &str, directory: &str) -> bool {
    path.strip_prefix(directory)
        .is_some_and(|suffix| suffix.starts_with('/'))
        || path.match_indices(directory).any(|(index, _)| {
            index > 0
                && path.as_bytes().get(index - 1) == Some(&b'/')
                && path.as_bytes().get(index + directory.len()) == Some(&b'/')
        })
}

pub(super) fn select_tag_dialect<'a>(
    tag_kind: TemplateTagKind,
    directive: &str,
    dialects: &[(
        &'a manifests::syntax::SyntaxRule,
        &'a manifests::syntax::TemplateDialect,
    )],
    owned: &[(
        &'a manifests::syntax::SyntaxRule,
        &'a manifests::syntax::TemplateDialect,
    )],
) -> Option<(
    &'a manifests::syntax::SyntaxRule,
    &'a manifests::syntax::TemplateDialect,
)> {
    if !owned.is_empty() {
        return (owned.len() == 1).then(|| owned[0]);
    }
    if tag_kind != TemplateTagKind::Statement {
        return (dialects.len() == 1).then(|| dialects[0]);
    }
    let mut matching = dialects.iter().copied().filter(|(_, dialect)| {
        [
            &dialect.assignment,
            &dialect.function,
            &dialect.import,
            &dialect.from,
            &dialect.load,
            &dialect.include,
            &dialect.extends,
        ]
        .iter()
        .any(|name| name.as_str() == directive)
            || dialect
                .scope_open
                .iter()
                .chain(&dialect.scope_close)
                .any(|name| name == directive)
    });
    if let Some(candidate) = matching.next() {
        matching.next().is_none().then_some(candidate)
    } else {
        (dialects.len() == 1).then(|| dialects[0])
    }
}

pub(super) struct StatementTagMeta<'a> {
    pub(super) path: &'a str,
    pub(super) module: &'a str,
    pub(super) content: &'a str,
    pub(super) directive: &'a str,
    pub(super) line: usize,
}

fn emit_top_level_statement_bindings(
    meta: &StatementTagMeta<'_>,
    dialect: &manifests::syntax::TemplateDialect,
    facts: &mut Facts,
) {
    if let Some(rest) = after_directive(meta.content, &dialect.assignment) {
        if let Some((name, value)) = rest.split_once('=') {
            let name = name.trim();
            if valid_template_name(name) && !value.trim().is_empty() {
                emit_template_binding(meta.path, meta.module, name, "variable", meta.line, facts);
            }
        }
    } else if let Some(rest) = after_directive(meta.content, &dialect.function) {
        if let Some((name, arguments)) = rest.split_once('(') {
            let name = name.trim();
            if valid_template_name(name) && arguments.trim_end().ends_with(')') {
                emit_template_binding(meta.path, meta.module, name, "function", meta.line, facts);
            }
        }
    }
    emit_template_import_bindings(meta.content, meta.path, meta.line, facts, dialect);
}

pub(super) fn process_statement_template_tag(
    meta: StatementTagMeta<'_>,
    facts: &mut Facts,
    named_route_rules: &[(&manifests::syntax::SyntaxRule, &String, &String)],
    dialect: Option<(
        &manifests::syntax::SyntaxRule,
        &manifests::syntax::TemplateDialect,
    )>,
    nested_scope: &mut usize,
) {
    for (rule, configured, expression_prefix) in named_route_rules {
        if let Some(name) = named_route_tag(meta.content, configured) {
            emit_named_route_reference(meta.path, name, meta.line, facts, rule, expression_prefix);
        }
    }
    let Some((_, dialect)) = dialect else { return };
    if dialect
        .scope_close
        .iter()
        .any(|name| name == meta.directive)
    {
        *nested_scope = nested_scope.saturating_sub(1);
    }
    if *nested_scope == 0 {
        emit_top_level_statement_bindings(&meta, dialect, facts);
    }
    if valid_template_name(meta.directive) {
        emit_template_rule_reference(meta.path, "tag", meta.directive, meta.line, facts);
    }
    emit_template_loads(meta.content, meta.path, meta.line, facts, dialect);
    for (name, relation) in [
        (&dialect.include, "includes"),
        (&dialect.extends, "extends"),
        (&dialect.import, "template_imports"),
        (&dialect.from, "template_imports"),
    ] {
        if let Some(target) = after_directive(meta.content, name).and_then(extract_template_target)
        {
            emit_template_reference(meta.path, target, relation, meta.line, facts);
        }
    }
    if dialect.scope_open.iter().any(|name| name == meta.directive)
        || (meta.directive == dialect.assignment && !meta.content.contains('='))
    {
        *nested_scope += 1;
    }
}

fn extract_template_target(input: &str) -> Option<&str> {
    let trimmed = input.trim();
    let quote = trimmed.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &trimmed[1..];
    let end = rest.find(quote)?;
    let target = &rest[..end];
    if target.is_empty() {
        None
    } else {
        Some(target)
    }
}

fn emit_template_reference(path: &str, target: &str, kind: &str, line: usize, facts: &mut Facts) {
    facts.push_reference(Reference {
        module: Some(target.to_owned()),
        ..template_reference(path, target.to_owned(), kind, line)
    });
}

pub(crate) fn valid_template_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}
