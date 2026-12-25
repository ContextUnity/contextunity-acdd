//! Per-scope test-assertion, skip, and suppression facts the single-pass walk collects from profile-declared syntax.

use super::error_handling::{comment_directive, ErrorHandlingTracker};
pub(crate) use super::error_handling::{ErrorDiscardKind, ErrorDiscardSite, ErrorHandlingFacts};
use crate::ast::string_literal::decode_string_literal;
use crate::ast::syntax::text;
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::types::{
    CompiledSyntaxGrammar, FeatureGateSpec, KindFlag, StringRole, StubEqualitySpec,
    SuppressionSpec, TestFactSpec,
};
use crate::models::{Node, NodeDetailKey};
use tree_sitter::Node as Syntax;

const MAX_LITERALS: usize = 16;
const MAX_LITERAL_BYTES: usize = 256;
const MAX_SUPPRESSIONS: usize = 64;
const MAX_SLEEP_LINES: usize = 16;
const MAX_CANDIDATES: usize = 32;
const MAX_FLUENT_DEPTH: usize = 8;

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// What one test marker of a scope is.
#[derive(Clone, Copy)]
enum Mark {
    Strict,
    Other,
    Presence,
    Skip,
}

/// A prefix-matched assertion callee awaiting resolved-edge verification in `db/lint`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AssertionCandidate {
    pub callee: String,
    pub line: usize,
}

/// Assertions and skip markers of one test scope, with the decoded expected literals of its strict assertions.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TestFacts {
    pub(crate) strict: usize,
    pub(crate) other: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) presence: usize,
    pub(crate) skips: usize,
    pub(crate) literals: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) sleep_lines: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) candidates: Vec<AssertionCandidate>,
}

impl TestFacts {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_ast_facts() && self.candidates.is_empty()
    }

    /// Whether the scope carries AST-verifiable test facts (excluding unverified prefix candidates).
    pub(crate) fn has_ast_facts(&self) -> bool {
        self.strict + self.other + self.presence + self.skips > 0 || !self.sleep_lines.is_empty()
    }

    /// Counts the assertions of a helper the scope calls as its own (excluding owner-scoped candidates).
    pub(crate) fn credit(&mut self, helper: &Self) {
        self.strict += helper.strict;
        self.other += helper.other;
        self.presence += helper.presence;
    }

    fn mark(&mut self, mark: Mark) {
        match mark {
            Mark::Strict => self.strict += 1,
            Mark::Other => self.other += 1,
            Mark::Presence => self.presence += 1,
            Mark::Skip => self.skips += 1,
        }
    }

    fn add_sleep(&mut self, line: usize) {
        if self.sleep_lines.len() < MAX_SLEEP_LINES && !self.sleep_lines.contains(&line) {
            self.sleep_lines.push(line);
        }
    }

    fn add_candidate(&mut self, callee: &str, line: usize) {
        if self.candidates.len() < MAX_CANDIDATES
            && !self
                .candidates
                .iter()
                .any(|c| c.line == line && c.callee == callee)
        {
            self.candidates.push(AssertionCandidate {
                callee: callee.to_owned(),
                line,
            });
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
        for line in inner.sleep_lines {
            self.add_sleep(line);
        }
        for c in inner.candidates {
            self.add_candidate(&c.callee, c.line);
        }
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

/// Closed stub classification persisted in `NodeDetailKey::STUB_KIND`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StubKind {
    Marker,
    ConstantBody,
}

impl StubKind {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Marker => "marker",
            Self::ConstantBody => "constant_body",
        }
    }
}

/// Stub classification persisted in `NodeDetailKey::STUB_KIND`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct StubFact {
    pub kind: StubKind,
    pub detail: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub feature_gated: bool,
}

/// Equality-method other-operand read fact persisted in `NodeDetailKey::PARAM_READS`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ParamReadFact {
    pub param: String,
    pub read: bool,
}

/// Collects the facts of the nodes entered inside one scope frame (callable, class, or module).
#[derive(Debug, Default)]
pub(crate) struct IntegrityTracker {
    tests: TestFacts,
    suppressions: Vec<Suppression>,
    stub_marker: Option<String>,
    error_handling: ErrorHandlingTracker,
    /// The scope holds a profile-declared loop construct.
    has_loop: bool,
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
        in_loop: bool,
    ) {
        self.has_loop |= syntax.has_flag(node.kind_id(), KindFlag::Loop);
        if let Some(test) = syntax.test_facts {
            self.observe_test(
                node,
                kind,
                (test, syntax),
                (source, offset),
                profile,
                in_loop,
            );
        }
        if self.stub_marker.is_none() {
            if let Some(spec) = syntax.stub_equality {
                self.stub_marker = observe_stub_marker(node, kind, (spec, syntax), source);
            }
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
        if let Some(spec) = syntax.error_handling {
            self.error_handling
                .observe(node, kind, (spec, syntax), (source, offset));
        }
    }

    fn observe_test(
        &mut self,
        node: Syntax<'_>,
        kind: &str,
        (test, syntax): (&TestFactSpec, &CompiledSyntaxGrammar),
        (source, offset): (&str, usize),
        profile: &dyn LanguageProfile,
        in_loop: bool,
    ) {
        let macro_call = test.macro_call.filter(|m| m.kind == kind);
        let (callee, args) = if let Some(call) = macro_call {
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
        let Some(callee) = callee else {
            return;
        };
        let Some(name) = crate::ast::fingerprints::last_name(callee, source) else {
            return;
        };
        let line = node.start_position().row + offset + 1;
        if test.sleep_callees.contains(&name) {
            if !in_loop && !is_zero_duration(args, source) {
                self.tests.add_sleep(line);
            }
        } else if test.skip_callees.contains(&name) {
            self.tests.mark(Mark::Skip);
        } else if test.strict_assertions.contains(&name) {
            self.tests.mark(Mark::Strict);
            self.expected_literals(args, (test.expected_operands, syntax), source);
        } else if test.macro_call.is_none() && test.presence_assertions.contains(&name) {
            self.tests.mark(Mark::Presence);
        } else {
            self.classify_other_test_call(
                (callee, name, line),
                (macro_call, args),
                (test, syntax, profile),
                source,
            );
        }
    }

    fn classify_other_test_call(
        &mut self,
        (callee, name, line): (Syntax<'_>, &str, usize),
        (macro_call, args): (
            Option<crate::languages::types::MacroCallSyntax>,
            Option<Syntax<'_>>,
        ),
        (test, syntax, profile): (&TestFactSpec, &CompiledSyntaxGrammar, &dyn LanguageProfile),
        source: &str,
    ) {
        if test.assertions.contains(&name) {
            let comparison_ops = profile
                .syntax_grammar_spec()
                .and_then(|s| s.special_case)
                .map_or(&[][..], |s| s.comparison_ops);
            let is_presence = macro_call.zip(args).is_some_and(|(call, a)| {
                is_presence_macro_args(
                    a,
                    test.presence_assertions,
                    comparison_ops,
                    (call.separator, call.arguments, call.call_open),
                    source,
                )
            });
            self.tests.mark(if is_presence {
                Mark::Presence
            } else {
                Mark::Other
            });
        } else if is_fluent_assertion_chain(callee, test.fluent_assertion_roots, syntax, source) {
            self.tests.mark(Mark::Other);
        } else if matches_assertion_prefix(name, test.assertion_callee_prefixes) {
            self.tests.add_candidate(name, line);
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
        if self.stub_marker.is_none() {
            self.stub_marker = inner.stub_marker;
        }
        self.error_handling.absorb(inner.error_handling);
        self.has_loop |= inner.has_loop;
    }

    /// Publishes the scope's facts; the skip markers among the declaration's own decorators count as skips.
    pub(crate) fn publish(
        mut self,
        node: &mut Node,
        syntax: Option<&CompiledSyntaxGrammar>,
        profile: &dyn LanguageProfile,
        (root, source): (Syntax<'_>, &str),
    ) {
        if let Some(test) = syntax.and_then(|s| s.test_facts) {
            let decorators: Vec<&str> = node
                .detail_get(NodeDetailKey::DECORATORS)
                .and_then(|d| d.as_array())
                .into_iter()
                .flatten()
                .filter_map(|d| d.as_str())
                .map(|raw| decorator_name(profile, raw))
                .collect();
            for name in decorators {
                if test.skip_attributes.contains(&name) {
                    self.tests.mark(Mark::Skip);
                }
                if test.expect_error_attributes.contains(&name) {
                    self.tests.mark(Mark::Other);
                }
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
        if let Some(syntax) = syntax {
            if let Some(spec) = syntax.stub_equality {
                publish_stub_and_equality(
                    node,
                    self.stub_marker,
                    (spec, syntax),
                    profile,
                    (root, source),
                );
            }
        }
        self.error_handling.publish(node);
        if self.has_loop {
            node.set_detail(NodeDetailKey::HAS_LOOP, serde_json::json!(true));
        }
    }
}

/// Whether `callee` is a depth >= 1 member chain rooted at a call in `roots` (`expect(x).toBeVisible()`).
fn is_fluent_assertion_chain(
    mut cur: Syntax<'_>,
    roots: &[&str],
    syntax: &CompiledSyntaxGrammar,
    source: &str,
) -> bool {
    if roots.is_empty() {
        return false;
    }
    let mut depth = 0;
    while syntax.call_syntax(cur.kind()).is_none() {
        if depth >= MAX_FLUENT_DEPTH {
            return false;
        }
        let Some(obj) = cur.child_by_field_name("object") else {
            return false;
        };
        cur = obj;
        depth += 1;
    }
    if depth == 0 {
        return false;
    }
    let Some(call) = syntax.call_syntax(cur.kind()) else {
        return false;
    };
    crate::ast::fingerprints::callee_node(cur, call, syntax)
        .and_then(|root| crate::ast::fingerprints::last_name(root, source))
        .is_some_and(|name| roots.contains(&name))
}

/// Whether `name` begins with a declared assertion prefix followed by `_` or an uppercase letter.
fn matches_assertion_prefix(name: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| {
        name.strip_prefix(p).is_some_and(|rest| {
            !rest.is_empty() && matches!(rest.as_bytes()[0], b'_' | b'A'..=b'Z')
        })
    })
}

/// Whether a sleep call's duration (its last argument) is a literal zero: a cooperative yield, not a wall-clock wait.
fn is_zero_duration(args: Option<Syntax<'_>>, source: &str) -> bool {
    args.and_then(|args| args.named_child(args.named_child_count().checked_sub(1)?))
        .is_some_and(|last| text(last, source).parse::<f64>() == Ok(0.0))
}

/// Whether a macro invocation's condition argument only invokes `presence` predicates without value comparisons.
fn is_presence_macro_args(
    args: Syntax<'_>,
    presence: &[&str],
    comparison_ops: &[&str],
    (separator, args_kind, call_open): (&str, &str, &str),
    source: &str,
) -> bool {
    if presence.is_empty()
        || comparison_ops.is_empty()
        || separator.is_empty()
        || args_kind.is_empty()
        || call_open.is_empty()
    {
        return false;
    }
    fn walk(
        node: Syntax<'_>,
        presence: &[&str],
        comparison_ops: &[&str],
        (separator, args_kind, call_open): (&str, &str, &str),
        source: &str,
        depth: usize,
        found: &mut bool,
    ) -> bool {
        let mut cursor = node.walk();
        let mut prev_presence = false;
        for child in node.children(&mut cursor) {
            let k = child.kind();
            if depth == 1 && k == separator {
                break;
            }
            if comparison_ops.contains(&k) {
                return false;
            }
            if prev_presence
                && k == args_kind
                && child.child(0).is_some_and(|open| open.kind() == call_open)
            {
                *found = true;
            }
            prev_presence = child.child_count() == 0 && presence.contains(&text(child, source));
            if child.child_count() > 0
                && !walk(
                    child,
                    presence,
                    comparison_ops,
                    (separator, args_kind, call_open),
                    source,
                    depth + 1,
                    found,
                )
            {
                return false;
            }
        }
        true
    }
    let mut found = false;
    walk(
        args,
        presence,
        comparison_ops,
        (separator, args_kind, call_open),
        source,
        1,
        &mut found,
    ) && found
}

fn observe_stub_marker(
    node: Syntax<'_>,
    kind: &str,
    (spec, syntax): (&StubEqualitySpec, &CompiledSyntaxGrammar),
    source: &str,
) -> Option<String> {
    if spec.throw_statements.contains(&kind) {
        return thrown_exception_name(node, spec, syntax, source);
    }
    let callee = if let Some(call) = syntax
        .test_facts
        .and_then(|t| t.macro_call)
        .filter(|m| m.kind == kind)
    {
        node.child_by_field_name(call.name)
    } else {
        syntax
            .call_syntax(kind)
            .and_then(|c| crate::ast::fingerprints::callee_node(node, c, syntax))
    }?;
    let name = crate::ast::fingerprints::last_name(callee, source)?;
    spec.stub_markers.contains(&name).then(|| name.to_owned())
}

fn thrown_exception_name(
    node: Syntax<'_>,
    spec: &StubEqualitySpec,
    syntax: &CompiledSyntaxGrammar,
    source: &str,
) -> Option<String> {
    if spec.not_implemented_errors.is_empty() {
        return None;
    }
    let expr = node
        .child_by_field_name("value")
        .or_else(|| node.named_child(0))?;
    let target = if spec.identifier_kinds.contains(&expr.kind()) {
        expr
    } else {
        expr.child_by_field_name("constructor").or_else(|| {
            syntax
                .call_syntax(expr.kind())
                .and_then(|c| crate::ast::fingerprints::callee_node(expr, c, syntax))
        })?
    };
    let name = crate::ast::fingerprints::last_name(target, source)?;
    spec.not_implemented_errors
        .contains(&name)
        .then(|| name.to_owned())
}

fn is_comment(node: Syntax<'_>, syntax: &CompiledSyntaxGrammar) -> bool {
    syntax
        .classify(node.kind_id())
        .is_some_and(|k| k.is_comment())
}

fn publish_stub_and_equality(
    node: &mut Node,
    stub_marker: Option<String>,
    (spec, syntax): (&StubEqualitySpec, &CompiledSyntaxGrammar),
    profile: &dyn LanguageProfile,
    (root, source): (Syntax<'_>, &str),
) {
    use crate::models::tags::NodeKind;
    if !matches!(
        node.kind,
        NodeKind::Function | NodeKind::Method | NodeKind::Constructor
    ) {
        return;
    }
    let body = root.child_by_field_name("body").or_else(|| {
        let mut c = root.walk();
        let found = root
            .named_children(&mut c)
            .find(|ch| syntax.has_flag(ch.kind_id(), KindFlag::SignatureBody));
        found
    });
    let flag = |k: &str| {
        node.detail_get(k)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    };
    let is_trait_or_abstract = flag(NodeDetailKey::TRAIT_DEFAULT)
        || flag(NodeDetailKey::IS_ABSTRACT)
        || flag(NodeDetailKey::IS_STUB);
    let ordered_params =
        crate::ast::bindings::ordered_callable_param_bindings(root, source, syntax);
    let receiver_name = node
        .detail_get(NodeDetailKey::RECEIVER_NAME)
        .and_then(serde_json::Value::as_str);
    let non_receiver_params: Vec<&str> = ordered_params
        .into_iter()
        .filter(|p| !spec.receiver_params.contains(p) && Some(*p) != receiver_name)
        .collect();
    let stub = match stub_marker {
        Some(detail) => Some((StubKind::Marker, detail)),
        None if !is_trait_or_abstract && !non_receiver_params.is_empty() => body
            .and_then(|b| constant_body(b, &non_receiver_params, spec, syntax, source))
            .map(|detail| (StubKind::ConstantBody, detail)),
        None => None,
    };
    if let Some((kind, detail)) = stub {
        let feature_gated = is_feature_gated(node, spec.feature_gate, profile);
        let fact = StubFact {
            kind,
            detail,
            feature_gated,
        };
        node.set_detail(NodeDetailKey::STUB_KIND, serde_json::json!(fact));
    }
    if let (Some(body), Some(&(_, param_idx))) = (
        body,
        spec.equality_methods
            .iter()
            .find(|(name, _)| *name == node.name),
    ) {
        if let Some(&param) = non_receiver_params.get(param_idx) {
            let read = reads_param(body, param, spec, syntax, source);
            node.set_detail(
                NodeDetailKey::PARAM_READS,
                serde_json::json!(ParamReadFact {
                    param: param.to_owned(),
                    read,
                }),
            );
        }
    }
}

fn constant_body(
    body: Syntax<'_>,
    params: &[&str],
    spec: &StubEqualitySpec,
    syntax: &CompiledSyntaxGrammar,
    source: &str,
) -> Option<String> {
    let mut cursor = body.walk();
    let mut stmts = body
        .named_children(&mut cursor)
        .filter(|c| !is_comment(*c, syntax));
    let only = stmts.next()?;
    if stmts.next().is_some() {
        return None;
    }
    let val = if spec.return_statements.contains(&only.kind()) {
        let mut rc = only.walk();
        let mut vals = only.named_children(&mut rc);
        let v = vals.next()?;
        vals.next().is_none().then_some(v)?
    } else {
        only
    };
    let is_literal = spec.constant_literals.contains(&val.kind())
        && (syntax.string_role(val.kind_id()).is_none()
            || crate::ast::string_literal::decode_string_literal(syntax, val, source).is_some())
        && !params
            .iter()
            .any(|p| reads_param(val, p, spec, syntax, source));
    is_literal.then(|| text(val, source).to_owned())
}

fn is_feature_gated(
    node: &Node,
    gate: Option<FeatureGateSpec>,
    profile: &dyn LanguageProfile,
) -> bool {
    let Some(gate) = gate else { return false };
    node.detail_get(NodeDetailKey::DECORATORS)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .any(|raw| {
            let norm = profile.normalize_decorator(raw);
            norm.strip_prefix(gate.attr)
                .and_then(|s| s.strip_prefix('('))
                .and_then(|s| s.strip_suffix(')'))
                .is_some_and(|inner| eval_feature_gate(inner, gate))
        })
}

fn eval_feature_gate(expr: &str, gate: FeatureGateSpec) -> bool {
    let expr = expr.trim();
    if let Some((head, inner)) = expr
        .split_once('(')
        .and_then(|(h, rest)| Some((h.trim(), rest.strip_suffix(')')?)))
    {
        let mut args = Vec::new();
        if crate::languages::types::split_top_level_delimited(
            inner,
            crate::languages::types::DelimitedSplitOptions {
                delimiter: ',',
                track_angles: false,
                track_brackets: false,
                track_quotes: true,
                strict: false,
            },
            |piece, _| {
                let p = piece.trim();
                if !p.is_empty() {
                    args.push(p);
                }
                Ok(())
            },
        )
        .is_err()
        {
            return false;
        }
        if head == gate.and {
            return args.into_iter().any(|a| eval_feature_gate(a, gate));
        }
        if head == gate.or {
            return !args.is_empty() && args.into_iter().all(|a| eval_feature_gate(a, gate));
        }
        return false;
    }
    expr.strip_prefix(gate.predicate)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['=', ' ', '\t']))
}

pub(super) fn reads_param(
    body: Syntax<'_>,
    param: &str,
    spec: &StubEqualitySpec,
    syntax: &CompiledSyntaxGrammar,
    source: &str,
) -> bool {
    let mut shadowed = false;
    reads_param_walk(body, param, (spec, syntax), source, &mut shadowed)
}

fn reads_param_walk(
    node: Syntax<'_>,
    param: &str,
    (spec, syntax): (&StubEqualitySpec, &CompiledSyntaxGrammar),
    source: &str,
    shadowed: &mut bool,
) -> bool {
    if is_comment(node, syntax) {
        return false;
    }
    if spec.identifier_kinds.contains(&node.kind()) {
        return !*shadowed && text(node, source) == param;
    }
    if node.child_by_field_name("parameters").is_some()
        || node.child_by_field_name("parameter").is_some()
    {
        let mut inner = *shadowed
            || crate::ast::bindings::ordered_callable_param_bindings(node, source, syntax)
                .contains(&param);
        let Some(nested_body) = node.child_by_field_name("body") else {
            return false;
        };
        return reads_param_walk(nested_body, param, (spec, syntax), source, &mut inner);
    }
    if syntax
        .classify(node.kind_id())
        .is_some_and(|k| k.binding_lhs().is_some())
    {
        let init_reads = node
            .child_by_field_name("value")
            .or_else(|| node.child_by_field_name("right"))
            .is_some_and(|v| reads_param_walk(v, param, (spec, syntax), source, shadowed));
        if crate::ast::bindings::lhs_binds_name(node, param, syntax, source) {
            *shadowed = true;
        }
        return init_reads;
    }
    let is_block = syntax.has_flag(node.kind_id(), KindFlag::SignatureBody);
    let saved = *shadowed;
    let mut cursor = node.walk();
    let mut found = false;
    if cursor.goto_first_child() {
        loop {
            let field = cursor.field_name();
            let child = cursor.node();
            if child.is_named()
                && !matches!(field, Some("attribute" | "property" | "field"))
                && reads_param_walk(child, param, (spec, syntax), source, shadowed)
            {
                found = true;
                break;
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
    if is_block {
        *shadowed = saved;
    }
    found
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
        let (marker, reason) =
            comment_directive(body, spec.comment_markers, spec.comment_reason_separator)?;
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
        let typed = crate::ast::extract_typed(path, language.id(), source)
            .expect("fixture source should extract");
        let (mut sum, mut markers) = ((0, 0, 0), Vec::new());
        for node in &typed.facts.nodes {
            let tests = node.details.get(NodeDetailKey::TEST_FACTS).cloned();
            let tests: TestFacts = tests
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            sum = (
                sum.0 + tests.strict,
                sum.1 + tests.other + tests.presence,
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
