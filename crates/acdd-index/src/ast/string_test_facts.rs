//! Per-callable string-test fact collection driven by a profile's compiled string-test declarations.

use super::error_text;
use super::string_literal::decode_string_literal;
use super::syntax::{first_operand, text};
use crate::languages::types::{CompiledStringTests, CompiledSyntaxGrammar, StringRole};
use crate::models::string_test_facts::{StringTest, StringTestForm, StringTests};
use std::collections::BTreeSet;
use tree_sitter::Node as Syntax;

/// Literals longer than this are data, not classifier patterns, and are not recorded.
const MAX_LITERAL_CHARS: usize = 64;

/// A callable's string tests, the names its declared error-binding forms bind, and the names its tests'
/// receivers render as text; the two are matched in [`Self::finish`] so binding order never matters.
#[derive(Debug, Default)]
pub(crate) struct StringTestCollector {
    tests: StringTests,
    errors: BTreeSet<String>,
    /// `(ordinal of the test, name rendered as text by one of its receivers)`.
    rendered: Vec<(usize, String)>,
}

/// The tested string's expression, when the form has one, and the literal it is tested against.
type Test<'t> = (StringTestForm, String, Option<Syntax<'t>>);
type Context<'g> = (&'g CompiledSyntaxGrammar, &'g str);

impl StringTestCollector {
    /// Stores a test against a non-empty literal of at most [`MAX_LITERAL_CHARS`] and returns its ordinal.
    fn record(&mut self, ctx: Context<'_>, (form, literal, receiver): Test<'_>) -> Option<usize> {
        if literal.is_empty() || literal.chars().count() > MAX_LITERAL_CHARS {
            return None;
        }
        let ordinal = self.tests.count;
        self.tests.push(StringTest {
            form,
            literal,
            error_text: false,
        });
        if let Some(receiver) = receiver {
            self.receive(ctx, ordinal, receiver);
        }
        Some(ordinal)
    }

    /// Notes that test `ordinal` has `receiver` as a tested string, when it renders a name as text.
    fn receive(&mut self, (grammar, source): Context<'_>, ordinal: usize, receiver: Syntax<'_>) {
        let rendered = grammar
            .string_tests()
            .and_then(|tests| Some((tests, tests.errors.as_ref()?)))
            .and_then(|(tests, errors)| {
                error_text::rendered_name((grammar, tests, errors), receiver, source)
            });
        if let Some(name) = rendered {
            self.rendered.push((ordinal, name.to_owned()));
        }
    }

    /// The tests, those with a receiver rendering a name bound as an error anywhere in the callable marked.
    pub(crate) fn finish(self) -> StringTests {
        let mut tests = self.tests;
        let mut marked: Vec<_> = (self.rendered.iter())
            .filter(|(_, name)| self.errors.contains(name))
            .map(|&(ordinal, _)| ordinal)
            .collect();
        marked.sort_unstable();
        marked.dedup();
        tests.mark_error_texts(&marked);
        tests
    }
}

/// Records the string tests `node` expresses: a declared method call, comparison, or match arm against a literal.
pub(crate) fn observe(
    grammar: &CompiledSyntaxGrammar,
    node: Syntax<'_>,
    source: &str,
    out: &mut StringTestCollector,
) {
    let tests = grammar.string_tests();
    if let Some(errors) = tests.and_then(|tests| tests.errors.as_ref()) {
        error_text::observe_binding(errors, node, source, &mut out.errors);
    }
    let role = grammar.string_role(node.kind_id());
    let (Some(role), Some(tests)) = (role, tests) else {
        return;
    };
    let test = match role {
        StringRole::Call => call_test(grammar, tests, node, source),
        StringRole::Comparison => return comparison_tests(grammar, node, source, out),
        StringRole::Arm => arm_test(grammar, tests, node, source),
        _ => None,
    };
    if let Some(test) = test {
        out.record((grammar, source), test);
    }
}

/// `receiver.method("literal")` where `method` is a declared string-test method.
fn call_test<'t>(
    grammar: &CompiledSyntaxGrammar,
    tests: &CompiledStringTests,
    node: Syntax<'t>,
    source: &str,
) -> Option<Test<'t>> {
    let callee = node
        .child_by_field_id(tests.callee)
        .filter(|callee| grammar.string_role(callee.kind_id()) == Some(StringRole::Member))?;
    let name = text(callee.child_by_field_id(tests.member_name)?, source);
    let form = tests
        .methods
        .iter()
        .find_map(|(method, form)| (*method == name).then_some(*form))?;
    let argument = first_operand(node.child_by_field_id(tests.args)?)?;
    let literal = decode_string_literal(grammar, argument, source)?;
    Some((form, literal, first_operand(callee)))
}

/// Each declared operator of a comparison (chain) paired with its own adjacent operands, in one child pass:
/// an admitted left literal is the test and the right operand its tested string, else an admitted right
/// literal is, so a rejected literal never hides its neighbor. A right literal admitted under one form is not
/// recorded again as the next operator's left literal of that form; it takes the next right operand as a
/// second tested string, and an admissible literal there is recorded too.
fn comparison_tests(
    grammar: &CompiledSyntaxGrammar,
    node: Syntax<'_>,
    source: &str,
    out: &mut StringTestCollector,
) {
    let ctx = (grammar, source);
    let admit = |out: &mut StringTestCollector, form, literal: Syntax<'_>, receiver| {
        let literal = decode_string_literal(grammar, literal, source)?;
        out.record(ctx, (form, literal, receiver))
    };
    // The left operand, with the form and ordinal it was admitted under as the previous right literal.
    let (mut left, mut pending) = (None, None);
    let children = std::iter::successors(node.child(0), |child| child.next_sibling());
    for child in children.filter(|child| !child.is_extra()) {
        if let Some(StringRole::Operator(form)) = grammar.string_role(child.kind_id()) {
            pending = Some((form, left));
            continue;
        }
        let admitted = pending.take().and_then(|(form, left)| match left {
            Some((_, Some((admitted, ordinal)))) if admitted == form => {
                out.receive(ctx, ordinal, child);
                Some((form, admit(out, form, child, None)?))
            }
            _ => {
                let left = left.map(|(left, _)| left);
                if left
                    .and_then(|left| admit(out, form, left, Some(child)))
                    .is_some()
                {
                    return None;
                }
                Some((form, admit(out, form, child, left)?))
            }
        });
        left = Some((child, admitted));
    }
}

/// A declared match/switch arm whose pattern is a single literal: an equality test of the match's subject.
fn arm_test<'t>(
    grammar: &CompiledSyntaxGrammar,
    tests: &CompiledStringTests,
    node: Syntax<'t>,
    source: &str,
) -> Option<Test<'t>> {
    let pattern = node.child_by_field_id(tests.arm_pattern?)?;
    let literal = decode_string_literal(grammar, pattern, source)
        .or_else(|| decode_string_literal(grammar, first_operand(pattern)?, source))?;
    let subject = tests.arm_subject.and_then(|(owner, field)| {
        std::iter::successors(node.parent(), |up| up.parent())
            .find(|up| up.kind_id() == owner)?
            .child_by_field_id(field)
    });
    Some((StringTestForm::Equals, literal, subject))
}
