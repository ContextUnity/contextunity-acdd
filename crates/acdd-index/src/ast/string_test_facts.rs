//! Per-callable string-test fact collection driven by a profile's compiled string-test declarations.

use super::string_literal::decode_string_literal;
use super::syntax::text;
use crate::languages::types::{CompiledStringTests, CompiledSyntaxGrammar, StringRole};
use crate::models::string_test_facts::{StringTest, StringTestForm, StringTests};
use tree_sitter::Node as Syntax;

/// Literals longer than this are data, not classifier patterns, and are not recorded.
const MAX_LITERAL_CHARS: usize = 64;

/// Records the string tests `node` expresses: a declared method call, comparison, or match arm against a literal.
pub(crate) fn observe(
    grammar: &CompiledSyntaxGrammar,
    node: Syntax<'_>,
    source: &str,
    out: &mut StringTests,
) {
    let role = grammar.string_role(node.kind_id());
    let (Some(role), Some(tests)) = (role, grammar.string_tests()) else {
        return;
    };
    let test = match role {
        StringRole::Call => call_test(grammar, tests, node, source),
        StringRole::Comparison => return comparison_tests(grammar, node, source, out),
        StringRole::Arm => arm_test(grammar, tests, node, source),
        _ => None,
    };
    if let Some((form, literal)) = test {
        record(out, form, literal);
    }
}

/// Stores a test against a non-empty literal of at most [`MAX_LITERAL_CHARS`].
fn record(out: &mut StringTests, form: StringTestForm, literal: String) {
    if !literal.is_empty() && literal.chars().count() <= MAX_LITERAL_CHARS {
        out.push(StringTest { form, literal });
    }
}

/// The first named child of `node` that is not a comment or other extra.
fn first_operand(node: Syntax<'_>) -> Option<Syntax<'_>> {
    std::iter::successors(node.named_child(0), |child| child.next_named_sibling())
        .find(|child| !child.is_extra())
}

/// `receiver.method("literal")` where `method` is a declared string-test method.
fn call_test(
    grammar: &CompiledSyntaxGrammar,
    tests: &CompiledStringTests,
    node: Syntax<'_>,
    source: &str,
) -> Option<(StringTestForm, String)> {
    let callee = node
        .child_by_field_id(tests.callee)
        .filter(|callee| grammar.string_role(callee.kind_id()) == Some(StringRole::Member))?;
    let name = text(callee.child_by_field_id(tests.member_name)?, source);
    let form = tests
        .methods
        .iter()
        .find_map(|(method, form)| (*method == name).then_some(*form))?;
    let argument = first_operand(node.child_by_field_id(tests.args)?)?;
    Some((form, decode_string_literal(grammar, argument, source)?))
}

/// Each declared operator of a comparison (chain) whose own adjacent operand is a literal, in one child pass;
/// a literal between two operators is recorded once per form.
fn comparison_tests(
    grammar: &CompiledSyntaxGrammar,
    node: Syntax<'_>,
    source: &str,
    out: &mut StringTests,
) {
    let decode = |operand| decode_string_literal(grammar, operand, source);
    // The left operand with the form it was already recorded for as the previous operator's right operand.
    let (mut left, mut pending) = (None, None);
    let children = std::iter::successors(node.child(0), |child| child.next_sibling());
    for child in children.filter(|child| !child.is_extra()) {
        if let Some(StringRole::Operator(form)) = grammar.string_role(child.kind_id()) {
            pending = Some((form, left));
        } else if let Some((form, operand)) = pending.take() {
            let operand = operand.filter(|&(_, recorded)| recorded != Some(form));
            if let Some(literal) = operand.and_then(|(operand, _)| decode(operand)) {
                record(out, form, literal);
            } else if let Some(literal) = decode(child) {
                record(out, form, literal);
                left = Some((child, Some(form)));
                continue;
            }
        }
        left = Some((child, None));
    }
}

/// A declared match/switch arm whose pattern is a single literal: an equality test.
fn arm_test(
    grammar: &CompiledSyntaxGrammar,
    tests: &CompiledStringTests,
    node: Syntax<'_>,
    source: &str,
) -> Option<(StringTestForm, String)> {
    let pattern = node.child_by_field_id(tests.arm_pattern?)?;
    let literal = decode_string_literal(grammar, pattern, source)
        .or_else(|| decode_string_literal(grammar, first_operand(pattern)?, source))?;
    Some((StringTestForm::Equals, literal))
}
