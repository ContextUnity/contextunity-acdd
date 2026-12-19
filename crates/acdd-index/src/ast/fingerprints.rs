//! Single-pass AST statement fingerprinting, structural cognitive complexity metrics, and call sites.

use crate::languages::CompiledSyntaxGrammar;
use crate::models::{
    stable_hash64, CallableFingerprints, Node, NodeDetailKey, StatementFingerprint,
};
use tree_sitter::Node as Syntax;

/// One call a callable makes in its body, recorded by the shared extraction walk from profile-declared call syntax.
/// Slots hold the bare identifier an argument passes (`None` for any other expression).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CallSite {
    pub callee: String,
    pub line: usize,
    pub args: Vec<Option<String>>,
    pub keywords: Vec<(String, Option<String>)>,
}

impl CallSite {
    /// Whether the call passes the parameter `name` at position `idx`, positionally or by keyword.
    pub(crate) fn passes(&self, idx: usize, name: &str) -> bool {
        idx < self.args.len() || self.keywords.iter().any(|(keyword, _)| keyword == name)
    }
}

const NESTED_DECLS: &[&str] = &[
    "function_item",
    "function_definition",
    "function_declaration",
    "generator_function_declaration",
    "method_definition",
    "method_declaration",
    "class_definition",
    "class_declaration",
    "struct_item",
    "enum_item",
    "impl_item",
    "trait_item",
    "mod_item",
];
const STATEMENT_CONTAINERS: &[&str] = &[
    "block",
    "statement_block",
    "compound_statement",
    "function_body",
    "suite",
    "declaration_list",
    "match_block",
    "switch_body",
    "case_block",
    "case_statement",
    "switch_case",
    "default_clause",
];
const CONTROL_CLAUSES: &[&str] = &[
    "else_clause",
    "elif_clause",
    "catch_clause",
    "except_clause",
    "finally_clause",
];
const IGNORED_STMTS: &[&str] = &[
    "empty_statement",
    "pass_statement",
    "match_arm",
    "switch_case",
    "default_clause",
    "case_statement",
    "case_clause",
    "when_entry",
    "visibility_modifier",
    "attribute_item",
    "inner_attribute_item",
    "decorator",
];
const BRANCH_AND_NEST_KINDS: &[&str] = &[
    "for_expression",
    "for_statement",
    "for_in_statement",
    "for_of_statement",
    "for_range_statement",
    "while_expression",
    "while_statement",
    "loop_expression",
    "do_statement",
    "do_while_statement",
    "foreach_statement",
    "enhanced_for_statement",
    "match_expression",
    "match_statement",
    "switch_statement",
    "switch_expression",
    "catch_clause",
    "except_clause",
    "rescue",
    "conditional_expression",
    "ternary_expression",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlFlowEffect {
    BranchAndNest,
    FlatIncrement,
    NestOnly,
    None,
}

#[derive(Debug, Clone, Copy)]
struct MetricsNodeFrame {
    node_id: usize,
    pushed_nest: bool,
    is_else_clause: bool,
    logical_op: Option<&'static str>,
    is_stmt_container: bool,
    case_value_id: Option<usize>,
}

impl MetricsNodeFrame {
    const EMPTY: Self = Self {
        node_id: 0,
        pushed_nest: false,
        is_else_clause: false,
        logical_op: None,
        is_stmt_container: false,
        case_value_id: None,
    };
}

/// Per-callable structural complexity, normalized statement fingerprint, and string-test tracker.
#[derive(Debug, Default)]
pub(crate) struct CallableMetricsTracker {
    pub(crate) cognitive_complexity: usize,
    pub(crate) max_nesting_depth: usize,
    current_depth: usize,
    pub(crate) statements: Vec<StatementFingerprint>,
    /// Every body call of the callable, from profile-declared call syntax.
    call_sites: Vec<CallSite>,
    /// Lines of body calls the declared call syntax matched but no site could record (parse error, name cap).
    unrecorded_call_lines: Vec<usize>,
    /// A call beyond [`MAX_CALL_SITES`] was dropped, so the recorded sites are not the callable's evidence.
    call_sites_capped: bool,
    /// Whether the current top-level child of the callable is its body (or the callable has no body field),
    /// so calls in parameters, annotations, defaults, and return types never count.
    in_body: bool,
    scratch: String,
    skeleton_scratch: String,
    stack: Vec<MetricsNodeFrame>,
    norm_parents: Vec<(bool, Option<usize>)>,
}

impl CallableMetricsTracker {
    /// Observes entering an AST node inside a callable's scope in the single-pass walk.
    pub(crate) fn enter(
        &mut self,
        node: Syntax<'_>,
        kind: &str,
        root_id: usize,
        (source, offset): (&str, usize),
        syntax: Option<&CompiledSyntaxGrammar>,
    ) {
        let node_id = node.id();
        if node_id == root_id {
            return;
        }
        if self.stack.is_empty() {
            self.in_body = node
                .parent()
                .and_then(|callable| callable.child_by_field_name("body"))
                .is_none_or(|body| body.id() == node_id);
        }
        // Past the cap the recorded sites are dropped and no further site is built. A declared call that cannot
        // be recorded keeps its line, so a surviving same-line site never stands in for it.
        if let Some(syntax) = syntax.filter(|syntax| {
            self.in_body && !self.call_sites_capped && syntax.call_syntax(kind).is_some()
        }) {
            if self.call_sites.len() + self.unrecorded_call_lines.len() >= MAX_CALL_SITES {
                self.call_sites_capped = true;
                self.call_sites = Vec::new();
                self.unrecorded_call_lines = Vec::new();
            } else if let Some(site) = call_site(node, kind, syntax, (source, offset)) {
                self.call_sites.push(site);
            } else {
                self.unrecorded_call_lines
                    .push(node.start_position().row + offset + 1);
            }
        }
        if is_nested_or_comment(kind) {
            self.stack.push(MetricsNodeFrame {
                node_id,
                ..MetricsNodeFrame::EMPTY
            });
            return;
        }
        let parent = self
            .stack
            .last()
            .copied()
            .unwrap_or(MetricsNodeFrame::EMPTY);
        let (effect, logical_op) =
            control_flow_effect(node, kind, parent.is_else_clause, parent.logical_op);
        let pushed_nest = matches!(
            effect,
            ControlFlowEffect::BranchAndNest | ControlFlowEffect::NestOnly
        );
        match effect {
            ControlFlowEffect::BranchAndNest => {
                self.cognitive_complexity = self
                    .cognitive_complexity
                    .saturating_add(1 + self.current_depth);
                CallableMetricsTracker::push_nest(self);
            }
            ControlFlowEffect::FlatIncrement => {
                self.cognitive_complexity = self.cognitive_complexity.saturating_add(1);
            }
            ControlFlowEffect::NestOnly => CallableMetricsTracker::push_nest(self),
            ControlFlowEffect::None => {}
        }
        let is_stmt_container = STATEMENT_CONTAINERS.contains(&kind);
        let case_value_id = if matches!(kind, "case_statement" | "switch_case" | "default_clause") {
            node.child_by_field_name("value").map(|n| n.id())
        } else {
            None
        };
        self.stack.push(MetricsNodeFrame {
            node_id,
            pushed_nest,
            is_else_clause: kind == "else_clause",
            logical_op,
            is_stmt_container,
            case_value_id,
        });
        if parent.is_stmt_container
            && parent.case_value_id != Some(node_id)
            && !is_stmt_container
            && !IGNORED_STMTS.contains(&kind)
            && !CONTROL_CLAUSES.contains(&kind)
        {
            let token_count = normalize_statement_into(
                node,
                source,
                &mut self.scratch,
                &mut self.skeleton_scratch,
                &mut self.norm_parents,
            );
            if token_count > 0 {
                let line = node.start_position().row + offset + 1;
                let end_line = (node.end_position().row + offset + 1).max(line);
                let hash = stable_hash64(self.scratch.as_str()).cast_unsigned();
                let skeleton_hash = stable_hash64(self.skeleton_scratch.as_str()).cast_unsigned();
                self.statements.push(StatementFingerprint {
                    hash,
                    skeleton_hash,
                    line,
                    end_line,
                    token_count,
                });
            }
        }
    }

    /// Observes exiting an AST node inside a callable's scope.
    pub(crate) fn exit(&mut self, node_id: usize) {
        if self
            .stack
            .last()
            .is_some_and(|frame| frame.node_id == node_id)
            && self.stack.pop().is_some_and(|frame| frame.pushed_nest)
        {
            self.current_depth = self.current_depth.saturating_sub(1);
        }
    }

    /// The finished metrics of the callable, without the walk's scratch state.
    pub(crate) fn finish(self) -> CallableMetrics {
        CallableMetrics {
            cognitive_complexity: self.cognitive_complexity,
            max_nesting_depth: self.max_nesting_depth,
            statements: self.statements,
            call_sites: self.call_sites,
            call_sites_capped: self.call_sites_capped,
            unrecorded_call_lines: self.unrecorded_call_lines,
        }
    }

    fn push_nest(&mut self) {
        self.current_depth = self.current_depth.saturating_add(1);
        self.max_nesting_depth = self.max_nesting_depth.max(self.current_depth);
    }
}

/// Finished per-callable metrics awaiting publication onto the callable's node.
#[derive(Debug)]
pub(crate) struct CallableMetrics {
    cognitive_complexity: usize,
    max_nesting_depth: usize,
    statements: Vec<StatementFingerprint>,
    call_sites: Vec<CallSite>,
    call_sites_capped: bool,
    unrecorded_call_lines: Vec<usize>,
}

impl CallableMetrics {
    /// Publishes the callable's complexity details, typed string-test facts, statement fingerprints, call
    /// sites, and the lines of calls no site recorded; a callable that made more calls than the cap publishes
    /// neither and marks its sites truncated.
    pub(crate) fn publish(self, node: &mut Node) -> Option<CallableFingerprints> {
        if self.call_sites_capped {
            node.set_detail(NodeDetailKey::CALL_SITES_TRUNCATED, serde_json::json!(true));
        } else {
            if !self.unrecorded_call_lines.is_empty() {
                let lines = serde_json::json!(self.unrecorded_call_lines);
                node.set_detail(NodeDetailKey::CALL_SITES_UNRECORDED, lines);
            }
            if !self.call_sites.is_empty() {
                node.set_detail(
                    NodeDetailKey::CALL_SITES,
                    serde_json::json!(self.call_sites),
                );
            }
        }
        if self.cognitive_complexity > 0 {
            node.set_detail(
                NodeDetailKey::COGNITIVE_COMPLEXITY,
                self.cognitive_complexity.into(),
            );
        }
        if self.max_nesting_depth > 0 {
            node.set_detail(
                NodeDetailKey::MAX_NESTING_DEPTH,
                self.max_nesting_depth.into(),
            );
        }
        (!self.statements.is_empty()).then(|| CallableFingerprints {
            node_id: node.id.clone(),
            statements: self.statements,
        })
    }
}

const MAX_CALL_SITES: usize = 128;
const MAX_CALL_ARGS: usize = 64;
/// Byte cap on each name a site persists (callee, keyword, forwarded identifier), bounding the stored payload.
const MAX_SITE_NAME: usize = 128;

fn is_identifier_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The call a `kind` node makes, read through the profile's declared call syntax; `None` when the node is not
/// a declared call, its callee does not end in a name (`(a < b ? f : g)(x)`), its argument list holds a parse
/// error or exceeds the argument cap, or a callee or keyword name exceeds [`MAX_SITE_NAME`].
fn call_site(
    node: Syntax<'_>,
    kind: &str,
    syntax: &CompiledSyntaxGrammar,
    (source, offset): (&str, usize),
) -> Option<CallSite> {
    let call = syntax.call_syntax(kind)?;
    let args = node
        .child_by_field_name(call.arguments)
        .filter(|args| !args.has_error() && args.named_child_count() <= MAX_CALL_ARGS)?;
    let mut callee = node.child_by_field_name(call.callee)?;
    while let Some(field) = syntax.callee_wrapper(callee.kind()) {
        callee = callee.child_by_field_name(field)?;
    }
    let mut site = CallSite {
        callee: super::syntax::text(callee, source)
            .rsplit(|c: char| !is_identifier_char(c))
            .next()
            .filter(|segment| !segment.is_empty() && segment.len() <= MAX_SITE_NAME)?
            .to_owned(),
        line: node.start_position().row + offset + 1,
        args: Vec::new(),
        keywords: Vec::new(),
    };
    // An over-long identifier is not recorded as forwarded, so it only ever withholds a finding.
    let forwarded = |arg: Syntax<'_>| {
        let text = super::syntax::text(arg, source);
        (arg.named_child_count() == 0
            && text.len() <= MAX_SITE_NAME
            && text.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$')
            && text.chars().all(is_identifier_char))
        .then(|| text.to_owned())
    };
    if syntax.is_lone_argument(args.kind()) {
        site.args.push(forwarded(args));
        return Some(site);
    }
    let mut cursor = args.walk();
    for arg in args
        .named_children(&mut cursor)
        .filter(|arg| !arg.is_extra())
    {
        match syntax
            .keyword_argument()
            .filter(|(kind, _)| *kind == arg.kind())
        {
            Some((_, name_field)) => {
                let name = super::syntax::text(arg.child_by_field_name(name_field)?, source);
                let value = arg.named_child(arg.named_child_count().saturating_sub(1))?;
                (name.len() <= MAX_SITE_NAME).then_some(())?;
                site.keywords.push((name.to_owned(), forwarded(value)));
            }
            None => site.args.push(forwarded(arg)),
        }
    }
    Some(site)
}

fn is_nested_or_comment(kind: &str) -> bool {
    NESTED_DECLS.contains(&kind) || kind.contains("comment")
}

fn logical_operator_token(node: Syntax<'_>, kind: &str) -> Option<&'static str> {
    if !matches!(kind, "binary_expression" | "boolean_operator") {
        return None;
    }
    let as_logic = |k: &str| match k {
        "&&" => Some("&&"),
        "||" => Some("||"),
        "and" => Some("and"),
        "or" => Some("or"),
        _ => None,
    };
    if let Some(op) = node.child_by_field_name("operator") {
        return as_logic(op.kind());
    }
    let mut cursor = node.walk();
    let op = node
        .children(&mut cursor)
        .filter(|c| !c.is_named())
        .find_map(|c| as_logic(c.kind()));
    op
}

fn control_flow_effect(
    node: Syntax<'_>,
    kind: &str,
    parent_is_else_clause: bool,
    parent_logical_op: Option<&'static str>,
) -> (ControlFlowEffect, Option<&'static str>) {
    match kind {
        "if_expression" | "if_statement" => (
            if parent_is_else_clause {
                ControlFlowEffect::FlatIncrement
            } else {
                ControlFlowEffect::BranchAndNest
            },
            None,
        ),
        "else_clause" => {
            let mut c = node.walk();
            let effect = if node
                .named_children(&mut c)
                .any(|n| matches!(n.kind(), "if_expression" | "if_statement"))
            {
                ControlFlowEffect::None
            } else {
                ControlFlowEffect::FlatIncrement
            };
            (effect, None)
        }
        "elif_clause" => (ControlFlowEffect::FlatIncrement, None),
        _ if BRANCH_AND_NEST_KINDS.contains(&kind) => (ControlFlowEffect::BranchAndNest, None),
        "closure_expression"
        | "lambda"
        | "arrow_function"
        | "function_expression"
        | "generator_function_expression"
        | "generator_function" => (ControlFlowEffect::NestOnly, None),
        "binary_expression" | "boolean_operator" => match logical_operator_token(node, kind) {
            op @ Some(_) if parent_logical_op != op => (ControlFlowEffect::FlatIncrement, op),
            op => (ControlFlowEffect::None, op),
        },
        "break_expression" | "continue_expression" | "break_statement" | "continue_statement" => {
            let mut c = node.walk();
            let labeled = node.child_by_field_name("label").is_some()
                || node
                    .named_children(&mut c)
                    .any(|n| matches!(n.kind(), "label" | "loop_label"));
            let effect = if labeled {
                ControlFlowEffect::FlatIncrement
            } else {
                ControlFlowEffect::None
            };
            (effect, None)
        }
        _ => (ControlFlowEffect::None, None),
    }
}

fn normalization_parent_rule(node: Syntax<'_>, kind: &str) -> (bool, Option<usize>) {
    if matches!(
        kind,
        "scoped_identifier"
            | "scoped_type_identifier"
            | "qualified_name"
            | "use_declaration"
            | "use_as_clause"
            | "use_list"
            | "import_statement"
            | "import_from_statement"
    ) {
        return (true, None);
    }
    if matches!(
        kind,
        "call_expression" | "call" | "invocation_expression" | "macro_invocation"
    ) {
        let excluded = node
            .child_by_field_name("function")
            .or_else(|| node.child_by_field_name("macro"))
            .map(|f| f.id());
        return (false, excluded);
    }
    if matches!(kind, "attribute" | "member_expression" | "field_expression") {
        let excluded = node
            .child_by_field_name("attribute")
            .or_else(|| node.child_by_field_name("property"))
            .or_else(|| node.child_by_field_name("field"))
            .map(|f| f.id());
        return (false, excluded);
    }
    (false, None)
}

fn is_normalizable_local_ident(
    kind: &str,
    node_id: usize,
    raw: &str,
    parent_rule: (bool, Option<usize>),
) -> bool {
    kind == "identifier"
        && !parent_rule.0
        && parent_rule.1 != Some(node_id)
        && !matches!(
            raw,
            "self"
                | "Self"
                | "super"
                | "crate"
                | "this"
                | "None"
                | "Some"
                | "Ok"
                | "Err"
                | "true"
                | "false"
                | "True"
                | "False"
                | "null"
                | "undefined"
                | "nil"
                | "_"
        )
}

struct IdentSlots<'a> {
    inline: [&'a str; 8],
    inline_len: usize,
    overflow: Vec<&'a str>,
}

impl<'a> IdentSlots<'a> {
    fn new() -> Self {
        Self {
            inline: [""; 8],
            inline_len: 0,
            overflow: Vec::new(),
        }
    }

    fn slot_for(&mut self, part: &'a str) -> usize {
        for (idx, existing) in self.inline[..self.inline_len].iter().enumerate() {
            if *existing == part {
                return idx;
            }
        }
        if let Some(pos) = self.overflow.iter().position(|&existing| existing == part) {
            return 8 + pos;
        }
        if self.inline_len < self.inline.len() {
            let slot = self.inline_len;
            self.inline[slot] = part;
            self.inline_len += 1;
            slot
        } else {
            let slot = 8 + self.overflow.len();
            self.overflow.push(part);
            slot
        }
    }
}

fn literal_skeleton_placeholder(kind: &str) -> Option<&'static str> {
    if kind == "string_literal"
        || kind == "raw_string_literal"
        || kind == "char_literal"
        || kind == "string"
        || kind == "template_string"
        || kind == "interpreted_string_literal"
        || kind == "raw_string"
    {
        return Some("$str");
    }
    if kind == "integer_literal"
        || kind == "float_literal"
        || kind == "number"
        || kind == "numeric_literal"
        || kind == "int_literal"
    {
        return Some("$num");
    }
    None
}

fn push_skeleton_token(skeleton_out: &mut String, token: &str) {
    if !skeleton_out.is_empty() {
        skeleton_out.push(' ');
    }
    skeleton_out.push_str(token);
}

fn push_normalized_token<'a>(
    out: &mut String,
    skeleton_out: Option<&mut String>,
    kind: &str,
    node_id: usize,
    part: &'a str,
    parent_rule: (bool, Option<usize>),
    ident_slots: &mut IdentSlots<'a>,
) {
    if !out.is_empty() {
        out.push(' ');
    }
    if is_normalizable_local_ident(kind, node_id, part, parent_rule) {
        let slot = ident_slots.slot_for(part);
        let token = format!("$v{slot}");
        out.push_str(&token);
        if let Some(skel) = skeleton_out {
            if !skel.is_empty() {
                skel.push(' ');
            }
            skel.push_str(&token);
        }
    } else {
        out.push_str(part);
        if let Some(skel) = skeleton_out {
            push_skeleton_token(skel, part);
        }
    }
}

/// Appends one leaf's tokens to the normalized stream and, unless masked, the
/// skeleton stream; returns whether the leaf counts as a content token.
fn push_leaf_tokens<'a>(
    out: &mut String,
    mut skeleton_out: Option<&mut String>,
    raw: &'a str,
    kind: &str,
    node_id: usize,
    parent_rule: (bool, Option<usize>),
    ident_slots: &mut IdentSlots<'a>,
) -> bool {
    if raw.is_empty() {
        return false;
    }
    if matches!(raw, ")" | "]" | "}") {
        for stream in std::iter::once(&mut *out).chain(skeleton_out.as_deref_mut()) {
            if stream.ends_with(" ,") {
                stream.truncate(stream.len() - 2);
            }
        }
    }
    for part in raw.split_whitespace() {
        push_normalized_token(
            out,
            skeleton_out.as_deref_mut(),
            kind,
            node_id,
            part,
            parent_rule,
            ident_slots,
        );
    }
    !matches!(raw, "{" | "}" | "(" | ")" | "[" | "]" | ";" | ",")
}

fn normalize_statement_into(
    stmt: Syntax<'_>,
    source: &str,
    out: &mut String,
    skeleton_out: &mut String,
    parents: &mut Vec<(bool, Option<usize>)>,
) -> usize {
    out.clear();
    skeleton_out.clear();
    parents.clear();
    let mut token_count = 0usize;
    let mut ident_slots = IdentSlots::new();
    let mut cursor = stmt.walk();
    let stmt_id = stmt.id();
    let mut inside_masked_literal_depth = 0usize;
    loop {
        let node = cursor.node();
        let node_id = node.id();
        let kind = node.kind();
        let skip = kind.contains("comment")
            || (node_id != stmt_id
                && (STATEMENT_CONTAINERS.contains(&kind)
                    || CONTROL_CLAUSES.contains(&kind)
                    || NESTED_DECLS.contains(&kind)));
        if !skip {
            if inside_masked_literal_depth > 0 {
                inside_masked_literal_depth += 1;
            } else if let Some(placeholder) = literal_skeleton_placeholder(kind) {
                push_skeleton_token(skeleton_out, placeholder);
                inside_masked_literal_depth = 1;
            }
            if node.child_count() == 0 {
                let parent_rule = parents.last().copied().unwrap_or((false, None));
                let skeleton = (inside_masked_literal_depth == 0).then_some(&mut *skeleton_out);
                token_count += usize::from(push_leaf_tokens(
                    out,
                    skeleton,
                    source[node.byte_range()].trim(),
                    kind,
                    node_id,
                    parent_rule,
                    &mut ident_slots,
                ));
            }
            if cursor.goto_first_child() {
                parents.push(normalization_parent_rule(node, kind));
                continue;
            }
            inside_masked_literal_depth = inside_masked_literal_depth.saturating_sub(1);
        }
        let ascend = || {
            parents.pop();
            inside_masked_literal_depth = inside_masked_literal_depth.saturating_sub(1);
        };
        if !super::walk::advance_cursor_within(&mut cursor, false, Some(stmt_id), ascend) {
            return token_count;
        }
    }
}
