//! AST search pattern normalization, validation, and tree preparation.

use super::budget::SearchBudget;
use crate::languages::{AstSearchCapabilities, LanguageProfile};
use anyhow::Result;
use serde::Serialize;
use std::{fmt, ops::Range};
use tree_sitter::{Node as Syntax, Parser, Tree};

/// Byte and line coordinates for an unsupported AST pattern.
#[derive(Debug, Serialize)]
pub struct PatternErrorSpan {
    /// Zero-based byte offset in the submitted pattern.
    pub start_byte: usize,
    /// Exclusive zero-based byte offset in the submitted pattern.
    pub end_byte: usize,
    /// One-based starting line in the submitted pattern.
    pub start_line: usize,
    /// One-based starting column in the submitted pattern.
    pub start_column: usize,
    /// One-based ending line in the submitted pattern.
    pub end_line: usize,
    /// One-based ending column in the submitted pattern.
    pub end_column: usize,
}

/// Structured diagnostic returned when a pattern is outside its profile grammar.
#[derive(Debug, Serialize)]
pub struct PatternSearchDiagnostic {
    /// Stable machine-readable diagnostic code.
    pub code: &'static str,
    /// Registered language profile that rejected the pattern.
    pub language: String,
    /// Exact Tree-sitter error range mapped to the submitted pattern.
    pub span: PatternErrorSpan,
    /// Profile-specific next step for repairing or rewriting the pattern.
    pub hint: &'static str,
    /// Valid examples declared by the profile.
    pub examples: Vec<&'static str>,
}

impl fmt::Display for PatternSearchDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "AST pattern is unsupported for {} at bytes {}..{}: {}",
            self.language, self.span.start_byte, self.span.end_byte, self.hint
        )
    }
}

impl std::error::Error for PatternSearchDiagnostic {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PatternMode {
    Complete,
    Declaration,
    Fragment,
    Attribute,
}

struct NormalizedPattern {
    source: String,
    original_ranges: Vec<Range<usize>>,
    original_len: usize,
}

pub(super) struct PreparedPattern {
    pub(super) source: String,
    pub(super) tree: Tree,
    pub(super) mode: PatternMode,
    pub(super) fragment_range: Option<Range<usize>>,
    pub(super) declaration_prefix_end: Option<usize>,
}

fn normalize_search_pattern(pattern: &str) -> NormalizedPattern {
    let mut normalized = NormalizedPattern {
        source: String::new(),
        original_ranges: Vec::new(),
        original_len: pattern.len(),
    };
    let mut chars = pattern.char_indices().peekable();
    while let Some((start, character)) = chars.next() {
        if character == '$' {
            let mut count = 1;
            let mut token_end = start + character.len_utf8();
            while chars.peek().is_some_and(|(_, next)| *next == '$') {
                let (offset, dollar) = chars.next().expect("peeked dollar");
                token_end = offset + dollar.len_utf8();
                count += 1;
            }
            let name_start = token_end;
            for (offset, next) in pattern[token_end..].char_indices() {
                if !(next.is_ascii_alphanumeric() || next == '_') {
                    break;
                }
                token_end = name_start + offset + next.len_utf8();
            }
            let marker = if count > 1 {
                "__ACDD_MANY_"
            } else {
                "__ACDD_META_"
            };
            normalized.source.push_str(marker);
            normalized
                .original_ranges
                .extend((0..marker.len()).map(|_| start..token_end));
        } else {
            normalized.source.push(character);
            normalized
                .original_ranges
                .extend((start..start + character.len_utf8()).map(|byte| byte..byte + 1));
        }
    }
    normalized
}

impl NormalizedPattern {
    fn original_range(&self, range: Range<usize>) -> Range<usize> {
        if range.start >= range.end {
            let offset = self
                .original_ranges
                .get(range.start)
                .map_or(self.original_len, |origin| origin.start);
            return offset..offset;
        }
        let start = self
            .original_ranges
            .get(range.start)
            .map_or(self.original_len, |origin| origin.start);
        let end = self
            .original_ranges
            .get(range.end - 1)
            .map_or(self.original_len, |origin| origin.end);
        start..end
    }
}

fn source_position(source: &str, byte: usize) -> (usize, usize) {
    let mut line = 1;
    let mut column = 1;
    for byte in source.as_bytes().iter().take(byte.min(source.len())) {
        if *byte == b'\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

fn pattern_error_span(
    tree: &Tree,
    normalized: &NormalizedPattern,
    original: &str,
) -> PatternErrorSpan {
    let mut stack = vec![tree.root_node()];
    let mut selected: Option<Range<usize>> = None;
    while let Some(node) = stack.pop() {
        if node.is_error() && node.start_byte() < node.end_byte() {
            let range = node.start_byte()..node.end_byte();
            if selected
                .as_ref()
                .is_none_or(|current| range.len() < current.len())
            {
                selected = Some(range);
            }
        }
        let mut cursor = node.walk();
        stack.extend(node.children(&mut cursor));
    }
    let normalized_range = selected.unwrap_or(tree.root_node().byte_range());
    let original_range = normalized.original_range(normalized_range);
    let start_byte = original_range.start.min(original.len());
    let end_byte = original_range.end.min(original.len()).max(start_byte);
    let (start_line, start_column) = source_position(original, start_byte);
    let (end_line, end_column) = source_position(original, end_byte);
    PatternErrorSpan {
        start_byte,
        end_byte,
        start_line,
        start_column,
        end_line,
        end_column,
    }
}

fn pattern_diagnostic(
    profile: &dyn LanguageProfile,
    tree: &Tree,
    normalized: &NormalizedPattern,
    original: &str,
) -> PatternSearchDiagnostic {
    let capabilities = profile.ast_search_capabilities();
    PatternSearchDiagnostic {
        code: "unsupported_ast_pattern",
        language: profile.id().to_owned(),
        span: pattern_error_span(tree, normalized, original),
        hint: capabilities.diagnostic_hint,
        examples: capabilities.valid_examples.to_vec(),
    }
}

fn parse_pattern_candidate(
    parser: &mut Parser,
    source: &str,
    budget: &mut SearchBudget,
) -> Option<Tree> {
    if !budget.prepare_parser(parser) {
        return None;
    }
    parser.parse(source, None)
}

fn unwrap_pattern_node<'tree>(
    mut node: Syntax<'tree>,
    profile: &dyn LanguageProfile,
) -> Option<Syntax<'tree>> {
    while node.named_child_count() == 1 {
        let kind = node.kind();
        let is_wrapper = profile
            .syntax_grammar_spec_for_language(&node.language())
            .is_some_and(|spec| {
                spec.pattern_wrappers.contains(&kind) || spec.expression_wrappers.contains(&kind)
            });
        if !is_wrapper {
            break;
        }
        node = node.named_child(0)?;
    }
    Some(node)
}

fn exact_fragment_node<'tree>(tree: &'tree Tree, range: &Range<usize>) -> Option<Syntax<'tree>> {
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if node.start_byte() == range.start && node.end_byte() == range.end {
            return Some(node);
        }
        let mut cursor = node.walk();
        stack.extend(node.children(&mut cursor));
    }
    None
}

impl PreparedPattern {
    pub(super) fn node(&self, profile: &dyn LanguageProfile) -> Option<Syntax<'_>> {
        let node = match &self.fragment_range {
            Some(range) => exact_fragment_node(&self.tree, range)?,
            None => self.tree.root_node(),
        };
        unwrap_pattern_node(node, profile)
    }
}

fn strip_trailing_wildcard_body(pattern: &str) -> Option<&str> {
    let pattern = pattern.trim_end().strip_suffix('}')?;
    let (prefix, body) = pattern.rsplit_once('{')?;
    let name = body.trim().strip_prefix("$$$")?;
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some(prefix.trim_end())
}

fn complete_declaration_candidate(
    parser: &mut Parser,
    profile: &dyn LanguageProfile,
    normalized_source: &str,
    suffixes: &[&str],
    track_prefix_end: bool,
    budget: &mut SearchBudget,
) -> Option<PreparedPattern> {
    let capabilities = profile.ast_search_capabilities();
    for suffix in suffixes {
        let candidate_source = format!("{normalized_source}{suffix}");
        let candidate_tree = parse_pattern_candidate(parser, &candidate_source, budget)?;
        if candidate_tree.root_node().has_error() {
            continue;
        }
        let Some(node) = unwrap_pattern_node(candidate_tree.root_node(), profile) else {
            continue;
        };
        if capabilities.declaration_kinds.contains(&node.kind()) {
            // Parameters supplied only by completion must not constrain the signature.
            let declaration_prefix_end = track_prefix_end
                .then(|| {
                    node.child_by_field_name("parameters")
                        .filter(|parameters| parameters.start_byte() >= normalized_source.len())
                        .map(|_| normalized_source.len())
                })
                .flatten();
            return Some(PreparedPattern {
                source: candidate_source,
                tree: candidate_tree,
                mode: PatternMode::Declaration,
                fragment_range: None,
                declaration_prefix_end,
            });
        }
    }
    None
}

fn parse_declaration_completion(
    parser: &mut Parser,
    profile: &dyn LanguageProfile,
    normalized: &NormalizedPattern,
    budget: &mut SearchBudget,
) -> Option<PreparedPattern> {
    let capabilities = profile.ast_search_capabilities();
    if capabilities.declaration_kinds.is_empty() {
        return None;
    }
    let mut suffixes = capabilities.declaration_completions.to_vec();
    suffixes.push(";");
    complete_declaration_candidate(parser, profile, &normalized.source, &suffixes, true, budget)
}

fn prepare_valid_pattern_tree(
    parser: &mut Parser,
    profile: &dyn LanguageProfile,
    capabilities: &AstSearchCapabilities,
    normalized_source: String,
    tree: Tree,
    budget: &mut SearchBudget,
) -> PreparedPattern {
    let root = unwrap_pattern_node(tree.root_node(), profile);
    let is_bodyless_decl = root.is_some_and(|node| {
        capabilities.declaration_kinds.contains(&node.kind())
            && !node
                .named_children(&mut node.walk())
                .any(|child| capabilities.declaration_body_kinds.contains(&child.kind()))
    });
    if is_bodyless_decl {
        if let Some(completed) = complete_declaration_candidate(
            parser,
            profile,
            &normalized_source,
            capabilities.declaration_completions,
            false,
            budget,
        ) {
            return completed;
        }
    }
    let mode = root.map_or(PatternMode::Complete, |node| {
        if capabilities.attribute_kinds.contains(&node.kind()) {
            PatternMode::Attribute
        } else if capabilities.declaration_kinds.contains(&node.kind()) {
            PatternMode::Declaration
        } else {
            PatternMode::Complete
        }
    });
    PreparedPattern {
        source: normalized_source,
        tree,
        mode,
        fragment_range: None,
        declaration_prefix_end: None,
    }
}

fn probe_fragment_pattern(
    parser: &mut Parser,
    prefix: &str,
    suffix: &str,
    pattern: &str,
    normalized_source: &str,
    budget: &mut SearchBudget,
) -> Option<Option<PreparedPattern>> {
    for complete_semicolon in [false, true] {
        if complete_semicolon && pattern.trim_end().ends_with(';') {
            break;
        }
        let fragment = if complete_semicolon {
            format!("{};\n", normalized_source.trim_end())
        } else {
            normalized_source.to_owned()
        };
        let mut candidate_source =
            String::with_capacity(prefix.len() + fragment.len() + suffix.len());
        candidate_source.push_str(prefix);
        let fragment_start = candidate_source.len() + fragment.len() - fragment.trim_start().len();
        candidate_source.push_str(&fragment);
        let fragment_end = candidate_source.len() - (fragment.len() - fragment.trim_end().len());
        candidate_source.push_str(suffix);
        let Some(candidate_tree) = parse_pattern_candidate(parser, &candidate_source, budget)
        else {
            return Some(None);
        };
        if candidate_tree.root_node().has_error() {
            continue;
        }
        let range = fragment_start..fragment_end;
        if exact_fragment_node(&candidate_tree, &range)
            .is_some_and(|node| !node.has_error() && !node.is_missing())
        {
            return Some(Some(PreparedPattern {
                source: candidate_source,
                tree: candidate_tree,
                mode: PatternMode::Fragment,
                fragment_range: Some(range),
                declaration_prefix_end: None,
            }));
        }
    }
    None
}

pub(super) fn prepare_search_pattern(
    parser: &mut Parser,
    profile: &dyn LanguageProfile,
    pattern: &str,
    budget: &mut SearchBudget,
) -> Result<Option<PreparedPattern>> {
    let normalized = normalize_search_pattern(pattern);
    let Some(tree) = parse_pattern_candidate(parser, &normalized.source, budget) else {
        return Ok(None);
    };
    let capabilities = profile.ast_search_capabilities();
    if !tree.root_node().has_error() {
        return Ok(Some(prepare_valid_pattern_tree(
            parser,
            profile,
            &capabilities,
            normalized.source,
            tree,
            budget,
        )));
    }

    if let Some(prepared) = parse_declaration_completion(parser, profile, &normalized, budget) {
        return Ok(Some(prepared));
    }
    if !capabilities.declaration_kinds.is_empty() {
        if let Some(prefix) = strip_trailing_wildcard_body(pattern) {
            let prefix = normalize_search_pattern(prefix);
            if let Some(prepared) = parse_declaration_completion(parser, profile, &prefix, budget) {
                return Ok(Some(prepared));
            }
        }
    }

    if let Some(probe) = capabilities.fragment_probe {
        if let Some(outcome) = probe_fragment_pattern(
            parser,
            probe.prefix,
            probe.suffix,
            pattern,
            &normalized.source,
            budget,
        ) {
            return Ok(outcome);
        }
    }

    Err(anyhow::Error::new(pattern_diagnostic(
        profile,
        &tree,
        &normalized,
        pattern,
    )))
}
