//! Per-scope test-assertion, skip, and suppression facts the single-pass walk collects from profile-declared syntax.

use crate::ast::string_literal::decode_string_literal;
use crate::ast::syntax::text;
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::types::{CompiledSyntaxGrammar, StringRole, SuppressionSpec, TestFactSpec};
use crate::models::{Node, NodeDetailKey};
use tree_sitter::Node as Syntax;

const MAX_LITERALS: usize = 16;
const MAX_LITERAL_BYTES: usize = 256;
const MAX_SUPPRESSIONS: usize = 64;

/// What one test marker of a scope is.
#[derive(Clone, Copy)]
enum Mark {
    Strict,
    Other,
    Skip,
}

/// Assertions and skip markers of one test scope, with the decoded expected literals of its strict assertions.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TestFacts {
    pub(crate) strict: usize,
    pub(crate) other: usize,
    pub(crate) skips: usize,
    pub(crate) literals: Vec<String>,
}

impl TestFacts {
    pub(crate) fn is_empty(&self) -> bool {
        self.strict + self.other + self.skips == 0
    }

    /// Counts the assertions of a helper the scope calls as its own.
    pub(crate) fn credit(&mut self, helper: &Self) {
        self.strict += helper.strict;
        self.other += helper.other;
    }

    fn mark(&mut self, mark: Mark) {
        match mark {
            Mark::Strict => self.strict += 1,
            Mark::Other => self.other += 1,
            Mark::Skip => self.skips += 1,
        }
    }

    fn add_literal(&mut self, literal: String) {
        if self.literals.len() < MAX_LITERALS {
            self.literals.push(literal);
        }
    }

    fn absorb(&mut self, inner: Self) {
        self.credit(&inner);
        self.skips += inner.skips;
        let room = MAX_LITERALS.saturating_sub(self.literals.len());
        self.literals.extend(inner.literals.into_iter().take(room));
    }
}

/// One suppression marker of a scope and whether it states a reason.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Suppression {
    pub marker: String,
    pub reason: bool,
    pub line: usize,
}

/// Collects the facts of the nodes entered inside one scope frame (callable, class, or module).
#[derive(Debug, Default)]
pub(crate) struct IntegrityTracker {
    tests: TestFacts,
    suppressions: Vec<Suppression>,
}

impl IntegrityTracker {
    /// Observes one node entered inside the scope.
    pub(crate) fn observe(
        &mut self,
        node: Syntax<'_>,
        kind: &str,
        syntax: &CompiledSyntaxGrammar,
        (source, offset): (&str, usize),
        profile: &dyn LanguageProfile,
    ) {
        if let Some(test) = syntax.test_facts {
            self.observe_test(node, kind, (test, syntax), source);
        }
        let marker = syntax
            .suppressions
            .and_then(|spec| suppression(node, kind, spec, syntax, source, profile));
        if let Some((marker, reason)) =
            marker.filter(|_| self.suppressions.len() < MAX_SUPPRESSIONS)
        {
            let line = node.start_position().row + offset + 1;
            self.suppressions.push(Suppression {
                marker,
                reason,
                line,
            });
        }
    }

    fn observe_test(
        &mut self,
        node: Syntax<'_>,
        kind: &str,
        (test, syntax): (&TestFactSpec, &CompiledSyntaxGrammar),
        source: &str,
    ) {
        let (callee, args) = if let Some(call) = test.macro_call.filter(|m| m.kind == kind) {
            let mut cursor = node.walk();
            let args = node
                .named_children(&mut cursor)
                .find(|child| child.kind() == call.arguments);
            (node.child_by_field_name(call.name), args)
        } else if let Some(call) = syntax.call_syntax(kind) {
            (
                crate::ast::fingerprints::callee_node(node, call, syntax),
                node.child_by_field_name(call.arguments),
            )
        } else if test.assertion_statements.contains(&kind) {
            self.tests.mark(Mark::Other);
            return;
        } else {
            return;
        };
        let name = callee.and_then(|callee| crate::ast::fingerprints::last_name(callee, source));
        let Some(name) = name else {
            return;
        };
        if test.skip_callees.contains(&name) {
            self.tests.mark(Mark::Skip);
        } else if test.strict_assertions.contains(&name) {
            self.tests.mark(Mark::Strict);
            self.expected_literals(args, (test.expected_operands, syntax), source);
        } else if test.assertions.contains(&name) {
            self.tests.mark(Mark::Other);
        }
    }

    fn expected_literals(
        &mut self,
        args: Option<Syntax<'_>>,
        (operands, syntax): (&[usize], &CompiledSyntaxGrammar),
        source: &str,
    ) {
        let Some(args) = args else {
            return;
        };
        let (mut cursor, mut position) = (args.walk(), 0);
        let expected = args.children(&mut cursor).filter(|arg| {
            position += usize::from(arg.kind() == ",");
            let role = syntax.string_role(arg.kind_id());
            let literal = matches!(role, Some(StringRole::Literal | StringRole::Concat));
            arg.is_named() && literal && operands.contains(&position)
        });
        for arg in expected {
            let literal = decode_string_literal(syntax, arg, source);
            let literal = literal.filter(|l| l.len() <= MAX_LITERAL_BYTES);
            if let Some(literal) = literal {
                self.tests.add_literal(literal);
            }
        }
    }

    /// Folds the facts of an anonymous scope (a callback with no node of its own) into this enclosing scope.
    pub(crate) fn absorb(&mut self, inner: Self) {
        self.tests.absorb(inner.tests);
        let room = MAX_SUPPRESSIONS.saturating_sub(self.suppressions.len());
        self.suppressions
            .extend(inner.suppressions.into_iter().take(room));
    }

    /// Publishes the scope's facts; the skip markers among the declaration's own decorators count as skips.
    pub(crate) fn publish(
        mut self,
        node: &mut Node,
        syntax: Option<&CompiledSyntaxGrammar>,
        profile: &dyn LanguageProfile,
    ) {
        if let Some(test) = syntax.and_then(|s| s.test_facts) {
            let decorators = node.detail_get(NodeDetailKey::DECORATORS);
            let skipping = decorators
                .and_then(|d| d.as_array())
                .into_iter()
                .flatten()
                .filter_map(|d| d.as_str())
                .filter(|raw| test.skip_attributes.contains(&decorator_name(profile, raw)));
            for _ in skipping {
                self.tests.mark(Mark::Skip);
            }
        }
        if !self.tests.is_empty() {
            node.set_detail(NodeDetailKey::TEST_FACTS, serde_json::json!(self.tests));
        }
        if !self.suppressions.is_empty() {
            node.set_detail(
                NodeDetailKey::SUPPRESSIONS,
                serde_json::json!(self.suppressions),
            );
        }
    }
}

/// The name an attribute or decorator is declared under: its normalized text up to the arguments.
fn decorator_name<'a>(profile: &dyn LanguageProfile, raw: &'a str) -> &'a str {
    let normalized = profile.normalize_decorator(raw);
    normalized
        .split(|c: char| c == '(' || c == '=' || c.is_whitespace())
        .next()
        .unwrap_or_default()
}

/// The suppression marker `node` is, with whether it states a reason.
fn suppression(
    node: Syntax<'_>,
    kind: &str,
    spec: &SuppressionSpec,
    syntax: &CompiledSyntaxGrammar,
    source: &str,
    profile: &dyn LanguageProfile,
) -> Option<(String, bool)> {
    let body = text(node, source);
    if spec.attribute_kinds.contains(&kind) {
        let name = decorator_name(profile, body);
        return spec.attributes.contains(&name).then(|| {
            let reason = states_reason(node, (syntax, source), spec.attribute_reason_key);
            (name.to_owned(), reason)
        });
    }
    if syntax
        .classify(node.kind_id())
        .is_some_and(|k| k.is_comment())
    {
        // The directive opens the comment: only delimiters and whitespace precede it.
        let directive = spec.comment_markers.iter().find_map(|marker| {
            let at = body.find(marker)?;
            let opening = body[..at].chars();
            let rest = &body[at + marker.len()..];
            let opens = opening
                .into_iter()
                .all(|c| c.is_whitespace() || c.is_ascii_punctuation());
            // The marker ends at a word boundary: `noqa_extra` is no `noqa`.
            let ends = !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_');
            (opens && ends).then_some((*marker, rest))
        });
        let (marker, rest) = directive?;
        let separator = spec.comment_reason_separator;
        let reason = rest.split_once(separator).is_some_and(|(_, reason)| {
            !separator.is_empty() && reason.chars().any(char::is_alphanumeric)
        });
        return Some((marker.to_owned(), reason));
    }
    let (_, cast) = spec
        .casts
        .iter()
        .find(|(cast_kind, _)| *cast_kind == kind)?;
    let target = node.named_child(node.named_child_count().checked_sub(1)?)?;
    (text(target, source) == *cast).then(|| (format!("as {cast}"), false))
}

/// Whether `node` assigns the identifier `key` a non-empty string literal (`key = "why"`).
fn states_reason(
    node: Syntax<'_>,
    (syntax, source): (&CompiledSyntaxGrammar, &str),
    key: &str,
) -> bool {
    let mut cursor = node.walk();
    let children: Vec<_> = node.children(&mut cursor).collect();
    let assigned = children.windows(3).any(|w| {
        let literal = decode_string_literal(syntax, w[2], source);
        let named = w[0].child_count() == 0 && text(w[0], source) == key;
        named
            && !key.is_empty()
            && w[1].kind() == "="
            && literal.is_some_and(|l| !l.trim().is_empty())
    });
    assigned
        || children
            .into_iter()
            .any(|c| states_reason(c, (syntax, source), key))
}

#[cfg(test)]
mod tests {
    use super::{Suppression, TestFacts};
    use crate::models::NodeDetailKey;

    /// Summed `(strict, other, skips)` and the `(marker, has reason)` suppressions of a source.
    type Found = ((usize, usize, usize), Vec<(String, bool)>);

    /// The facts of every scope of `source`; `None` when the language is not compiled.
    fn facts(path: &str, source: &str) -> Option<Found> {
        let language = crate::languages::for_path(std::path::Path::new(path))?;
        let typed = crate::ast::extract_typed(path, language.id(), source).ok()?;
        let (mut sum, mut markers) = ((0, 0, 0), Vec::new());
        for node in &typed.facts.nodes {
            let tests = node.details.get(NodeDetailKey::TEST_FACTS).cloned();
            let tests: TestFacts = tests
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            sum = (
                sum.0 + tests.strict,
                sum.1 + tests.other,
                sum.2 + tests.skips,
            );
            let found = node.details.get(NodeDetailKey::SUPPRESSIONS).cloned();
            let found: Vec<Suppression> = found
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            markers.extend(found.into_iter().map(|s| (s.marker, s.reason)));
        }
        Some((sum, markers))
    }

    #[rustfmt::skip]
    #[test]
    fn counts_follow_the_declared_language_vocabulary() {
        let noqa = |reason: bool| ("noqa".to_owned(), reason);
        for (path, source, expected, markers) in [
            ("t.rs", "#[ignore]\n#[test]\nfn a() {\n    let sample = \"#[ignore]\";\n    assert_eq!(sample, \"x\");\n    assert!(sample.len() > 0);\n}\n", (1, 1, 1), vec![]),
            ("t.rs", "#[expect(dead_code, reason = \"why\")]\nfn a() {}\n#[allow(unused)]\nfn b() {}\n", (0, 0, 0), vec![("expect".to_owned(), true), ("allow".to_owned(), false)]),
            ("t.py", "@pytest.mark.skip\ndef test_a(self):\n    self.assertEqual(a, b)\n    assert y\n    x = 1  # noqa: E501 -- long url\n    z = 2  # noqa\n", (1, 1, 1), vec![noqa(true), noqa(false)]),
            ("t.ts", "it.skip('a', () => {\n  expect(1).toBe(1);\n});\n// @ts-ignore\nconst x = y as any;\n", (1, 0, 1), vec![("@ts-ignore".to_owned(), false), ("as any".to_owned(), false)]),
            ("t.ts", "it('a', () => {\n  expect(a).toEqual('x');\n  expect(b).toBeTruthy();\n});\n", (1, 1, 0), vec![]),
            ("t.py", "z = 2  # prose that mentions noqa\n", (0, 0, 0), vec![]),
        ] {
            // A language whose feature is not compiled has no profile, hence no facts.
            let Some(found) = facts(path, source) else {
                continue;
            };
            assert_eq!(found, (expected, markers), "{path}");
        }
        // A language without declared test facts reports none.
        assert_eq!(facts("run.sh", "assert_eq 1 1\n").map(|f| f.0), Some((0, 0, 0)));
    }
}
