//! The language knowledge a string literal in shared code can repeat, enumerated from the loaded profiles.

use super::profile::LanguageProfile;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// Kind of language knowledge a literal repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Knowledge {
    NodeKind,
    Keyword,
    LanguageId,
    SyntaxToken,
}

impl Knowledge {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::NodeKind => "grammar node kind",
            Self::Keyword => "keyword",
            Self::LanguageId => "language id",
            Self::SyntaxToken => "syntax token",
        }
    }
}

/// Matches of one literal: each `(knowledge, language id)` pair, in deterministic order.
pub(crate) type Matches = BTreeSet<(Knowledge, &'static str)>;

/// The matches of every literal that repeats knowledge of `profiles`.
pub(crate) type Vocabulary = BTreeMap<String, Matches>;

/// The vocabulary of the loaded profiles, built once per process.
pub(crate) fn loaded() -> &'static Vocabulary {
    static LOADED: OnceLock<Vocabulary> = OnceLock::new();
    LOADED.get_or_init(|| build(super::profiles()))
}

/// Visible named kinds of every distinct grammar a profile parses its extensions with are node kinds; visible
/// anonymous identifier-like kinds are keywords (punctuation tokens are not); language ids and declared syntax
/// tokens come from the profile itself.
fn build(profiles: impl Iterator<Item = &'static dyn LanguageProfile>) -> Vocabulary {
    let mut vocabulary = Vocabulary::new();
    for profile in profiles {
        let id = profile.id();
        let mut add = |literal: &str, knowledge| {
            vocabulary
                .entry(literal.to_owned())
                .or_default()
                .insert((knowledge, id));
        };
        add(id, Knowledge::LanguageId);
        let spec = profile.syntax_grammar_spec();
        for token in spec.map_or(&[][..], |spec| spec.syntax_tokens) {
            add(token, Knowledge::SyntaxToken);
        }
        if !profile.has_grammar() {
            continue;
        }
        let mut grammars: Vec<tree_sitter::Language> = Vec::new();
        for extension in profile.extensions() {
            let grammar = profile.grammar(&format!("x.{extension}"));
            if !grammars.contains(&grammar) {
                grammars.push(grammar);
            }
        }
        for (grammar, kind) in grammars.iter().flat_map(|grammar| {
            (0..u16::try_from(grammar.node_kind_count()).unwrap_or(u16::MAX))
                .map(move |kind| (grammar, kind))
        }) {
            let Some(name) = grammar.node_kind_for_id(kind) else {
                continue;
            };
            let knowledge = match (grammar.node_kind_is_named(kind), name.as_bytes()) {
                _ if !grammar.node_kind_is_visible(kind) => continue,
                (true, _) => Knowledge::NodeKind,
                (false, [first, rest @ ..])
                    if (first.is_ascii_alphabetic() || *first == b'_')
                        && rest.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_') =>
                {
                    Knowledge::Keyword
                }
                _ => continue,
            };
            add(name, knowledge);
        }
    }
    vocabulary
}
