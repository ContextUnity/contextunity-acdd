//! `ast_pattern` schema: a plain pattern string or a combinator tree of `any_of`, `not`, `inside`,
//! `has`, `precedes`, `follows`, unifying `$VAR` bindings across the tree.

use acdd_core::errors::{AcddError, ErrorCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

const MAX_DEPTH: usize = 16;

/// One leaf match: exact byte span, the enclosing node's span, and the `$VAR` texts it bound.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AstMatch {
    pub span: Range<usize>,
    pub parent_span: Option<Range<usize>>,
    pub bindings: BTreeMap<String, String>,
}

impl AstMatch {
    /// `self` with `other`'s bindings merged in, or `None` when a shared `$VAR` differs.
    fn unify(&self, other: &Self) -> Option<Self> {
        let mut merged = self.clone();
        for (name, value) in &other.bindings {
            if merged
                .bindings
                .entry(name.clone())
                .or_insert_with(|| value.clone())
                != value
            {
                return None;
            }
        }
        Some(merged)
    }
}

/// Plain AST pattern, or a combinator object evaluated over exact byte spans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum AstPatternSpec {
    Pattern(String),
    Combinator(Box<AstCombinator>),
    /// Malformed input (nested field path, reason), kept so validation can name the owning rule.
    #[serde(skip)]
    #[schemars(skip)]
    Invalid(String, String),
}

/// One primary producer (`pattern` or `any_of`) narrowed conjunctively by `not`, `inside`, and `has`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct AstCombinator {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub any_of: Option<Vec<AstPatternSpec>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not: Option<AstPatternSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inside: Option<AstPatternSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has: Option<AstPatternSpec>,
    /// A sibling (same parent) match that starts at or after this match ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub precedes: Option<AstPatternSpec>,
    /// A sibling (same parent) match that ends at or before this match starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<AstPatternSpec>,
}

impl AstCombinator {
    /// Child nodes with their path suffix (`any_of[i]`, `not`, ...), the one walk validation follows.
    fn children(&self) -> impl Iterator<Item = (String, &AstPatternSpec)> {
        let modifiers = [
            ("not", &self.not),
            ("inside", &self.inside),
            ("has", &self.has),
            ("precedes", &self.precedes),
            ("follows", &self.follows),
        ];
        let any_of = self.any_of.iter().flatten().enumerate();
        let any_of = any_of.map(|(i, spec)| (format!("any_of[{i}]"), spec));
        any_of.chain(
            modifiers
                .into_iter()
                .filter_map(|(name, spec)| Some((name.to_owned(), spec.as_ref()?))),
        )
    }
}

impl<'de> Deserialize<'de> for AstPatternSpec {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_value(&Value::deserialize(deserializer)?, ""))
    }
}

impl AstPatternSpec {
    /// Parse one pattern node; the first malformed field (explicit null, wrong type, unknown key) wins.
    fn from_value(value: &Value, path: &str) -> Self {
        match value {
            Value::String(pattern) => Self::Pattern(pattern.clone()),
            Value::Mapping(map) => Self::from_object(map, path),
            _ => Self::Invalid(
                path.to_owned(),
                "must be a pattern string or an object".into(),
            ),
        }
    }

    fn from_object(map: &Mapping, path: &str) -> Self {
        let mut combinator = AstCombinator::default();
        for (key, value) in map {
            let Value::String(name) = key else {
                return Self::Invalid(path.to_owned(), "keys must be strings".into());
            };
            let name = name.as_str();
            let at = format!("{path}.{name}");
            let invalid = |why: &str| Self::Invalid(at.clone(), why.to_owned());
            match (name, value) {
                (_, Value::Null) => return invalid("must not be null"),
                ("pattern", Value::String(pattern)) => combinator.pattern = Some(pattern.clone()),
                ("pattern", _) => return invalid("must be a string"),
                ("any_of", Value::Sequence(items)) => match Self::from_list(items, &at) {
                    Ok(specs) => combinator.any_of = Some(specs),
                    Err(bad) => return bad,
                },
                ("any_of", _) => return invalid("must be a list"),
                ("not" | "inside" | "has" | "precedes" | "follows", _) => {
                    match Self::from_value(value, &at) {
                        bad @ Self::Invalid(..) => return bad,
                        spec => match name {
                            "not" => combinator.not = Some(spec),
                            "inside" => combinator.inside = Some(spec),
                            "has" => combinator.has = Some(spec),
                            "precedes" => combinator.precedes = Some(spec),
                            _ => combinator.follows = Some(spec),
                        },
                    }
                }
                _ => return invalid("is an unknown field"),
            }
        }
        Self::Combinator(Box::new(combinator))
    }

    fn from_list(items: &[Value], at: &str) -> Result<Vec<Self>, Self> {
        let parse = |(i, item): (usize, &Value)| match Self::from_value(item, &format!("{at}[{i}]"))
        {
            bad @ Self::Invalid(..) => Err(bad),
            spec => Ok(spec),
        };
        items.iter().enumerate().map(parse).collect()
    }
}

impl AstPatternSpec {
    /// Fail closed on empty leaves, a missing or doubled primary producer, and excessive nesting.
    pub fn validate(&self, ctx: &str) -> Result<(), AcddError> {
        let mut pending = vec![(self, ctx.to_owned(), 1)];
        while let Some((spec, ctx, depth)) = pending.pop() {
            let invalid = |what: &str| {
                Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx} {what}"),
                ))
            };
            if depth > MAX_DEPTH {
                return invalid("nests combinators deeper than 16 levels");
            }
            let combinator = match spec {
                Self::Pattern(pattern) if pattern.trim().is_empty() => {
                    return invalid("must not be an empty pattern")
                }
                Self::Pattern(_) => continue,
                Self::Invalid(path, why) => {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("{ctx}{path} {why}"),
                    ))
                }
                Self::Combinator(combinator) => combinator,
            };
            match (&combinator.pattern, &combinator.any_of) {
                (Some(pattern), None) if pattern.trim().is_empty() => {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("{ctx}.pattern must not be empty"),
                    ))
                }
                (Some(_), None) => {}
                (None, Some(any_of)) if !any_of.is_empty() => {}
                (Some(_), Some(_)) => return invalid("sets both 'pattern' and 'any_of'"),
                (None, Some(_)) => {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("{ctx}.any_of must not be empty"),
                    ))
                }
                (None, None) => return invalid("requires 'pattern' or a non-empty 'any_of'"),
            }
            let children = combinator.children();
            pending.extend(
                children.map(|(field, child)| (child, format!("{ctx}.{field}"), depth + 1)),
            );
        }
        Ok(())
    }

    /// Every distinct leaf pattern, including those under `not`, `inside`, and `has`.
    pub fn leaves(&self) -> BTreeSet<&str> {
        match self {
            Self::Pattern(pattern) => BTreeSet::from([pattern.as_str()]),
            Self::Invalid(..) => BTreeSet::new(),
            Self::Combinator(combinator) => combinator
                .pattern
                .as_deref()
                .into_iter()
                .map(|pattern| BTreeSet::from([pattern]))
                .chain(combinator.children().map(|(_, child)| child.leaves()))
                .flatten()
                .collect(),
        }
    }

    /// Spans kept by the combinator tree, sorted and deduplicated by `(start, end)`.
    ///
    /// `leaf` returns the matches (span, parent span, `$VAR` bindings) of one leaf pattern in the file.
    pub fn eval(&self, leaf: &impl Fn(&str) -> Vec<AstMatch>) -> Vec<Range<usize>> {
        let mut spans: Vec<_> = self
            .eval_matches(leaf)
            .into_iter()
            .map(|m| m.span)
            .collect();
        spans.dedup();
        spans
    }

    /// Matches kept by the tree; each `inside`/`has`/`precedes`/`follows` partner must unify its
    /// bindings with the match, and a match survives once per distinct unification.
    fn eval_matches(&self, leaf: &impl Fn(&str) -> Vec<AstMatch>) -> Vec<AstMatch> {
        let combinator = match self {
            Self::Pattern(pattern) => return Self::normalize(leaf(pattern)),
            Self::Invalid(..) => return Vec::new(),
            Self::Combinator(combinator) => combinator,
        };
        let mut found = combinator.pattern.as_deref().map(leaf).unwrap_or_default();
        found.extend(
            (combinator.any_of.iter().flatten()).flat_map(|child| child.eval_matches(leaf)),
        );
        let mut found = Self::normalize(found);
        if let Some(excluded) = combinator.not.as_ref().map(|spec| spec.eval_matches(leaf)) {
            found.retain(|m| !excluded.iter().any(|x| x.span == m.span));
        }
        let enclosing = |outer: &Range<usize>, inner: &Range<usize>| {
            outer != inner && outer.start <= inner.start && inner.end <= outer.end
        };
        let siblings = |a: &AstMatch, b: &AstMatch| a.parent_span == b.parent_span;
        type RelPredicate<'a> = dyn Fn(&AstMatch, &AstMatch) -> bool + 'a;
        let relations: [(&Option<AstPatternSpec>, &RelPredicate<'_>); 4] = [
            (&combinator.inside, &|m, p| enclosing(&p.span, &m.span)),
            (&combinator.has, &|m, p| enclosing(&m.span, &p.span)),
            (&combinator.precedes, &|m, p| {
                siblings(m, p) && m.span.end <= p.span.start
            }),
            (&combinator.follows, &|m, p| {
                siblings(m, p) && p.span.end <= m.span.start
            }),
        ];
        for (spec, related) in relations {
            let Some(partners) = spec.as_ref().map(|spec| spec.eval_matches(leaf)) else {
                continue;
            };
            found = (found.iter())
                .flat_map(|m| {
                    partners
                        .iter()
                        .filter(|p| related(m, p))
                        .filter_map(|p| m.unify(p))
                })
                .collect();
            found = Self::normalize(found);
        }
        found
    }

    fn normalize(mut matches: Vec<AstMatch>) -> Vec<AstMatch> {
        matches.sort_by(|a, b| {
            (a.span.start, a.span.end, &a.bindings).cmp(&(b.span.start, b.span.end, &b.bindings))
        });
        matches.dedup();
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(start: usize, end: usize) -> Vec<Range<usize>> {
        vec![Range { start, end }]
    }

    fn spec(yaml: &str) -> AstPatternSpec {
        serde_yaml::from_str(yaml).expect(yaml)
    }

    #[test]
    fn validation_matrix_fails_closed_and_keeps_plain_strings() {
        let deep = (0..MAX_DEPTH).fold("{ pattern: x }".to_owned(), |inner, _| {
            format!("{{ pattern: x, not: {inner} }}")
        });
        for (yaml, ok) in [
            ("'foo($X)'", true),
            ("{ pattern: foo, not: bar, inside: baz, has: qux }", true),
            ("{ any_of: [a, { pattern: b, has: c }] }", true),
            ("'  '", false),
            ("{ any_of: [] }", false),
            ("{}", false),
            ("{ not: foo }", false),
            ("{ inside: foo }", false),
            ("{ pattern: a, any_of: [b] }", false),
            ("{ pattern: a, any_of: [] }", false),
            ("{ pattern: a, not: ' ' }", false),
            ("{ any_of: [a, { has: c }] }", false),
            (deep.as_str(), false),
        ] {
            assert_eq!(spec(yaml).validate("rule 'r'").is_ok(), ok, "{yaml}");
        }
        assert!(spec("{ pattern: a, bogus: 1 }").validate("r").is_err());
        let plain = spec("'foo($X)'");
        assert_eq!(serde_json::to_value(&plain).unwrap(), "foo($X)");
    }

    #[test]
    fn malformed_fields_report_rule_id_and_nested_field_path() {
        for (yaml, expected) in [
            ("{ pattern: a, any_of: null }", ".any_of must not be null"),
            (
                "{ any_of: [a], pattern: null }",
                ".pattern must not be null",
            ),
            ("{ pattern: a, not: null }", ".not must not be null"),
            ("{ pattern: a, inside: null }", ".inside must not be null"),
            ("{ pattern: a, has: null }", ".has must not be null"),
            (
                "{ pattern: a, not: 42 }",
                ".not must be a pattern string or an object",
            ),
            ("{ pattern: 7 }", ".pattern must be a string"),
            ("{ pattern: a, any_of: b }", ".any_of must be a list"),
            (
                "{ pattern: a, inside: { bogus: b } }",
                ".inside.bogus is an unknown field",
            ),
            (
                "{ any_of: [a, { has: null }] }",
                ".any_of[1].has must not be null",
            ),
            ("{ pattern: a, any_of: [] }", "sets both"),
            ("{ any_of: [] }", ".any_of must not be empty"),
            (
                "{ any_of: [a, { pattern: b, not: { any_of: [] } }] }",
                ".any_of[1].not.any_of must not be empty",
            ),
            ("{ ? [x, y] : a }", " keys must be strings"),
            (
                "{ pattern: a, inside: { ? [x] : b } }",
                ".inside keys must be strings",
            ),
            (
                "{ pattern: a, inside: !tag b }",
                ".inside must be a pattern string or an object",
            ),
        ] {
            let err = spec(yaml)
                .validate("rule 'r1'.ast_pattern")
                .unwrap_err()
                .to_string();
            assert!(err.contains("rule 'r1'.ast_pattern"), "{yaml}: {err}");
            assert!(err.contains(expected), "{yaml}: {err}");
        }
    }

    #[test]
    fn eval_unions_excludes_and_nests_by_exact_byte_spans() {
        let spans = |pattern: &str| match pattern {
            "a" => vec![10..20, 0..5],
            "b" => vec![0..5, 30..40],
            "outer" => one(0, 50),
            "inner" => vec![12..14, 10..20],
            _ => Vec::new(),
        };
        let leaf = |pattern: &str| {
            (spans(pattern).into_iter())
                .map(|span| AstMatch {
                    span,
                    ..AstMatch::default()
                })
                .collect()
        };
        for (yaml, expected) in [
            ("a", vec![0..5, 10..20]),
            ("{ any_of: [a, b] }", vec![0..5, 10..20, 30..40]),
            ("{ any_of: [a, b], not: b }", one(10, 20)),
            (
                "{ any_of: [a, b], inside: outer }",
                vec![0..5, 10..20, 30..40],
            ),
            ("{ pattern: outer, inside: outer }", vec![]),
            ("{ pattern: a, has: inner }", one(10, 20)),
            (
                "{ any_of: [a, b], not: b, inside: outer, has: inner }",
                one(10, 20),
            ),
            (
                "{ pattern: a, inside: { any_of: [inner, a], not: a } }",
                vec![],
            ),
            (
                "{ any_of: [a, b], inside: { pattern: outer, has: b } }",
                vec![0..5, 10..20, 30..40],
            ),
        ] {
            assert_eq!(spec(yaml).eval(&leaf), expected, "{yaml}");
        }
        assert_eq!(
            spec("{ any_of: [a, { pattern: b, not: c }], has: d }").leaves(),
            BTreeSet::from(["a", "b", "c", "d"])
        );
    }

    #[test]
    fn eval_unifies_bindings_and_orders_siblings() {
        // (pattern, span, parent, bindings)
        type Row = (
            &'static str,
            Range<usize>,
            Option<Range<usize>>,
            &'static [(&'static str, &'static str)],
        );
        let rows: [Row; 8] = [
            ("call", 10..20, Some(0..50), &[("X", "v")]),
            ("call", 60..70, Some(0..50), &[("X", "w")]),
            ("fn", 0..50, None, &[("X", "v")]),
            ("fn", 55..90, None, &[("X", "other")]),
            ("first", 1..5, Some(0..50), &[("X", "v")]),
            ("second", 6..9, Some(0..50), &[("X", "v")]),
            ("second", 6..9, Some(0..30), &[("X", "v")]),
            ("tail", 40..45, Some(0..50), &[("X", "q")]),
        ];
        let leaf = |pattern: &str| {
            let hits = rows.iter().filter(|row| row.0 == pattern);
            hits.map(|(_, span, parent, bindings)| AstMatch {
                span: span.clone(),
                parent_span: parent.clone(),
                bindings: bindings
                    .iter()
                    .map(|(k, v)| ((*k).into(), (*v).into()))
                    .collect(),
            })
            .collect()
        };
        for (yaml, expected) in [
            // same `$X` text in pattern and inside keeps only the consistent pair
            ("{ pattern: call, inside: fn }", one(10, 20)),
            ("{ pattern: call, has: fn }", vec![]),
            ("{ pattern: first, precedes: second }", one(1, 5)),
            ("{ pattern: first, precedes: tail }", vec![]),
            ("{ pattern: second, follows: first }", one(6, 9)),
            ("{ pattern: first, follows: second }", vec![]),
            // three-leaf unification: pattern/inside/has all bind `$X`
            ("{ pattern: fn, has: call, inside: fn }", vec![]),
            (
                "{ pattern: fn, has: { pattern: call, follows: first } }",
                one(0, 50),
            ),
        ] {
            assert_eq!(spec(yaml).eval(&leaf), expected, "{yaml}");
        }
    }
}
