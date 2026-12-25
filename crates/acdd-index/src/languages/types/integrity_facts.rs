//! Profile-declared test-assertion, skip, and suppression syntax read by the shared extraction walk.

/// Macro-style call syntax (`assert_eq!(a, b)`): the invocation kind, its name field, argument token kind, separator, and opening call delimiter.
#[derive(Clone, Copy, Debug)]
pub struct MacroCallSyntax {
    pub kind: &'static str,
    pub name: &'static str,
    pub arguments: &'static str,
    pub separator: &'static str,
    pub call_open: &'static str,
}

/// How a language writes assertions and skipped tests. Callee names match the last segment of a call's callee.
#[derive(Clone, Copy, Debug)]
pub struct TestFactSpec {
    /// Callees that compare an exact value.
    pub strict_assertions: &'static [&'static str],
    /// Argument positions (comma-separated, from 0) of a strict assertion that hold the expected value.
    pub expected_operands: &'static [usize],
    /// Callees of every other assertion form.
    pub assertions: &'static [&'static str],
    /// Callees or predicate methods that only check presence, success, or truthiness.
    pub presence_assertions: &'static [&'static str],
    /// Statement kinds that are themselves an assertion (`assert x`).
    pub assertion_statements: &'static [&'static str],
    /// Callees that skip a test.
    pub skip_callees: &'static [&'static str],
    /// Normalized decorator names that skip or ignore the decorated test.
    pub skip_attributes: &'static [&'static str],
    /// Normalized decorator names that assert an expected error or panic.
    pub expect_error_attributes: &'static [&'static str],
    /// Callees that perform a wall-clock sleep.
    pub sleep_callees: &'static [&'static str],
    /// Callee name prefixes treated as candidate assertions only when unresolved or external.
    pub assertion_callee_prefixes: &'static [&'static str],
    /// Root call names whose member-chained calls (`expect(x).toBeVisible()`) count as assertions.
    pub fluent_assertion_roots: &'static [&'static str],
    /// Macro-style assertion and skip invocations.
    pub macro_call: Option<MacroCallSyntax>,
}

/// How a language writes lint, type-check, and warning suppressions and the reason each form can carry.
#[derive(Clone, Copy, Debug)]
pub struct SuppressionSpec {
    /// Attribute and decorator node kinds that can suppress.
    pub attribute_kinds: &'static [&'static str],
    /// Normalized names of suppressing attributes and decorators.
    pub attributes: &'static [&'static str],
    /// Identifier inside an attribute that introduces its reason (`reason = "..."`).
    pub attribute_reason_key: &'static str,
    /// Markers inside comments that suppress a diagnostic.
    pub comment_markers: &'static [&'static str],
    /// Text after which a comment marker states its reason.
    pub comment_reason_separator: &'static str,
    /// Cast expressions that discard a type: expression kind and the cast type's text.
    pub casts: &'static [(&'static str, &'static str)],
}

impl TestFactSpec {
    /// The syntax kinds the table names, for validation against the grammar.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = &'static str> + '_ {
        let macros = self.macro_call.iter().flat_map(|m| [m.kind, m.arguments]);
        self.assertion_statements.iter().copied().chain(macros)
    }
}

impl SuppressionSpec {
    /// The syntax kinds the table names, for validation against the grammar.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = &'static str> + '_ {
        let casts = self.casts.iter().map(|(kind, _)| *kind);
        self.attribute_kinds.iter().copied().chain(casts)
    }
}

impl TestFactSpec {
    /// No assertion, skip, or macro forms; profiles override what they declare.
    pub(crate) const NONE: Self = Self {
        strict_assertions: &[],
        expected_operands: &[],
        assertions: &[],
        presence_assertions: &[],
        assertion_statements: &[],
        skip_callees: &[],
        skip_attributes: &[],
        expect_error_attributes: &[],
        sleep_callees: &[],
        assertion_callee_prefixes: &[],
        fluent_assertion_roots: &[],
        macro_call: None,
    };
}

impl SuppressionSpec {
    /// No suppression forms; profiles override what they declare.
    pub(crate) const NONE: Self = Self {
        attribute_kinds: &[],
        attributes: &[],
        attribute_reason_key: "",
        comment_markers: &[],
        comment_reason_separator: "",
        casts: &[],
    };
}

/// How a language reads its test environment and spells its decisions or config values, for the special-case rule.
#[derive(Clone, Copy, Debug)]
pub struct SpecialCaseSpec {
    /// Names (environment variables, runtime flags, test-only guards) whose production use means "running under test".
    pub test_env_names: &'static [&'static str],
    /// AST patterns matching expressions that read a test-environment flag or guard.
    pub env_read_patterns: &'static [&'static str],
    /// Decision literal contexts: `(parent_kind, field_name_or_none, operator_field_or_none)` where a string literal is a decision.
    pub decision_contexts: &'static [(&'static str, Option<&'static str>, Option<&'static str>)],
    /// Operator tokens allowed for decision contexts that declare an `operator_field`.
    pub comparison_ops: &'static [&'static str],
    /// Value-preserving wrapper kinds allowed between a decision literal and its context.
    pub value_wrappers: &'static [&'static str],
    /// Tail-expression container kinds whose last non-extra child passes its value up.
    pub tail_containers: &'static [&'static str],
    /// For `CONFIG_DATA` languages: `(pair_kind, key_field_or_none)` whose key subtree is never a config value.
    pub config_key_fields: &'static [(&'static str, Option<&'static str>)],
}

impl SpecialCaseSpec {
    /// Default empty spec for languages that override only a subset of fields.
    pub(crate) const NONE: Self = Self {
        test_env_names: &[],
        env_read_patterns: &[],
        decision_contexts: &[],
        comparison_ops: &[],
        value_wrappers: &[],
        tail_containers: &[],
        config_key_fields: &[],
    };

    /// The syntax kinds the table names, for validation against the grammar.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.decision_contexts
            .iter()
            .map(|(kind, _, _)| *kind)
            .chain(self.value_wrappers.iter().copied())
            .chain(self.tail_containers.iter().copied())
            .chain(self.config_key_fields.iter().map(|(kind, _)| *kind))
    }
}

/// Declarative attribute guard grammar for compound feature gates (e.g. `cfg(all(unix, feature = "x"))`).
#[derive(Clone, Copy, Debug)]
pub struct FeatureGateSpec {
    pub attr: &'static str,
    pub and: &'static str,
    pub or: &'static str,
    pub not: &'static str,
    pub predicate: &'static str,
}

/// Profile-declared stub markers, constant-body kinds, feature gates, and equality methods.
#[derive(Clone, Copy, Debug)]
pub struct StubEqualitySpec {
    /// Macro names or callees whose invocation marks a stub body.
    pub stub_markers: &'static [&'static str],
    /// Error/exception type or constructor names raised/thrown as a stub.
    pub not_implemented_errors: &'static [&'static str],
    /// Statement kinds that raise/throw an exception.
    pub throw_statements: &'static [&'static str],
    /// Statement kinds that return a value.
    pub return_statements: &'static [&'static str],
    /// Literal node kinds that count as a constant body.
    pub constant_literals: &'static [&'static str],
    /// Guard syntax marking a callable as requiring a feature flag.
    pub feature_gate: Option<FeatureGateSpec>,
    /// Parameter names treated as implicit receivers (excluded from non-receiver param counts).
    pub receiver_params: &'static [&'static str],
    /// Equality method names paired with the 0-based index of the other-operand parameter.
    pub equality_methods: &'static [(&'static str, usize)],
    /// Identifier node kinds used to detect parameter reads.
    pub identifier_kinds: &'static [&'static str],
}

impl StubEqualitySpec {
    /// Default empty spec for languages that declare no stub or equality syntax.
    pub(crate) const NONE: Self = Self {
        stub_markers: &[],
        not_implemented_errors: &[],
        throw_statements: &[],
        return_statements: &[],
        constant_literals: &[],
        feature_gate: None,
        receiver_params: &[],
        equality_methods: &[],
        identifier_kinds: &[],
    };

    /// The syntax kinds the table names, for validation against the grammar.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.throw_statements
            .iter()
            .chain(self.return_statements)
            .chain(self.constant_literals)
            .chain(self.identifier_kinds)
            .copied()
    }
}

/// Declarative callback error-handler method shape (e.g. `.catch(fn)`, `.then(onOk, onErr)`).
#[derive(Clone, Copy, Debug)]
pub struct ErrorCallback {
    /// Method name whose callback argument handles errors.
    pub method: &'static str,
    /// 0-based argument index holding the error-handler callback.
    pub arg_index: usize,
    /// Require a member call (`recv.method(...)`) rather than a bare call.
    pub require_member: bool,
}

/// Profile-declared fallible return types, discard forms, cleanup callees, and handler shapes.
#[derive(Clone, Copy, Debug)]
pub struct ErrorHandlingSpec {
    /// Return-type names marking a callee as fallible (matched at segment boundaries).
    pub fallible_return_patterns: &'static [&'static str],
    /// Binding statement kinds checked for wildcard discards (`let _ = expr`).
    pub discard_binding_kinds: &'static [&'static str],
    /// Method names that discard an error value (`.ok()`, `.unwrap_or_default()`).
    pub discard_methods: &'static [&'static str],
    /// Closure-taking methods that discard only when the closure parameter is a wildcard (`_`, `_*`).
    pub closure_discard_methods: &'static [&'static str],
    /// Closure node kinds inspected for ignored error parameters.
    pub closure_kinds: &'static [&'static str],
    /// Expression kinds that propagate errors (`try_expression`), halting receiver unwrap.
    pub propagation_kinds: &'static [&'static str],
    /// Wrapper expression/statement kinds unwrapped when locating a discard operand or handler call.
    pub wrapper_expr_kinds: &'static [&'static str],
    /// Conditional-unwrap kinds matching `if let Ok(...)` without an `else` branch.
    pub ok_if_let_kinds: &'static [&'static str],
    /// `(ok_arm, err_arm)` constructor names for result matching (`("Ok", "Err")`).
    pub result_arms: Option<(&'static str, &'static str)>,
    /// Match-arm kinds checked for catch-all error arms (`Err(_)` ignoring or logging only).
    pub match_arm_kinds: &'static [&'static str],
    /// Exception handler kinds checked for empty/pass/log-only bodies.
    pub handler_kinds: &'static [&'static str],
    /// Declarative callback error-handler methods (`p.catch(fn)`, `p.then(onOk, onErr)`).
    pub callback_handlers: &'static [ErrorCallback],
    /// Statement kinds treated as no-ops inside handlers (`pass_statement`).
    pub noop_statements: &'static [&'static str],
    /// Statement kinds that propagate or return a value inside a handler.
    pub propagate_statements: &'static [&'static str],
    /// Return-statement kinds treated as no-ops when they carry no operand (`return;`).
    pub bare_return_kinds: &'static [&'static str],
    /// Unary `(node_kind, operator)` pairs treated as no-op expressions (`void 0`).
    pub void_unary_operators: &'static [(&'static str, &'static str)],
    /// Identifier texts treated as no-op expression bodies (`undefined`).
    pub noop_identifiers: &'static [&'static str],
    /// Callee names treated as logging-only inside handlers or error arms.
    pub log_callees: &'static [&'static str],
    /// Receiver names constraining log-only calls when non-empty (`console`, `logger`, `log`).
    pub log_receivers: &'static [&'static str],
    /// Cleanup callees whose discarded errors are exempt (`remove_file`, `kill`, `unlink`).
    pub cleanup_callees: &'static [&'static str],
    /// Pattern node kinds representing wildcards or ignored bindings (`wildcard_pattern`).
    pub wildcard_pattern_kinds: &'static [&'static str],
    /// Identifier prefix marking an intentionally ignored binding (e.g. `"_"`).
    pub ignored_binding_prefix: &'static str,
    /// Comment markers declaring an explicit discard with a reason.
    pub explicit_discard_markers: &'static [&'static str],
    /// Text separating an explicit-discard marker from its reason.
    pub explicit_discard_separator: &'static str,
}

impl ErrorHandlingSpec {
    /// Empty spec for languages without declared error-handling forms.
    pub(crate) const NONE: Self = Self {
        fallible_return_patterns: &[],
        discard_binding_kinds: &[],
        discard_methods: &[],
        closure_discard_methods: &[],
        closure_kinds: &[],
        propagation_kinds: &[],
        wrapper_expr_kinds: &[],
        ok_if_let_kinds: &[],
        result_arms: None,
        match_arm_kinds: &[],
        handler_kinds: &[],
        callback_handlers: &[],
        noop_statements: &[],
        propagate_statements: &[],
        bare_return_kinds: &[],
        void_unary_operators: &[],
        noop_identifiers: &[],
        log_callees: &[],
        log_receivers: &[],
        cleanup_callees: &[],
        wildcard_pattern_kinds: &[],
        ignored_binding_prefix: "",
        explicit_discard_markers: &[],
        explicit_discard_separator: "",
    };

    /// The syntax kinds the table names, for validation against the grammar.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.discard_binding_kinds
            .iter()
            .chain(self.closure_kinds)
            .chain(self.propagation_kinds)
            .chain(self.wrapper_expr_kinds)
            .chain(self.ok_if_let_kinds)
            .chain(self.match_arm_kinds)
            .chain(self.handler_kinds)
            .chain(self.noop_statements)
            .chain(self.propagate_statements)
            .chain(self.bare_return_kinds)
            .copied()
            .chain(self.void_unary_operators.iter().map(|(kind, _)| *kind))
    }
}
