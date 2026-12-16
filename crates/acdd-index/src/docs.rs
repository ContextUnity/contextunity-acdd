use crate::models::DocSection;
use acdd_core::lint::{rule_entry_lines, ArchRuleSpec, RuleLayout};
use acdd_core::path_policy::normalize_rel_path;
use acdd_spec::frontmatter::split_frontmatter;
use anyhow::Result;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use serde::Deserialize;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::BTreeSet;

#[derive(Default, Deserialize)]
struct Frontmatter {
    doc_type: Option<String>,
    spec: Option<String>,
    title: Option<String>,
    status: Option<String>,
}

struct ActiveLink {
    line: usize,
    target_path: Option<String>,
    explicit_path: bool,
    range: Option<(usize, usize)>,
    occurrence: usize,
    claim_start: usize,
}

impl ActiveLink {
    fn open(
        source_path: &str,
        target: &str,
        line: usize,
        occurrence: usize,
        claim_start: usize,
    ) -> Self {
        let raw_path = target.split('#').next().unwrap_or_default();
        let explicit_path = !raw_path.is_empty();
        Self {
            line,
            target_path: explicit_path
                .then(|| normalize_claim_path(source_path, raw_path))
                .flatten(),
            explicit_path,
            range: line_anchor(target).and_then(|(raw_path, first, last)| {
                normalize_claim_path(source_path, &raw_path).map(|_| (first, last))
            }),
            occurrence,
            claim_start,
        }
    }

    /// Binds a code-span symbol claim inside this link to the link's target.
    fn annotate_claim(&self, claim: &mut Value) {
        claim["explicit_path"] = json!(self.explicit_path);
        claim["link_occurrence"] = json!(self.occurrence);
        claim["line"] = json!(self.line);
        if let Some(target_path) = &self.target_path {
            claim["target_path"] = json!(target_path);
        }
        if let Some((first, last)) = self.range {
            claim["start_line"] = json!(first);
            claim["end_line"] = json!(last);
        }
    }
}

fn heading_level_depth(level: pulldown_cmark::HeadingLevel) -> usize {
    match level {
        pulldown_cmark::HeadingLevel::H1 => 1,
        pulldown_cmark::HeadingLevel::H2 => 2,
        pulldown_cmark::HeadingLevel::H3 => 3,
        pulldown_cmark::HeadingLevel::H4 => 4,
        pulldown_cmark::HeadingLevel::H5 => 5,
        pulldown_cmark::HeadingLevel::H6 => 6,
    }
}

/// Render only parsed Markdown headings, preserving their hierarchy.
pub fn render_outline(source: &str) -> Result<String> {
    let split = split_frontmatter(source);
    let body = split.body;
    let mut lines = Vec::new();
    let mut current: Option<(usize, String)> = None;
    for event in Parser::new(body) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                current = Some((heading_level_depth(level), String::new()));
            }
            Event::Text(t) | Event::Code(t) if current.is_some() => {
                if let Some((_, title)) = &mut current {
                    title.push_str(&t);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, title)) = current.take() {
                    lines.push(format!("{} {}", "#".repeat(level), title));
                }
            }
            _ => {}
        }
    }
    Ok(lines.join("\n"))
}

struct SectionScanState<'a> {
    path: &'a str,
    spec_paths: &'a [String],
    known_zones: Option<&'a BTreeSet<String>>,
    line_starts: &'a [usize],
    body_offset: usize,
    meta: &'a Frontmatter,
    frontmatter_error: Option<&'a str>,
}

#[derive(Default)]
struct ScannedSectionEvents {
    symbols: Vec<String>,
    invariants: Vec<String>,
    citations: Vec<Value>,
    symbol_claims: Vec<Value>,
    arch_rules: Vec<Value>,
    arch_rule_errors: Vec<Value>,
    rule_refs: Vec<Value>,
    fenced_line_ranges: Vec<(usize, usize)>,
}

fn is_invariant_callout(quote: &str) -> bool {
    quote.contains("Invariant:")
        && ["[!IMPORTANT]", "[!WARNING]", "[!NOTE]"]
            .iter()
            .any(|alert| quote.contains(alert))
}

fn is_rule_id_ref(token: &str) -> bool {
    if let Some(rest) = token.strip_prefix("ARCH-") {
        return !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    }
    if crate::languages::for_path(std::path::Path::new(token)).is_some()
        || [".md", ".txt", ".sqlite"]
            .iter()
            .any(|ext| token.ends_with(ext))
    {
        return false;
    }
    use acdd_core::lint::RuleDecl;
    if RuleDecl::is_non_rule_key(token) {
        return false;
    }
    RuleDecl::find(token).is_some()
        || RuleDecl::namespaces().any(|prefix| {
            token.strip_prefix(prefix).is_some_and(|rest| {
                !rest.is_empty()
                    && rest
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            })
        })
}

struct DocSectionEntryInput<'a> {
    index: usize,
    start: usize,
    title: &'a str,
    content: &'a str,
    mtime: f64,
}

struct SectionEventScanner<'a> {
    path: &'a str,
    base_offset: usize,
    line_starts: &'a [usize],
    known_zones: Option<&'a BTreeSet<String>>,
    seen_rule_ids: &'a mut BTreeSet<String>,
    active_fenced_block: Option<(usize, usize, bool, String)>,
    quote: String,
    in_quote: bool,
    active_link: Option<ActiveLink>,
    out: ScannedSectionEvents,
}

impl SectionEventScanner<'_> {
    fn line_at(&self, offset: usize) -> usize {
        let pos = self.base_offset + offset;
        self.line_starts
            .partition_point(|&start_pos| start_pos <= pos)
    }

    fn finish_fenced_block(&mut self, range_end: usize) {
        let Some((block_start, start_line, is_acdd_rule, yaml)) = self.active_fenced_block.take()
        else {
            return;
        };
        let end_offset = range_end.saturating_sub(1).max(block_start);
        self.out
            .fenced_line_ranges
            .push((start_line, self.line_at(end_offset)));
        if is_acdd_rule {
            parse_acdd_rule_block(
                &yaml,
                start_line,
                self.known_zones,
                self.seen_rule_ids,
                &mut self.out.arch_rules,
                &mut self.out.arch_rule_errors,
            );
        }
    }

    fn finish_link(&mut self) {
        let Some(link) = self.active_link.take() else {
            return;
        };
        let label_count = self
            .out
            .symbol_claims
            .len()
            .saturating_sub(link.claim_start);
        for claim in &mut self.out.symbol_claims[link.claim_start..] {
            claim["label_count"] = json!(label_count);
        }
    }

    fn record_code_event(&mut self, value: &str, line: usize) {
        let trimmed = value.trim();
        if is_rule_id_ref(trimmed) {
            self.out
                .rule_refs
                .push(json!({"id": trimmed, "line": line}));
        }
        let name = value.trim_end_matches("()").trim();
        if is_symbol_token(name) {
            self.out.symbols.push(name.to_owned());
            let mut claim = json!({
                "name": name,
                "line": line,
                "explicit_path": false,
                "label_count": 1,
            });
            if let Some(link) = &self.active_link {
                link.annotate_claim(&mut claim);
            }
            self.out.symbol_claims.push(claim);
        }
        if self.in_quote {
            self.quote.push_str(value);
        }
    }

    fn handle_event(&mut self, event: Event<'_>, range: std::ops::Range<usize>) {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                let is_acdd_rule = info.split_whitespace().next() == Some("acdd-rule");
                self.active_fenced_block = Some((
                    range.start,
                    self.line_at(range.start),
                    is_acdd_rule,
                    String::new(),
                ));
            }
            Event::End(TagEnd::CodeBlock) => self.finish_fenced_block(range.end),
            Event::Text(value) => {
                if let Some((_, _, true, ref mut yaml)) = self.active_fenced_block {
                    yaml.push_str(&value);
                }
                if self.in_quote && self.active_fenced_block.is_none() {
                    self.quote.push_str(&value);
                }
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                let line = self.line_at(range.start);
                self.active_link = Some(ActiveLink::open(
                    self.path,
                    &dest_url,
                    line,
                    self.out.citations.len(),
                    self.out.symbol_claims.len(),
                ));
                self.out
                    .citations
                    .push(json!({"target": dest_url.to_string(), "line": line}));
            }
            Event::End(TagEnd::Link) => self.finish_link(),
            Event::Code(value) => self.record_code_event(&value, self.line_at(range.start)),
            Event::Start(Tag::BlockQuote) => {
                self.in_quote = true;
                self.quote.clear();
            }
            Event::End(TagEnd::BlockQuote) => {
                if is_invariant_callout(&self.quote) {
                    self.out.invariants.push(self.quote.trim().to_owned());
                }
                self.in_quote = false;
            }
            Event::SoftBreak | Event::HardBreak if self.in_quote => self.quote.push('\n'),
            _ => {}
        }
    }
}

fn scan_section_events(
    path: &str,
    content: &str,
    section_line: usize,
    base_offset: usize,
    line_starts: &[usize],
    known_zones: Option<&BTreeSet<String>>,
    seen_rule_ids: &mut BTreeSet<String>,
) -> ScannedSectionEvents {
    let mut scanner = SectionEventScanner {
        path,
        base_offset,
        line_starts,
        known_zones,
        seen_rule_ids,
        active_fenced_block: None,
        quote: String::new(),
        in_quote: false,
        active_link: None,
        out: ScannedSectionEvents::default(),
    };
    for (event, range) in Parser::new(content).into_offset_iter() {
        scanner.handle_event(event, range);
    }
    append_wikilinks(content, section_line, &mut scanner.out.citations);
    scanner.out.symbols.sort();
    scanner.out.symbols.dedup();
    scanner.out
}

fn build_doc_section_entry(
    state: &SectionScanState<'_>,
    entry: DocSectionEntryInput<'_>,
    seen_rule_ids: &mut BTreeSet<String>,
) -> (DocSection, Value) {
    let DocSectionEntryInput {
        index,
        start,
        title,
        content,
        mtime,
    } = entry;
    let base_offset = state.body_offset + start;
    let section_line = state
        .line_starts
        .partition_point(|&start_pos| start_pos <= base_offset);
    let section_end_line = section_line + content.lines().count().saturating_sub(1);
    let ScannedSectionEvents {
        symbols,
        invariants,
        citations,
        symbol_claims,
        arch_rules,
        arch_rule_errors,
        rule_refs,
        fenced_line_ranges,
    } = scan_section_events(
        state.path,
        content,
        section_line,
        base_offset,
        state.line_starts,
        state.known_zones,
        seen_rule_ids,
    );
    let declared_invariants = content
        .lines()
        .enumerate()
        .filter_map(|(offset, line)| {
            let line_num = section_line + offset;
            if fenced_line_ranges
                .iter()
                .any(|&(block_start, block_end)| line_num >= block_start && line_num <= block_end)
            {
                return None;
            }
            let id = invariant_id(line)?;
            let rule = line.trim().trim_start_matches(['-', '*']).trim();
            (!rule.is_empty()).then(|| json!({"id":id,"rule":rule,"line":line_num}))
        })
        .collect::<Vec<_>>();
    let is_invariant = !invariants.is_empty() || !declared_invariants.is_empty();
    let is_spec_doc = state.meta.spec.is_some() || is_spec_path(state.path, state.spec_paths);
    let inferred_doc_type = default_doc_type(state.path, state.spec_paths);
    let doc = DocSection {
        doc_id: format!("doc:{}:{index}", state.path),
        path: state.path.into(),
        section_title: title.to_owned(),
        doc_type: state
            .meta
            .doc_type
            .clone()
            .or_else(|| state.meta.spec.clone())
            .unwrap_or_else(|| inferred_doc_type.into()),
        content: content.into(),
        is_invariant,
        invariants,
        referenced_symbols: symbols,
        mtime,
        size: content.len() as u64,
    };
    let mut details = json!({
        "line":section_line,
        "end_line":section_end_line,
        "status":state.meta.status,
        "is_spec_doc":is_spec_doc,
        "citations":citations,
        "symbol_claims":symbol_claims,
        "declared_invariants":declared_invariants,
        "is_invariant":doc.is_invariant,
    });
    if let Some(ref spec) = state.meta.spec {
        details["spec"] = json!(spec);
    }
    if let Some(error) = state.frontmatter_error {
        details["frontmatter_error"] = json!(error);
    }
    if !arch_rules.is_empty() {
        details["arch_rules"] = json!(arch_rules);
    }
    if !arch_rule_errors.is_empty() {
        details["arch_rule_errors"] = json!(arch_rule_errors);
    }
    if !rule_refs.is_empty() {
        details["rule_refs"] = json!(rule_refs);
    }
    (doc, details)
}

/// Source-derived metadata retained on the generic document node with optional known architecture zones.
pub fn extract_with_details_with_zones(
    path: &str,
    source: &str,
    mtime: f64,
    spec_paths: &[String],
    known_zones: Option<&BTreeSet<String>>,
) -> Result<Vec<(DocSection, Value)>> {
    let split = split_frontmatter(source);
    let (frontmatter_yaml, body, body_offset) = (split.yaml, split.body, split.body_offset);
    let (meta, frontmatter_error) = match frontmatter_yaml {
        Some(yaml) => match serde_yaml::from_str::<Frontmatter>(yaml) {
            Ok(meta) => (meta, None),
            Err(err) => (Frontmatter::default(), Some(err.to_string())),
        },
        None => (Frontmatter::default(), None),
    };

    let mut headings = Vec::new();
    let mut current: Option<(usize, String)> = None;
    for (event, range) in Parser::new(body).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { .. }) => current = Some((range.start, String::new())),
            Event::Text(t) | Event::Code(t) if current.is_some() => {
                if let Some((_, title)) = &mut current {
                    title.push_str(&t);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((start, title)) = current.take() {
                    headings.push((start, title));
                }
            }
            _ => {}
        }
    }
    if headings.first().is_none_or(|(start, _)| *start > 0) {
        headings.insert(0, (0, meta.title.clone().unwrap_or_else(|| path.into())));
    }

    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let state = SectionScanState {
        path,
        spec_paths,
        known_zones,
        line_starts: &line_starts,
        body_offset,
        meta: &meta,
        frontmatter_error: frontmatter_error.as_deref(),
    };
    let mut seen_rule_ids = BTreeSet::new();
    let mut output = Vec::new();
    for (index, (start, title)) in headings.iter().enumerate() {
        let end = headings
            .get(index + 1)
            .map_or(body.len(), |(start, _)| *start);
        let content = &body[*start..end];
        if content.trim().is_empty() {
            continue;
        }
        output.push(build_doc_section_entry(
            &state,
            DocSectionEntryInput {
                index,
                start: *start,
                title,
                content,
                mtime,
            },
            &mut seen_rule_ids,
        ));
    }
    Ok(output)
}

fn parse_acdd_rule_block(
    yaml: &str,
    start_line: usize,
    known_zones: Option<&BTreeSet<String>>,
    seen_rule_ids: &mut BTreeSet<String>,
    arch_rules: &mut Vec<Value>,
    arch_rule_errors: &mut Vec<Value>,
) {
    let mut error = |line: usize, message: String| {
        arch_rule_errors.push(json!({"line": line, "message": message}));
    };
    let mut layout = RuleLayout::SingleRule;
    let items = match serde_yaml::from_str::<serde_yaml::Value>(yaml) {
        Ok(serde_yaml::Value::Sequence(items)) if items.is_empty() => {
            error(
                start_line,
                "invalid acdd-rule YAML: empty rule sequence".to_owned(),
            );
            return;
        }
        Ok(serde_yaml::Value::Sequence(items)) => {
            layout = RuleLayout::RootSequence;
            items
        }
        Ok(other) => vec![other],
        Err(err) => {
            error(start_line, format!("invalid acdd-rule YAML: {err}"));
            return;
        }
    };
    let lines = rule_entry_lines(yaml, start_line + 1, items.len(), layout);
    for (item, line) in items.into_iter().zip(lines) {
        let spec = match serde_yaml::from_value::<ArchRuleSpec>(item) {
            Ok(spec) => spec,
            Err(err) => {
                error(line, format!("invalid acdd-rule schema: {err}"));
                continue;
            }
        };
        if let Err(err) = spec.validate(known_zones) {
            error(line, format!("invalid acdd-rule '{}': {err}", spec.id));
        } else if !seen_rule_ids.insert(spec.id.clone()) {
            error(
                line,
                format!("duplicate acdd-rule id '{}' in document", spec.id),
            );
        } else {
            arch_rules.push(json!({"line": line, "rule": spec}));
        }
    }
}

fn matches_spec_variant(variant: &str, relative: &str, rel_parts: &[&str]) -> bool {
    if variant.contains('*') || variant.contains('?') || variant.contains('[') {
        let dir_pat = variant.trim_end_matches("/**").trim_end_matches('/');
        return acdd_core::path_policy::glob_matches(&format!("{dir_pat}/**"), relative)
            && !acdd_core::file_roles::has_archive_segment(relative);
    }
    let spec_parts: Vec<&str> = variant.split('/').filter(|part| !part.is_empty()).collect();
    if spec_parts.is_empty()
        || rel_parts.len() <= spec_parts.len()
        || rel_parts[..spec_parts.len()] != spec_parts[..]
    {
        return false;
    }
    !acdd_core::file_roles::has_archive_segment(&rel_parts[spec_parts.len()..].join("/"))
}

/// Returns `true` when `path` is a non-archived Spec document under any configured `specs.*.path`.
fn is_spec_path(path: &str, spec_paths: &[String]) -> bool {
    let Some(relative) = normalize_rel_path(
        path.strip_prefix('[')
            .and_then(|rest| rest.split_once("]/").map(|(_, rel)| rel))
            .unwrap_or(path),
    ) else {
        return false;
    };
    let rel_parts: Vec<&str> = relative.split('/').collect();
    if matches!(rel_parts.last(), Some(&("README.md" | "AGENTS.md"))) {
        return false;
    }
    spec_paths
        .iter()
        .filter_map(|raw| normalize_rel_path(raw))
        .flat_map(|spec_norm| acdd_core::path_policy::expand_glob_braces(&spec_norm))
        .any(|variant| matches_spec_variant(&variant, &relative, &rel_parts))
}

/// Returns the default `doc_type` inferred from path and configured `specs.*.path` when frontmatter omits `doc_type`.
fn default_doc_type(path: &str, spec_paths: &[String]) -> &'static str {
    if is_spec_path(path, spec_paths) {
        "contract"
    } else {
        "guide"
    }
}

fn is_symbol_token(value: &str) -> bool {
    value
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || "_.:".contains(c))
}

pub(crate) fn line_anchor(target: &str) -> Option<(String, usize, usize)> {
    let (path, fragment) = target.split_once('#')?;
    let fragment = fragment.strip_prefix('L')?;
    let (first, last) = fragment.split_once("-L").unwrap_or((fragment, fragment));
    let first = first.parse::<usize>().ok()?;
    let last = last.parse::<usize>().ok()?;
    (first > 0 && last >= first && !path.is_empty()).then(|| (path.to_owned(), first, last))
}

fn split_workspace_prefix(source_path: &str) -> Option<(&str, &str)> {
    if source_path.starts_with('[') {
        let close = source_path.find("]/")? + 2;
        Some((&source_path[..close], &source_path[close..]))
    } else {
        Some(("", source_path))
    }
}

fn apply_target_segment(normalized: &mut String, prefix_len: usize, component: &str) -> Option<()> {
    match component {
        "" | "." => {}
        ".." => {
            if normalized.len() <= prefix_len {
                return None;
            }
            if let Some(separator) = normalized.rfind('/').filter(|&index| index >= prefix_len) {
                normalized.truncate(separator);
            } else {
                normalized.truncate(prefix_len);
            }
        }
        value if value.contains(':') => return None,
        value => {
            if !normalized.is_empty() && !normalized.ends_with('/') {
                normalized.push('/');
            }
            normalized.push_str(value);
        }
    }
    Some(())
}

pub(crate) fn resolve_document_target<'a>(
    source_path: &'a str,
    target: &str,
) -> Option<(Cow<'a, str>, String)> {
    if target.starts_with('/') || target.contains('\\') || target.contains('?') {
        return None;
    }
    let (target_path, anchor) = target.split_once('#').unwrap_or((target, ""));
    let (workspace_prefix, source_relative) = split_workspace_prefix(source_path)?;
    if target_path.is_empty() {
        return Some((Cow::Borrowed(source_path), markdown_slug(anchor)));
    }
    let mut normalized = String::with_capacity(
        workspace_prefix.len() + source_relative.len() + target_path.len() + 3,
    );
    normalized.push_str(workspace_prefix);
    let prefix_len = normalized.len();
    for component in std::path::Path::new(source_relative).parent()?.components() {
        let component = component.as_os_str().to_str()?;
        if normalized.len() > prefix_len && !normalized.ends_with('/') {
            normalized.push('/');
        }
        normalized.push_str(component);
    }
    for component in target_path.split('/') {
        apply_target_segment(&mut normalized, prefix_len, component)?;
    }
    if normalized.len() == prefix_len {
        return None;
    }
    if std::path::Path::new(&normalized).extension().is_none() {
        normalized.push_str(".md");
    }
    Some((Cow::Owned(normalized), markdown_slug(anchor)))
}

pub(crate) fn markdown_slug(anchor: &str) -> String {
    anchor
        .trim_start_matches('#')
        .chars()
        .filter_map(|character| {
            if character.is_alphanumeric() {
                Some(character.to_ascii_lowercase())
            } else if character.is_whitespace() || character == '-' {
                Some('-')
            } else {
                None
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_owned()
}

fn normalize_claim_path(source_path: &str, target_path: &str) -> Option<String> {
    if target_path.is_empty()
        || target_path.starts_with('/')
        || target_path.contains('\\')
        || target_path.contains(':')
    {
        return None;
    }
    let (workspace_prefix, source_relative) = split_workspace_prefix(source_path)?;
    let mut components = std::path::Path::new(source_relative)
        .parent()?
        .components()
        .filter_map(|component| component.as_os_str().to_str().map(str::to_owned))
        .collect::<Vec<_>>();
    for component in target_path.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                components.pop()?;
            }
            value => components.push(value.to_owned()),
        }
    }
    (!components.is_empty()).then(|| format!("{workspace_prefix}{}", components.join("/")))
}

fn invariant_id(line: &str) -> Option<&str> {
    let start = line.find("INV-")?;
    let rest = &line[start..];
    let (id, _) = rest.split_once(':')?;
    (id.len() > 4
        && id.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        }))
    .then_some(id)
}

fn append_wikilinks(content: &str, start_line: usize, citations: &mut Vec<Value>) {
    for (line_offset, line) in content.lines().enumerate() {
        let mut rest = line;
        let mut consumed = 0;
        while let Some(open) = rest.find("[[") {
            let after_open = open + 2;
            let Some(close) = rest[after_open..].find("]]") else {
                break;
            };
            let target = rest[after_open..after_open + close].trim();
            if !target.is_empty() {
                citations
                    .push(json!({"target":target,"line":start_line + line_offset,"wiki":true}));
            }
            let advance = after_open + close + 2;
            consumed += advance;
            rest = &line[consumed..];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_references_derive_from_builtin_declarations() {
        for (token, expected) in [
            ("arch.design_depth.tangle", true),
            ("syntax.cognitive_complexity_exceeded", true),
            ("dead_tails.some_future_rule", true),
            ("docs.duplicate_rule_id", true),
            ("ARCH-CORE-LEAF", true),
            ("docs.duplicat_rule_id", true),
            ("docs.links", false),
            ("docs.workspace_config", false),
            ("syntax.rs", false),
            ("config.loader", false),
        ] {
            assert_eq!(is_rule_id_ref(token), expected, "{token}");
        }
        for id in acdd_core::lint::BuiltinRuleId::ALL {
            assert!(is_rule_id_ref(id.as_str()), "{id}");
        }
    }

    #[test]
    fn default_doc_type_classifies_configured_spec_paths_and_exclusions() {
        let specs = vec![
            "docs/milestones".to_owned(),
            "docs/plans".to_owned(),
            "docs/rfcs".to_owned(),
            "extensions/*/docs/milestones".to_owned(),
        ];
        let cases = [
            ("docs/milestones/AC-001.md", "contract"),
            ("[linked]/docs/plans/PLAN-002.md", "contract"),
            ("docs/rfcs/RFC-003.md", "contract"),
            ("extensions/commerce/docs/milestones/EC-001.md", "contract"),
            (
                "extensions/commerce/docs/milestones/archive/EC-001.md",
                "guide",
            ),
            ("docs/milestones/archive/AC-001.md", "guide"),
            ("docs/milestones/Archive/AC-001.md", "guide"),
            ("docs/milestones/AC-001-archive.md", "contract"),
            ("docs/milestones/README.md", "guide"),
            ("docs/plans/AGENTS.md", "guide"),
            ("docs/architecture/README.md", "guide"),
            ("docs/contracts/legacy.md", "guide"),
        ];
        for (path, expected) in cases {
            assert_eq!(default_doc_type(path, &specs), expected, "{path}");
        }

        // Lightweight outline strips frontmatter and handles both ATX and Setext headings.
        let md = "---\ntitle: Spec\n----\n---\nTop\n===\n\n## Child `fn_a`\n\nSub\n---\n";
        assert_eq!(render_outline(md).unwrap(), "# Top\n## Child fn_a\n## Sub");

        // Malformed frontmatter surfaces frontmatter_error and declared INV- aligns is_invariant.
        let bad_fm = "---\ntitle: [unterminated\n---\n# Rules\n- INV-ONLY-DECLARED: must align.\n";
        let extracted =
            extract_with_details_with_zones("docs/rules.md", bad_fm, 0.0, &specs, None).unwrap();
        assert_eq!(extracted.len(), 1);
        let (doc, details) = &extracted[0];
        assert!(doc.is_invariant);
        assert_eq!(details["is_invariant"], json!(true));
        assert!(
            details["frontmatter_error"]
                .as_str()
                .is_some_and(|e| !e.is_empty()),
            "malformed frontmatter must record frontmatter_error: {details}"
        );
    }
}
