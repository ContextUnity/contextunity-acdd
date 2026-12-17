//! `ast_pattern` schema: a plain pattern string or a combinator tree of `any_of`, `not`, `inside`, `has`.

use acdd_core::errors::{AcddError, ErrorCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeSet;
use std::ops::Range;

const MAX_DEPTH: usize = 16;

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
}

impl AstCombinator {
    /// Child nodes with their path suffix (`any_of[i]`, `not`, ...), the one walk validation follows.
    fn children(&self) -> impl Iterator<Item = (String, &AstPatternSpec)> {
        let modifiers = [
            ("not", &self.not),
            ("inside", &self.inside),
            ("has", &self.has),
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
                ("not" | "inside" | "has", _) => match Self::from_value(value, &at) {
                    bad @ Self::Invalid(..) => return bad,
                    spec => match name {
                        "not" => combinator.not = Some(spec),
                        "inside" => combinator.inside = Some(spec),
                        _ => combinator.has = Some(spec),
                    },
                },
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
    /// `leaf` returns the exact byte spans of one leaf pattern in the file.
    pub fn eval(&self, leaf: &impl Fn(&str) -> Vec<Range<usize>>) -> Vec<Range<usize>> {
        let combinator = match self {
            Self::Pattern(pattern) => return Self::normalize(leaf(pattern)),
            Self::Invalid(..) => return Vec::new(),
            Self::Combinator(combinator) => combinator,
        };
        let mut spans = combinator.pattern.as_deref().map(leaf).unwrap_or_default();
        spans.extend(
            combinator
                .any_of
                .iter()
                .flatten()
                .flat_map(|child| child.eval(leaf)),
        );
        let mut spans = Self::normalize(spans);
        let enclosing = |outer: &Range<usize>, inner: &Range<usize>| {
            outer != inner && outer.start <= inner.start && inner.end <= outer.end
        };
        if let Some(excluded) = combinator.not.as_ref().map(|spec| spec.eval(leaf)) {
            spans.retain(|span| !excluded.contains(span));
        }
        if let Some(outers) = combinator.inside.as_ref().map(|spec| spec.eval(leaf)) {
            spans.retain(|span| outers.iter().any(|outer| enclosing(outer, span)));
        }
        if let Some(inners) = combinator.has.as_ref().map(|spec| spec.eval(leaf)) {
            spans.retain(|span| inners.iter().any(|inner| enclosing(span, inner)));
        }
        spans
    }

    fn normalize(mut spans: Vec<Range<usize>>) -> Vec<Range<usize>> {
        spans.sort_by_key(|span| (span.start, span.end));
        spans.dedup();
        spans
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
        let leaf = |pattern: &str| match pattern {
            "a" => vec![10..20, 0..5],
            "b" => vec![0..5, 30..40],
            "outer" => one(0, 50),
            "inner" => vec![12..14, 10..20],
            _ => Vec::new(),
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
}
