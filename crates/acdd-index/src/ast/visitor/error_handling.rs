//! Per-scope error-discard and handler facts collected during the single-pass AST walk.

use crate::ast::syntax::text;
use crate::languages::types::{CompiledSyntaxGrammar, ErrorHandlingSpec, KindFlag};
use crate::models::{Node, NodeDetailKey};
use tree_sitter::Node as Syntax;

const MAX_ERROR_SITES: usize = 64;
const MAX_REASONED_LINES: usize = MAX_ERROR_SITES * 2;

/// Closed kind of an error discard site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ErrorDiscardKind {
    LetUnderscore,
    DiscardMethod,
    IfLetOk,
    CatchAllArm,
}

impl ErrorDiscardKind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::LetUnderscore => "wildcard discard",
            Self::DiscardMethod => "discard conversion",
            Self::IfLetOk => "if-let Ok without else",
            Self::CatchAllArm => "catch-all error arm",
        }
    }
}

/// Closed kind of a swallowed error-handler body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ErrorHandlerKind {
    EmptyHandler,
    LogOnlyHandler,
}

impl ErrorHandlerKind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::EmptyHandler => "empty/no-op error handler",
            Self::LogOnlyHandler => "log-only error handler",
        }
    }
}

/// One error-discard site extracted from a callable body.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ErrorDiscardSite {
    pub kind: ErrorDiscardKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callee: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrutinee: Option<String>,
    pub line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_line: Option<usize>,
}

/// One swallowed error-handler site extracted from a callable body.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ErrorHandlerSite {
    pub kind: ErrorHandlerKind,
    pub line: usize,
}

/// Per-callable error-handling facts persisted in `NodeDetailKey::ERROR_HANDLING_FACTS`.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ErrorHandlingFacts {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub discards: Vec<ErrorDiscardSite>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handlers: Vec<ErrorHandlerSite>,
}

impl ErrorHandlingFacts {
    fn is_empty(&self) -> bool {
        self.discards.is_empty() && self.handlers.is_empty()
    }

    fn push_discard(&mut self, site: ErrorDiscardSite) {
        if self.discards.len() < MAX_ERROR_SITES {
            self.discards.push(site);
        }
    }

    fn push_handler(&mut self, site: ErrorHandlerSite) {
        if self.handlers.len() < MAX_ERROR_SITES {
            self.handlers.push(site);
        }
    }

    fn absorb(&mut self, inner: Self) {
        let d_room = MAX_ERROR_SITES.saturating_sub(self.discards.len());
        self.discards
            .extend(inner.discards.into_iter().take(d_room));
        let h_room = MAX_ERROR_SITES.saturating_sub(self.handlers.len());
        self.handlers
            .extend(inner.handlers.into_iter().take(h_room));
    }

    fn retain_unreasoned(&mut self, reasoned: &[usize]) {
        self.discards.retain(|d| {
            !reasoned.contains(&d.line) && d.call_line.is_none_or(|c| !reasoned.contains(&c))
        });
        self.handlers.retain(|h| !reasoned.contains(&h.line));
    }
}

/// Bounded per-scope collector for error-handling facts and reasoned discard directives.
#[derive(Debug, Default)]
pub(super) struct ErrorHandlingTracker {
    facts: ErrorHandlingFacts,
    reasoned_lines: Vec<usize>,
}

impl ErrorHandlingTracker {
    pub(super) fn observe(
        &mut self,
        node: Syntax<'_>,
        kind: &str,
        (spec, syntax): (&ErrorHandlingSpec, &CompiledSyntaxGrammar),
        (source, offset): (&str, usize),
    ) {
        let line = node.start_position().row + offset + 1;
        if is_comment_node(node, syntax) {
            if let Some((_, true)) = comment_directive(
                text(node, source),
                spec.explicit_discard_markers,
                spec.explicit_discard_separator,
            ) {
                self.record_reasoned_line(line, is_standalone_comment(node, source));
            }
            return;
        }
        if spec.handler_kinds.contains(&kind) {
            if let Some(hk) = classify_handler_body(node, spec, syntax, source) {
                self.facts.push_handler(ErrorHandlerSite { kind: hk, line });
            }
            return;
        }
        if let Some((hk, anchor)) =
            classify_callback_handler(node, kind, (spec, syntax), (source, offset))
        {
            self.facts.push_handler(ErrorHandlerSite {
                kind: hk,
                line: anchor,
            });
            return;
        }
        if let Some(site) = classify_discard_node(node, kind, (spec, syntax), (source, offset)) {
            self.facts.push_discard(site);
        }
    }

    fn record_reasoned_line(&mut self, line: usize, standalone: bool) {
        if self.reasoned_lines.len() < MAX_REASONED_LINES {
            self.reasoned_lines.push(line);
        }
        if standalone && self.reasoned_lines.len() < MAX_REASONED_LINES {
            self.reasoned_lines.push(line + 1);
        }
    }

    pub(super) fn absorb(&mut self, inner: Self) {
        self.facts.absorb(inner.facts);
        let r_room = MAX_REASONED_LINES.saturating_sub(self.reasoned_lines.len());
        self.reasoned_lines
            .extend(inner.reasoned_lines.into_iter().take(r_room));
    }

    pub(super) fn publish(mut self, node: &mut Node) {
        self.facts.retain_unreasoned(&self.reasoned_lines);
        if !self.facts.is_empty() {
            node.set_detail(
                NodeDetailKey::ERROR_HANDLING_FACTS,
                serde_json::json!(self.facts),
            );
        }
    }
}

fn is_comment_node(node: Syntax<'_>, syntax: &CompiledSyntaxGrammar) -> bool {
    syntax
        .classify(node.kind_id())
        .is_some_and(|k| k.is_comment())
}

fn is_standalone_comment(node: Syntax<'_>, source: &str) -> bool {
    let start = node.start_byte();
    let line_start = source
        .get(..start)
        .and_then(|s| s.rfind('\n').map(|i| i + 1))
        .unwrap_or(0);
    source
        .get(line_start..start)
        .is_some_and(|prefix| prefix.chars().all(char::is_whitespace))
}

pub(super) fn comment_directive(
    body: &str,
    markers: &'static [&'static str],
    separator: &'static str,
) -> Option<(&'static str, bool)> {
    let (marker, rest) = markers.iter().find_map(|marker| {
        let at = body.find(marker)?;
        let opens = body[..at]
            .chars()
            .all(|c| c.is_whitespace() || c.is_ascii_punctuation());
        let rest = &body[at + marker.len()..];
        let ends = !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_');
        (opens && ends).then_some((*marker, rest))
    })?;
    let reason = rest
        .split_once(separator)
        .is_some_and(|(_, r)| !separator.is_empty() && r.chars().any(char::is_alphanumeric));
    Some((marker, reason))
}

fn constructor_pattern<'a>(pat: Syntax<'a>, source: &str, arm: &str) -> Option<Syntax<'a>> {
    let target = if pat.child_by_field_name("type").is_some() {
        pat
    } else {
        pat.named_child(0)?
    };
    let ty = target.child_by_field_name("type")?;
    (crate::languages::types::last_any(text(ty, source).trim()) == arm).then_some(target)
}

fn is_wildcard_pattern(node: Syntax<'_>, spec: &ErrorHandlingSpec) -> bool {
    spec.wildcard_pattern_kinds.contains(&node.kind())
}

fn is_ignored_pattern(node: Syntax<'_>, spec: &ErrorHandlingSpec, source: &str) -> bool {
    is_wildcard_pattern(node, spec)
        || (!spec.ignored_binding_prefix.is_empty()
            && node.is_named()
            && node.named_child_count() == 0
            && text(node, source)
                .trim()
                .starts_with(spec.ignored_binding_prefix))
}

fn closure_ignores_error(
    node: Syntax<'_>,
    call: &crate::languages::types::CallSyntax,
    (spec, syntax): (&ErrorHandlingSpec, &CompiledSyntaxGrammar),
    source: &str,
) -> bool {
    let Some(arg) = node
        .child_by_field_name(call.arguments)
        .and_then(|args| nth_non_comment_child(args, 0, syntax))
        .filter(|a| spec.closure_kinds.contains(&a.kind()))
    else {
        return false;
    };
    let Some(ps) = arg.child_by_field_name("parameters") else {
        return false;
    };
    let mut c = ps.walk();
    let Some(param) = ps
        .children(&mut c)
        .find(|ch| is_wildcard_pattern(*ch, spec) || ch.is_named())
    else {
        return false;
    };
    let pat = param.child_by_field_name("pattern").unwrap_or(param);
    if is_wildcard_pattern(pat, spec) {
        return true;
    }
    if !is_ignored_pattern(pat, spec, source) {
        return false;
    }
    let (Some(stub_spec), Some(body)) = (syntax.stub_equality, arg.child_by_field_name("body"))
    else {
        return false;
    };
    !super::integrity_facts::reads_param(body, text(pat, source).trim(), stub_spec, syntax, source)
}

fn callee_name_and_line<'a>(
    node: Syntax<'_>,
    spec: &ErrorHandlingSpec,
    syntax: &CompiledSyntaxGrammar,
    (source, offset): (&'a str, usize),
) -> Option<(&'a str, usize)> {
    if spec.propagation_kinds.contains(&node.kind()) {
        return None;
    }
    let call = syntax.call_syntax(node.kind())?;
    let callee = crate::ast::fingerprints::callee_node(node, call, syntax)?;
    let name = crate::ast::fingerprints::last_name(callee, source)?;
    if spec.discard_methods.contains(&name) || spec.closure_discard_methods.contains(&name) {
        if let Some(recv) = callee.child_by_field_name("value") {
            return call_expr_callee(recv, spec, syntax, (source, offset));
        }
    }
    Some((name, node.start_position().row + offset + 1))
}

fn call_expr_callee<'a>(
    mut expr: Syntax<'_>,
    spec: &ErrorHandlingSpec,
    syntax: &CompiledSyntaxGrammar,
    (source, offset): (&'a str, usize),
) -> Option<(&'a str, usize)> {
    for _ in 0..4 {
        if spec.propagation_kinds.contains(&expr.kind()) {
            return None;
        }
        if let Some(found) = callee_name_and_line(expr, spec, syntax, (source, offset)) {
            return Some(found);
        }
        if !spec.wrapper_expr_kinds.contains(&expr.kind()) {
            return None;
        }
        let mut cursor = expr.walk();
        let next = expr.named_children(&mut cursor).next()?;
        expr = next;
    }
    None
}

fn classify_discard_node(
    node: Syntax<'_>,
    kind: &str,
    (spec, syntax): (&ErrorHandlingSpec, &CompiledSyntaxGrammar),
    (source, offset): (&str, usize),
) -> Option<ErrorDiscardSite> {
    let line = node.start_position().row + offset + 1;
    let site = |kind, found: Option<(&str, usize)>| ErrorDiscardSite {
        kind,
        callee: found.map(|(n, _)| n.to_owned()),
        scrutinee: None,
        line,
        call_line: found.map(|(_, l)| l).filter(|&l| l != line),
    };
    if spec.discard_binding_kinds.contains(&kind) {
        let pat = node.child_by_field_name("pattern")?;
        if is_wildcard_pattern(pat, spec) {
            let found = node
                .child_by_field_name("value")
                .and_then(|v| call_expr_callee(v, spec, syntax, (source, offset)));
            return found.map(|f| site(ErrorDiscardKind::LetUnderscore, Some(f)));
        }
    }
    if spec.ok_if_let_kinds.contains(&kind) && node.child_by_field_name("alternative").is_none() {
        let (ok_arm, _) = spec.result_arms?;
        let cond = node.child_by_field_name("condition")?;
        let pat = cond.child_by_field_name("pattern")?;
        if constructor_pattern(pat, source, ok_arm).is_some() {
            let found = cond
                .child_by_field_name("value")
                .and_then(|v| call_expr_callee(v, spec, syntax, (source, offset)));
            return found.map(|f| site(ErrorDiscardKind::IfLetOk, Some(f)));
        }
    }
    if spec.match_arm_kinds.contains(&kind) {
        return classify_catch_all_arm(node, (spec, syntax), (source, offset));
    }
    let call = syntax.call_syntax(kind)?;
    let callee = crate::ast::fingerprints::callee_node(node, call, syntax)?;
    let method = crate::ast::fingerprints::last_name(callee, source)?;
    let is_discard = spec.discard_methods.contains(&method)
        || (spec.closure_discard_methods.contains(&method)
            && closure_ignores_error(node, call, (spec, syntax), source));
    if !is_discard {
        return None;
    }
    let found = callee
        .child_by_field_name("value")
        .and_then(|v| call_expr_callee(v, spec, syntax, (source, offset)));
    found.map(|f| site(ErrorDiscardKind::DiscardMethod, Some(f)))
}

fn classify_catch_all_arm(
    node: Syntax<'_>,
    (spec, syntax): (&ErrorHandlingSpec, &CompiledSyntaxGrammar),
    (source, offset): (&str, usize),
) -> Option<ErrorDiscardSite> {
    let line = node.start_position().row + offset + 1;
    let (ok_arm, err_arm) = spec.result_arms?;
    let pat = node.child_by_field_name("pattern")?;
    let target = constructor_pattern(pat, source, err_arm)?;
    let type_child = target.child_by_field_name("type");
    let mut p_cursor = target.walk();
    let payloads: Vec<_> = target
        .children(&mut p_cursor)
        .filter(|c| Some(*c) != type_child && (is_wildcard_pattern(*c, spec) || c.is_named()))
        .collect();
    if !matches!(payloads.as_slice(), [only] if is_ignored_pattern(*only, spec, source)) {
        return None;
    }
    let has_ok_sibling = node.parent().is_some_and(|body| {
        let mut cursor = body.walk();
        let found = body.named_children(&mut cursor).any(|arm| {
            spec.match_arm_kinds.contains(&arm.kind())
                && arm
                    .child_by_field_name("pattern")
                    .is_some_and(|p| constructor_pattern(p, source, ok_arm).is_some())
        });
        found
    });
    if !has_ok_sibling {
        return None;
    }
    let val = node.child_by_field_name("value")?;
    if !body_is_empty_or_log_only(val, spec, syntax, source) {
        return None;
    }
    let mut match_val = node.parent()?.parent()?.child_by_field_name("value")?;
    for _ in 0..4 {
        if !spec.wrapper_expr_kinds.contains(&match_val.kind()) {
            break;
        }
        match_val = match_val.named_child(0)?;
    }
    if let Some((name, call_line)) = call_expr_callee(match_val, spec, syntax, (source, offset)) {
        return Some(ErrorDiscardSite {
            kind: ErrorDiscardKind::CatchAllArm,
            callee: Some(name.to_owned()),
            scrutinee: None,
            line,
            call_line: (call_line != line).then_some(call_line),
        });
    }
    (match_val.is_named() && match_val.named_child_count() == 0).then(|| ErrorDiscardSite {
        kind: ErrorDiscardKind::CatchAllArm,
        callee: None,
        scrutinee: Some(text(match_val, source).trim().to_owned()),
        line,
        call_line: None,
    })
}

fn nth_non_comment_child<'a>(
    node: Syntax<'a>,
    index: usize,
    syntax: &CompiledSyntaxGrammar,
) -> Option<Syntax<'a>> {
    let mut cursor = node.walk();
    let found = node
        .named_children(&mut cursor)
        .filter(|c| !is_comment_node(*c, syntax))
        .nth(index);
    found
}

fn member_receiver<'a>(node: Syntax<'a>) -> Option<Syntax<'a>> {
    node.child_by_field_name("object")
        .or_else(|| node.child_by_field_name("value"))
}

fn callee_is_log_only(
    target: Syntax<'_>,
    spec: &ErrorHandlingSpec,
    source: &str,
    require_receiver: bool,
) -> bool {
    let Some(name) = crate::ast::fingerprints::last_name(target, source) else {
        return false;
    };
    if !spec.log_callees.contains(&name) {
        return false;
    }
    if spec.log_receivers.is_empty() {
        return true;
    }
    match member_receiver(target) {
        Some(recv) => {
            let recv_name = crate::languages::types::last_any(text(recv, source).trim());
            spec.log_receivers.contains(&recv_name)
        }
        None => !require_receiver,
    }
}

fn is_noop_expr(
    mut expr: Syntax<'_>,
    spec: &ErrorHandlingSpec,
    syntax: &CompiledSyntaxGrammar,
    source: &str,
) -> bool {
    for _ in 0..4 {
        if !spec.wrapper_expr_kinds.contains(&expr.kind()) {
            break;
        }
        let Some(next) = nth_non_comment_child(expr, 0, syntax) else {
            return false;
        };
        expr = next;
    }
    if spec.noop_statements.contains(&expr.kind()) {
        return true;
    }
    if expr.named_child_count() == 0 && spec.noop_identifiers.contains(&text(expr, source).trim()) {
        return true;
    }
    let op = expr
        .child_by_field_name("operator")
        .map(|o| text(o, source).trim());
    op.is_some_and(|o| spec.void_unary_operators.contains(&(expr.kind(), o)))
}

fn is_noop_stmt(
    stmt: Syntax<'_>,
    spec: &ErrorHandlingSpec,
    syntax: &CompiledSyntaxGrammar,
) -> bool {
    if spec.noop_statements.contains(&stmt.kind()) {
        return true;
    }
    if spec.bare_return_kinds.contains(&stmt.kind()) {
        let mut c = stmt.walk();
        return stmt
            .named_children(&mut c)
            .all(|ch| is_comment_node(ch, syntax));
    }
    false
}

fn stmt_is_log_only(
    node: Syntax<'_>,
    spec: &ErrorHandlingSpec,
    syntax: &CompiledSyntaxGrammar,
    source: &str,
) -> bool {
    let target = if let Some(call) = syntax.call_syntax(node.kind()) {
        crate::ast::fingerprints::callee_node(node, call, syntax)
    } else if let Some(call) = syntax
        .test_facts
        .and_then(|t| t.macro_call)
        .filter(|m| m.kind == node.kind())
    {
        node.child_by_field_name(call.name)
    } else if spec.wrapper_expr_kinds.contains(&node.kind()) {
        return node
            .named_child(0)
            .is_some_and(|only| stmt_is_log_only(only, spec, syntax, source));
    } else {
        return false;
    };
    target.is_some_and(|c| callee_is_log_only(c, spec, source, false))
}

fn body_is_empty_or_log_only(
    body: Syntax<'_>,
    spec: &ErrorHandlingSpec,
    syntax: &CompiledSyntaxGrammar,
    source: &str,
) -> bool {
    if !syntax.has_flag(body.kind_id(), KindFlag::SignatureBody) {
        return is_noop_expr(body, spec, syntax, source)
            || stmt_is_log_only(body, spec, syntax, source);
    }
    let mut cursor = body.walk();
    let stmts: Vec<_> = body
        .named_children(&mut cursor)
        .filter(|c| !is_comment_node(*c, syntax))
        .collect();
    stmts.is_empty()
        || stmts
            .iter()
            .all(|s| is_noop_stmt(*s, spec, syntax) || stmt_is_log_only(*s, spec, syntax, source))
}

fn classify_block_body(
    body: Syntax<'_>,
    spec: &ErrorHandlingSpec,
    syntax: &CompiledSyntaxGrammar,
    source: &str,
) -> Option<ErrorHandlerKind> {
    let mut cursor = body.walk();
    let stmts: Vec<_> = body
        .named_children(&mut cursor)
        .filter(|c| !is_comment_node(*c, syntax))
        .collect();
    if stmts.is_empty() || stmts.iter().all(|s| is_noop_stmt(*s, spec, syntax)) {
        return Some(ErrorHandlerKind::EmptyHandler);
    }
    if stmts
        .iter()
        .any(|s| spec.propagate_statements.contains(&s.kind()) && !is_noop_stmt(*s, spec, syntax))
    {
        return None;
    }
    if stmts
        .iter()
        .all(|s| is_noop_stmt(*s, spec, syntax) || stmt_is_log_only(*s, spec, syntax, source))
    {
        return Some(ErrorHandlerKind::LogOnlyHandler);
    }
    None
}

fn classify_handler_body(
    handler: Syntax<'_>,
    spec: &ErrorHandlingSpec,
    syntax: &CompiledSyntaxGrammar,
    source: &str,
) -> Option<ErrorHandlerKind> {
    let body = handler.child_by_field_name("body").or_else(|| {
        let mut c = handler.walk();
        let found = handler
            .named_children(&mut c)
            .find(|ch| syntax.has_flag(ch.kind_id(), KindFlag::SignatureBody));
        found
    })?;
    if syntax.has_flag(body.kind_id(), KindFlag::SignatureBody) {
        return classify_block_body(body, spec, syntax, source);
    }
    if is_noop_expr(body, spec, syntax, source) {
        return Some(ErrorHandlerKind::EmptyHandler);
    }
    if stmt_is_log_only(body, spec, syntax, source) {
        return Some(ErrorHandlerKind::LogOnlyHandler);
    }
    None
}

fn classify_callback_handler(
    node: Syntax<'_>,
    kind: &str,
    (spec, syntax): (&ErrorHandlingSpec, &CompiledSyntaxGrammar),
    (source, offset): (&str, usize),
) -> Option<(ErrorHandlerKind, usize)> {
    if spec.callback_handlers.is_empty() {
        return None;
    }
    let call = syntax.call_syntax(kind)?;
    let callee = crate::ast::fingerprints::callee_node(node, call, syntax)?;
    let method = crate::ast::fingerprints::last_name(callee, source)?;
    let cb = spec.callback_handlers.iter().find(|c| c.method == method)?;
    if cb.require_member && member_receiver(callee).is_none() {
        return None;
    }
    let arg = node
        .child_by_field_name(call.arguments)
        .and_then(|args| nth_non_comment_child(args, cb.arg_index, syntax))?;
    let hk = if spec.closure_kinds.contains(&arg.kind()) {
        classify_handler_body(arg, spec, syntax, source)?
    } else if !spec.log_receivers.is_empty() && callee_is_log_only(arg, spec, source, true) {
        ErrorHandlerKind::LogOnlyHandler
    } else {
        return None;
    };
    let anchor = callee
        .child_by_field_name("property")
        .or_else(|| callee.child_by_field_name("field"))
        .unwrap_or(callee)
        .start_position()
        .row
        + offset
        + 1;
    Some((hk, anchor))
}
