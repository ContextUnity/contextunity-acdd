mod annotations;
mod expr;
mod type_imports;

use annotations::{
    annotation, annotation_reference_positions, extract_python_callback_params,
    record_python_lambda_callback_params,
};
pub(super) use expr::{call_value_depth, value_depth};
use expr::{literal_value, receiver_call};
pub(crate) use type_imports::AliasWrites;
use type_imports::type_only_imports;

use crate::ast::syntax::{collect, field, text, ScopeBindings, ScopeVisitor, SyntaxCollector};
use crate::languages::support::value_flow_core::{ScopeFrameFlags, ValueFlowCollectorCore};
use crate::languages::types::source_end;
use crate::semantic::{
    CollectionElementFact, SourcePosition, TypeExpr, ValueExpr, ValueFlowFacts,
};
use std::collections::HashSet;
use tree_sitter::Node;

fn direct_branch_end(node: Node<'_>) -> Option<SourcePosition> {
    let statement = node.parent()?;
    let body = if statement.kind() == "expression_statement" {
        statement.parent()?
    } else {
        statement
    };
    let body = (body.kind() == "block").then_some(body)?;
    let branch = body.parent()?;
    let conditional = match branch.kind() {
        "if_statement" => branch,
        "elif_clause" | "else_clause" => branch
            .parent()
            .filter(|parent| parent.kind() == "if_statement")?,
        _ => return None,
    };
    let parent = conditional.parent()?;
    let enclosing = if parent.kind() == "block" {
        parent.parent()?
    } else {
        parent
    };
    matches!(enclosing.kind(), "function_definition" | "module").then(|| source_end(body))
}

fn direct_assignment<'tree>(
    block: Node<'tree>,
    source: &str,
) -> Result<Option<(String, Node<'tree>)>, ()> {
    let mut assignment = None;
    let mut cursor = block.walk();
    for statement in block.named_children(&mut cursor) {
        let statement = if statement.kind() == "expression_statement" {
            let Some(expression) = statement.named_child(0) else {
                return Err(());
            };
            expression
        } else {
            statement
        };
        match statement.kind() {
            "comment" | "pass_statement" => {}
            "assignment" => {
                let Some(left) = statement
                    .child_by_field_name("left")
                    .filter(|left| left.kind() == "identifier")
                else {
                    return Err(());
                };
                if assignment.is_some() {
                    return Err(());
                }
                assignment = Some((text(left, source).to_owned(), statement));
            }
            _ => return Err(()),
        }
    }
    Ok(assignment)
}

fn branch_blocks<'tree>(node: Node<'tree>) -> Option<(Vec<Node<'tree>>, bool)> {
    let consequence = node.child_by_field_name("consequence")?;
    let mut branches = vec![consequence];
    let mut has_else = false;
    let mut cursor = node.walk();
    for alternative in node.children_by_field_name("alternative", &mut cursor) {
        match alternative.kind() {
            "elif_clause" => branches.push(alternative.child_by_field_name("consequence")?),
            "else_clause" => {
                branches.push(alternative.child_by_field_name("body")?);
                has_else = true;
            }
            _ => return None,
        }
    }
    Some((branches, has_else))
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of the visited callable"
)]
pub(crate) struct PythonValueFlowCollector<'a, 'tree> {
    root: Node<'tree>,
    module_export_facts: Option<super::module_exports::ModuleExportCollector<'tree>>,
    body: Option<Node<'tree>>,
    body_depth: Option<usize>,
    core: ValueFlowCollectorCore,
    return_last: Option<Node<'tree>>,
    return_prefix_valid: bool,
    aliases: Option<AliasWrites>,
    source: &'a str,
    class_scope: bool,
    local_scope: bool,
    decorated: bool,
    receiver: Option<&'a str>,
    init: bool,
    uncertain_callable: bool,
    collect_summary: bool,
    collect_return_summary: bool,
    summary: BodySummary,
}

impl<'a, 'tree> PythonValueFlowCollector<'a, 'tree> {
    fn is_known_local(&mut self, name: &str) -> bool {
        if self
            .core
            .facts_mut()
            .bindings
            .iter()
            .any(|binding| binding.name == name)
        {
            return true;
        }
        self.root
            .child_by_field_name("parameters")
            .is_some_and(|params| {
                let mut cursor = params.walk();
                let found = params.named_children(&mut cursor).any(|param| {
                    let pname = if param.kind() == "identifier" {
                        Some(text(param, self.source))
                    } else {
                        field(param, self.source, "name").or_else(|| {
                            param
                                .named_child(0)
                                .filter(|n| n.kind() == "identifier")
                                .map(|n| text(n, self.source))
                        })
                    };
                    pname == Some(name)
                });
                found
            })
    }

    fn bind(&mut self, target: Node<'_>, value: ValueExpr, at: SourcePosition, conditional: bool) {
        if target.kind() == "identifier" {
            let name = text(target, self.source).to_owned();
            if self.class_scope {
                self.core.push_field(name, at, value, conditional);
            } else {
                self.core.push_binding(name, at, value, conditional);
            }
        } else if target.kind() == "attribute" {
            if target
                .child_by_field_name("object")
                .is_some_and(|receiver| {
                    receiver.kind() == "identifier"
                        && Some(text(receiver, self.source)) == self.receiver
                })
            {
                if let Some(member) = field(target, self.source, "attribute") {
                    let stored = if self.init && !self.uncertain_callable {
                        value
                    } else {
                        ValueExpr::Unknown
                    };
                    self.core
                        .push_field(member.to_owned(), at, stored, conditional);
                }
            }
        } else if matches!(
            target.kind(),
            "tuple_pattern"
                | "list_pattern"
                | "pattern_list"
                | "list_splat_pattern"
                | "dictionary_splat_pattern"
        ) {
            let source_value = match &value {
                ValueExpr::Alias { name } if !self.is_known_local(name) => ValueExpr::Unknown,
                _ => value,
            };
            let mut bindings = Vec::new();
            ValueFlowCollectorCore::collect_destructuring_bindings(
                target,
                source_value,
                self.source,
                &mut bindings,
            );
            if self.class_scope {
                for binding in bindings {
                    self.core
                        .push_field(binding.name, at, binding.value, conditional);
                }
            } else {
                self.core
                    .push_destructured_bindings(bindings, at, None, conditional, |expr| expr);
            }
        }
    }

    fn bind_if_join(&mut self, node: Node<'_>, inherited_conditional: bool) {
        let Some((branches, has_else)) = branch_blocks(node) else {
            return;
        };
        let mut branch_assignments = Vec::with_capacity(branches.len());
        let mut joined_name: Option<String> = None;
        for branch in branches {
            let assignment = match direct_assignment(branch, self.source) {
                Ok(assignment) => assignment,
                Err(()) => return,
            };
            if let Some((name, _)) = &assignment {
                if joined_name.as_ref().is_some_and(|joined| joined != name) {
                    return;
                }
                joined_name.get_or_insert_with(|| name.clone());
            }
            branch_assignments.push(assignment);
        }
        let Some(name) = joined_name else {
            return;
        };

        let start = node.start_position();
        let prior_binding = self
            .core
            .facts()
            .bindings
            .iter()
            .filter(|binding| {
                binding.name == name
                    && !binding.conditional
                    && (binding.position.line, binding.position.column)
                        < (start.row + 1, start.column)
            })
            .map(|binding| (binding.position, &binding.value));
        let prior_join = self
            .core
            .facts()
            .branch_joins
            .iter()
            .filter(|join| {
                join.name == name
                    && !join.conditional
                    && (join.position.line, join.position.column) < (start.row + 1, start.column)
            })
            .map(|join| (join.position, &join.value));
        let incoming = prior_binding
            .into_iter()
            .chain(prior_join)
            .max_by_key(|(position, _)| (position.line, position.column))
            .map(|(_, value)| value.clone())
            .unwrap_or(ValueExpr::Unknown);
        let mut alternatives = branch_assignments
            .into_iter()
            .map(|assignment| match assignment {
                Some((_, statement)) => {
                    let right = statement.child_by_field_name("right");
                    let literal = right.and_then(|right| literal_value(right, self.source));
                    if let Some(literal) = literal {
                        literal
                    } else {
                        right.map_or(ValueExpr::Unknown, |right| {
                            value_depth(right, self.source, 0)
                        })
                    }
                }
                None => incoming.clone(),
            })
            .collect::<Vec<_>>();
        if !has_else {
            alternatives.push(incoming);
        }

        let mut joined = ValueExpr::BranchJoin { alternatives };
        if inherited_conditional {
            let Some(body_end) = direct_branch_end(node) else {
                return;
            };
            joined = ValueExpr::Scoped {
                value: Box::new(joined),
                body_end,
            };
        }
        let mut at = source_end(node);
        at.column = at.column.saturating_add(1);
        self.core
            .facts_mut()
            .branch_joins
            .push(crate::semantic::BranchJoinFact {
                name,
                value: joined,
                position: at,
                conditional: inherited_conditional,
            });
    }

    fn record_enter_summary(&mut self, node: Node<'tree>, lexical_scope: bool) {
        if self.collect_return_summary
            && matches!(
                node.kind(),
                "named_expression"
                    | "conditional_expression"
                    | "boolean_operator"
                    | "await"
                    | "yield"
                    | "lambda"
            )
        {
            self.summary.has_uncertain_expression = true;
        }
        if !lexical_scope {
            return;
        }
        if node.kind() == "yield" {
            self.summary.has_yield = true;
        }
        if matches!(node.kind(), "global_statement" | "nonlocal_statement") {
            let mut cursor = node.walk();
            self.summary.nonlocal_names.extend(
                node.named_children(&mut cursor)
                    .filter(|name| name.kind() == "identifier")
                    .map(|name| text(name, self.source).to_owned()),
            );
        }
    }

    fn collect_assignment_fact(&mut self, node: Node<'tree>, conditional: bool) {
        let Some(left) = node.child_by_field_name("left") else {
            return;
        };
        let right = node.child_by_field_name("right");
        let type_node = node.child_by_field_name("type");
        if !conditional && left.kind() == "identifier" {
            if let Some(TypeExpr::Applied { base, args }) =
                type_node.map(|ty| annotation(ty, self.source))
            {
                if matches!(base.as_str(), "list" | "List" | "Sequence" | "Iterable")
                    && args.len() == 1
                {
                    self.core.facts_mut().push(CollectionElementFact {
                        name: text(left, self.source).to_owned(),
                        position: source_end(node),
                        element_type: args[0].clone(),
                    });
                }
            }
        }
        let literal = right.and_then(|right| literal_value(right, self.source));
        // A declared class field type (`rows: list[Row] = []`) outranks its initializer literal.
        let annotated = |ty| ValueExpr::Annotated {
            type_expr: annotation(ty, self.source),
        };
        let assigned = match (self.class_scope, type_node, literal, right) {
            (true, Some(ty), ..) => annotated(ty),
            (_, _, Some(literal), _) => literal,
            (_, Some(ty), None, Some(_)) => annotated(ty),
            (_, None, None, Some(right)) => value_depth(right, self.source, 0),
            (.., None) => ValueExpr::Unknown,
        };
        let branch_end = conditional.then(|| direct_branch_end(node)).flatten();
        let assigned = if let Some(body_end) = branch_end {
            ValueExpr::Scoped {
                value: Box::new(assigned),
                body_end,
            }
        } else {
            assigned
        };
        self.bind(left, assigned, source_end(node), conditional);
    }

    fn collect_as_pattern_fact(&mut self, node: Node<'tree>, conditional: bool) {
        let Some(alias) = node.child_by_field_name("alias") else {
            return;
        };
        let name = if alias.kind() == "identifier" {
            alias
        } else {
            alias
                .named_child(0)
                .filter(|child| child.kind() == "identifier")
                .unwrap_or(alias)
        };
        // `with expr as name` binds name to expr. __enter__ that
        // returns self is that value; except-as stays unknown.
        let in_with = node
            .parent()
            .is_some_and(|parent| parent.kind() == "with_item");
        let async_with = in_with && {
            let mut cur = node.parent();
            let mut is_async = false;
            for _ in 0..3 {
                let Some(parent) = cur else { break };
                if parent.kind() == "with_statement" {
                    is_async = text(parent, self.source).trim_start().starts_with("async ");
                    break;
                }
                cur = parent.parent();
            }
            is_async
        };
        let bound = if in_with {
            node.named_child(0)
                .filter(|child| child.id() != alias.id())
                .map_or(ValueExpr::Unknown, |expr| {
                    receiver_call(
                        value_depth(expr, self.source, 0),
                        if async_with {
                            "__aenter__"
                        } else {
                            "__enter__"
                        },
                        expr,
                    )
                })
        } else {
            ValueExpr::Unknown
        };
        self.bind(name, bound, source_end(name), !in_with || conditional);
    }

    fn collect_node_facts(&mut self, node: Node<'tree>, kind: &str, conditional: bool) {
        match kind {
            "call" => {
                if let Some(context) = super::syntax_operations::extract(node, self.source) {
                    self.core.facts_mut().push(context);
                }
            }
            "assignment" => self.collect_assignment_fact(node, conditional),
            "augmented_assignment" => {
                if let Some(left) = node.child_by_field_name("left") {
                    self.bind(left, ValueExpr::Unknown, source_end(node), conditional);
                }
            }
            "named_expression" => {
                if let Some(name) = node.child_by_field_name("name") {
                    self.bind(
                        name,
                        node.child_by_field_name("value")
                            .map_or(ValueExpr::Unknown, |right| {
                                value_depth(right, self.source, 0)
                            }),
                        source_end(node),
                        conditional,
                    );
                }
            }
            "for_statement" => {
                if let Some(left) = node.child_by_field_name("left") {
                    let value = match (
                        node.child_by_field_name("right"),
                        node.child_by_field_name("body"),
                    ) {
                        (Some(iterable), Some(body))
                            if left.kind() == "identifier" && iterable.kind() == "identifier" =>
                        {
                            ValueExpr::LoopElement {
                                iterable: text(iterable, self.source).to_owned(),
                                body_end: source_end(body),
                            }
                        }
                        _ => ValueExpr::Unknown,
                    };
                    let bounded = matches!(value, ValueExpr::LoopElement { .. });
                    self.bind(left, value, source_end(left), !bounded);
                }
            }
            "as_pattern" => self.collect_as_pattern_fact(node, conditional),
            "delete_statement" => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.bind(child, ValueExpr::Unknown, source_end(node), conditional);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn enter(&mut self, node: Node<'tree>) {
        self.enter_with_kind(node, node.kind());
    }

    fn track_body_return_position(&mut self, node: Node<'tree>, kind: &str, is_body: bool) {
        if is_body {
            self.body_depth = Some(self.core.scope_state().depth());
        }
        let is_direct_child = self
            .body_depth
            .is_some_and(|d| self.core.scope_state().depth() == d + 1);
        if is_direct_child && kind != "comment" {
            if let Some(previous) = self.return_last {
                self.return_prefix_valid &= valid_return_prefix(previous);
            }
            self.return_last = Some(node);
        }
    }

    pub(crate) fn enter_with_kind(&mut self, node: Node<'tree>, kind: &str) {
        if let Some(aliases) = &mut self.aliases {
            aliases.enter_with_kind(node, kind, self.source);
        }
        let prev = self.core.scope_state().current_or_default();
        let is_body = self.body == Some(node);
        let active = is_body || prev.is_active();
        let conditional = !is_body && prev.is_branch_conditional();
        let collect_facts = is_body || prev.collects_facts();
        let lexical_scope = is_body || prev.is_lexical_scope();
        if !active {
            self.core.scope_state_mut().push(ScopeFrameFlags::new());
            return;
        }
        self.track_body_return_position(node, kind, is_body);
        if self.collect_summary {
            self.record_enter_summary(node, lexical_scope);
        }

        let nested_scope = matches!(kind, "function_definition" | "class_definition" | "lambda");
        if self.try_enter_skipped_frame(node, kind, collect_facts, nested_scope, conditional) {
            return;
        }
        let conditional = conditional
            || matches!(
                kind,
                "if_statement"
                    | "elif_clause"
                    | "else_clause"
                    | "for_statement"
                    | "while_statement"
                    | "try_statement"
                    | "except_clause"
                    | "finally_clause"
                    | "match_statement"
                    | "conditional_expression"
                    | "boolean_operator"
            );
        if collect_facts {
            self.collect_node_facts(node, kind, conditional);
        }
        self.core.scope_state_mut().push(
            ScopeFrameFlags::new()
                .with(ScopeFrameFlags::ACTIVE, true)
                .with(ScopeFrameFlags::BRANCH_CONDITIONAL, conditional)
                .with(
                    ScopeFrameFlags::COLLECT_FACTS,
                    collect_facts && !nested_scope,
                )
                .with(
                    ScopeFrameFlags::LEXICAL_SCOPE,
                    lexical_scope && !nested_scope,
                ),
        );
    }

    fn try_enter_skipped_frame(
        &mut self,
        node: Node<'tree>,
        kind: &str,
        collect_facts: bool,
        nested_scope: bool,
        conditional: bool,
    ) -> bool {
        if !self.local_scope
            && !self.class_scope
            && matches!(kind, "assignment" | "type_alias_statement")
            && super::common::type_alias(node, self.source)
        {
            self.core.scope_state_mut().push(
                ScopeFrameFlags::new().with(ScopeFrameFlags::BRANCH_CONDITIONAL, conditional),
            );
            return true;
        }
        if collect_facts
            && self.local_scope
            && matches!(kind, "function_definition" | "class_definition")
        {
            if let Some(name) = node.child_by_field_name("name") {
                self.bind(name, ValueExpr::Unknown, source_end(node), conditional);
            }
        }
        if (collect_facts && nested_scope) || (!collect_facts && !self.collect_summary) {
            self.core.scope_state_mut().push(
                ScopeFrameFlags::new()
                    .with(
                        ScopeFrameFlags::ACTIVE,
                        collect_facts && self.collect_summary && self.collect_return_summary,
                    )
                    .with(ScopeFrameFlags::BRANCH_CONDITIONAL, conditional),
            );
            return true;
        }
        false
    }

    pub(crate) fn exit(&mut self, node: Node<'tree>) {
        if self.body == Some(node) {
            self.body_depth = None;
        }
        let collect_facts = self
            .core
            .scope_state_mut()
            .pop()
            .is_some_and(|flags| flags.collects_facts());
        let inherited_conditional = self.core.scope_state().is_conditional();
        if collect_facts && self.local_scope && !self.class_scope && node.kind() == "if_statement" {
            self.bind_if_join(node, inherited_conditional);
        }
        if let Some(aliases) = &mut self.aliases {
            aliases.exit();
        }
    }
}

#[derive(Default)]
struct BodySummary {
    has_yield: bool,
    has_uncertain_expression: bool,
    nonlocal_names: HashSet<String>,
}

fn valid_return_prefix(previous: Node<'_>) -> bool {
    match previous.kind() {
        "pass_statement" | "import_statement" | "import_from_statement" => true,
        "expression_statement" => previous.named_child(0).is_some_and(|expression| {
            expression.kind() == "string"
                || (expression.kind() == "assignment"
                    && expression
                        .child_by_field_name("left")
                        .is_some_and(|left| left.kind() == "identifier"))
        }),
        _ => false,
    }
}

fn returned_value(statement: Node<'_>, source: &str) -> Option<(ValueExpr, SourcePosition)> {
    if statement.kind() != "return_statement" {
        return None;
    }
    let expression = statement.named_child(0)?;
    let returned = value_depth(expression, source, 0);
    (!matches!(returned, ValueExpr::Unknown)).then(|| (returned, source_end(expression)))
}

impl<'a, 'tree> PythonValueFlowCollector<'a, 'tree> {
    fn empty(
        node: Node<'tree>,
        source: &'a str,
        collect_aliases: bool,
        facts: ValueFlowFacts,
    ) -> Self {
        let mut core = ValueFlowCollectorCore::with_scope_capacity(32);
        *core.facts_mut() = facts;
        Self {
            root: node,
            module_export_facts: (node.kind() == "module")
                .then(|| super::module_exports::ModuleExportCollector::new(node)),
            body: None,
            body_depth: None,
            core,
            return_last: None,
            return_prefix_valid: true,
            aliases: collect_aliases.then(AliasWrites::new),
            source,
            class_scope: false,
            local_scope: false,
            decorated: false,
            receiver: None,
            init: false,
            uncertain_callable: false,
            collect_summary: false,
            collect_return_summary: false,
            summary: BodySummary::default(),
        }
    }
    pub(crate) fn new(node: Node<'tree>, source: &'a str, collect_aliases: bool) -> Self {
        if super::common::type_alias(node, source) {
            let right = node.child_by_field_name("right").or_else(|| {
                (node.kind() == "type_alias_statement")
                    .then(|| node.named_child(node.named_child_count().saturating_sub(1)))
                    .flatten()
            });
            let alias_type = right
                .map(|right| {
                    if right.kind() == "call" {
                        if field(right, source, "function").is_some_and(|callee| {
                            super::common::typing_name(callee) == "TypeAliasType"
                        }) {
                            right
                                .child_by_field_name("arguments")
                                .and_then(|arguments| arguments.named_child(1))
                                .map_or(TypeExpr::Unknown, |value| annotation(value, source))
                        } else {
                            TypeExpr::Unknown
                        }
                    } else {
                        annotation(right, source)
                    }
                })
                .unwrap_or(TypeExpr::Unknown);
            let facts = ValueFlowFacts {
                framework: Some(Box::new(crate::semantic::FrameworkScopeFacts {
                    alias_type: Some(alias_type),
                    ..Default::default()
                })),
                ..Default::default()
            };
            return Self::empty(node, source, collect_aliases, facts);
        }
        if !matches!(
            node.kind(),
            "module" | "class_definition" | "function_definition" | "lambda"
        ) {
            return Self::empty(node, source, collect_aliases, ValueFlowFacts::default());
        }
        let is_lambda = node.kind() == "lambda";
        let callable = node.kind() == "function_definition";
        let body = if node.kind() == "module" {
            Some(node)
        } else {
            node.child_by_field_name("body")
        };
        let decorated = node
            .parent()
            .is_some_and(|parent| parent.kind() == "decorated_definition");
        let initially_uncertain =
            callable && (decorated || text(node, source).trim_start().starts_with("async "));
        let collect_return_summary = callable && !initially_uncertain;
        let receiver = if callable {
            node.child_by_field_name("parameters")
                .and_then(|params| params.named_child(0))
                .and_then(|parameter| {
                    if parameter.kind() == "identifier" {
                        Some(text(parameter, source))
                    } else {
                        field(parameter, source, "name").or_else(|| {
                            parameter
                                .named_child(0)
                                .filter(|name| name.kind() == "identifier")
                                .map(|name| text(name, source))
                        })
                    }
                })
                .filter(|name| matches!(*name, "self" | "cls"))
        } else {
            None
        };
        let mut collector = PythonValueFlowCollector {
            root: node,
            module_export_facts: (node.kind() == "module")
                .then(|| super::module_exports::ModuleExportCollector::new(node)),
            body,
            body_depth: None,
            core: ValueFlowCollectorCore::with_scope_capacity(32),
            return_last: None,
            return_prefix_valid: true,
            aliases: collect_aliases.then(AliasWrites::new),
            source,
            class_scope: node.kind() == "class_definition",
            local_scope: callable || is_lambda,
            decorated,
            receiver,
            init: field(node, source, "name") == Some("__init__"),
            uncertain_callable: initially_uncertain,
            collect_summary: callable,
            collect_return_summary,
            summary: BodySummary::default(),
        };
        if is_lambda {
            record_python_lambda_callback_params(node, source, &mut collector.core);
            return collector;
        }
        if callable {
            Self::populate_callable_signature(node, source, receiver, &mut collector.core);
        }
        collector
    }

    fn populate_callable_signature(
        node: Node<'tree>,
        source: &'a str,
        receiver: Option<&'a str>,
        core: &mut ValueFlowCollectorCore,
    ) {
        let mut sig_params = Vec::new();
        if let Some(parameters) = node.child_by_field_name("parameters") {
            let mut cursor = parameters.walk();
            for (idx, parameter) in parameters.named_children(&mut cursor).enumerate() {
                if idx == 0 && receiver.is_some() {
                    continue;
                }
                let param_name = if parameter.kind() == "identifier" {
                    Some(text(parameter, source))
                } else {
                    field(parameter, source, "name").or_else(|| {
                        parameter
                            .named_child(0)
                            .filter(|name| name.kind() == "identifier")
                            .map(|name| text(name, source))
                    })
                };
                let mut param_ty = TypeExpr::Unknown;
                let mut callback_params = Vec::new();
                if let Some(ty) = parameter.child_by_field_name("type") {
                    annotation_reference_positions(ty, source, core.facts_mut());
                    let parsed = annotation(ty, source);
                    callback_params = extract_python_callback_params(ty, source);
                    if let Some(name) = param_name {
                        if let TypeExpr::Applied { base, args } = &parsed {
                            if matches!(base.as_str(), "list" | "List" | "Sequence" | "Iterable")
                                && args.len() == 1
                            {
                                core.facts_mut().push(CollectionElementFact {
                                    name: name.to_owned(),
                                    position: crate::languages::types::source_start(node),
                                    element_type: args[0].clone(),
                                });
                            }
                        }
                    }
                    param_ty = parsed;
                }
                if sig_params.len() < 128 {
                    sig_params.push(crate::semantic::CallableParameter {
                        name: param_name.map(str::to_owned),
                        type_expr: param_ty,
                        callback_params,
                    });
                }
            }
        }
        if let Some(ret) = node.child_by_field_name("return_type") {
            annotation_reference_positions(ret, source, core.facts_mut());
        }
        if !sig_params.iter().any(|p| !p.callback_params.is_empty()) {
            return;
        }
        let sig = crate::semantic::CallableSignature {
            has_receiver: receiver.is_some(),
            params: sig_params,
            return_type: node
                .child_by_field_name("return_type")
                .map(|ret| annotation(ret, source)),
        };
        if sig.valid() {
            core.facts_mut().callable_signature = Some(sig);
        }
    }
    pub(crate) fn module_aliases(&self) -> HashSet<String> {
        self.aliases
            .as_ref()
            .map_or_else(HashSet::new, AliasWrites::aliases)
    }
    pub(crate) fn observe_module_event(&mut self, node: Node<'tree>, entering: bool) {
        if let Some(exports) = &mut self.module_export_facts {
            exports.observe(node, entering, self.source);
        }
    }
    pub(crate) fn module_exports(
        &self,
        bindings: &ScopeBindings,
    ) -> Option<(
        Vec<crate::semantic::ExportBinding>,
        Vec<crate::languages::types::LazyExport>,
    )> {
        self.module_export_facts
            .as_ref()
            .map(|exports| exports.outputs(self.source, bindings))
    }
    fn apply_nonlocal_invalidations(&mut self) {
        if self.uncertain_callable && self.init {
            for field in &mut self.core.facts_mut().fields {
                field.value = ValueExpr::Unknown;
            }
        }
        for name in &self.summary.nonlocal_names {
            for binding in &mut self.core.facts_mut().bindings {
                if binding.name == *name {
                    binding.value = ValueExpr::Unknown;
                }
            }
        }
        let mut scoped_names: Vec<_> = self.summary.nonlocal_names.iter().collect();
        scoped_names.sort_unstable();
        let start = self.root.start_position();
        for name in scoped_names {
            self.core.push_binding(
                name.clone(),
                SourcePosition {
                    line: start.row + 1,
                    column: start.column,
                },
                ValueExpr::Unknown,
                false,
            );
        }
    }

    fn finalize_callable_return(&mut self, return_statement: Option<Node<'tree>>) {
        let node = self.root;
        let source = self.source;
        let async_callable = text(node, source).trim_start().starts_with("async ");
        if async_callable {
            if !self.decorated && !self.summary.has_yield {
                // An async function's declared type describes the awaited
                // result, not the ordinary call result (a coroutine).
                self.core.facts_mut().async_return_type = node
                    .child_by_field_name("return_type")
                    .map(|ty| annotation(ty, source));
            }
        } else if !self.uncertain_callable {
            let return_type = node
                .child_by_field_name("return_type")
                .map(|ty| annotation(ty, source));
            self.core.facts_mut().set_return_type_if_none(return_type);
        }
        if !self.uncertain_callable
            && self.summary.nonlocal_names.is_empty()
            && self.collect_return_summary
            && !self.summary.has_uncertain_expression
        {
            if let Some((returned, at)) =
                return_statement.and_then(|statement| returned_value(statement, source))
            {
                self.core.facts_mut().return_value = Some(returned);
                self.core.facts_mut().set_return_position(at);
            }
        }
    }

    pub(crate) fn finish(mut self) -> ValueFlowFacts {
        let return_statement = self
            .return_last
            .filter(|last| self.return_prefix_valid && last.kind() == "return_statement");
        self.uncertain_callable |= self.local_scope && self.summary.has_yield;
        self.apply_nonlocal_invalidations();
        if self.local_scope {
            self.finalize_callable_return(return_statement);
        }
        if self.root.kind() == "module" {
            for import in type_only_imports(self.root, self.source) {
                self.core.facts_mut().push(import);
            }
        }
        self.core.finish()
    }
}

impl<'tree> SyntaxCollector<'tree> for PythonValueFlowCollector<'_, 'tree> {
    type Output = ValueFlowFacts;
    fn enter(&mut self, node: Node<'tree>) {
        PythonValueFlowCollector::enter(self, node);
    }
    fn exit(&mut self, node: Node<'tree>) {
        PythonValueFlowCollector::exit(self, node);
    }
    fn finish(self) -> ValueFlowFacts {
        PythonValueFlowCollector::finish(self)
    }
}

impl<'source, 'tree> ScopeVisitor<'source, 'tree> for PythonValueFlowCollector<'source, 'tree> {
    fn enter(&mut self, node: Node<'tree>) {
        PythonValueFlowCollector::enter(self, node);
    }

    fn enter_with_kind(&mut self, node: Node<'tree>, kind: &str) {
        PythonValueFlowCollector::enter_with_kind(self, node, kind);
    }

    fn exit(&mut self, node: Node<'tree>) {
        PythonValueFlowCollector::exit(self, node);
    }

    fn observe_module_event(&mut self, node: Node<'tree>, entering: bool) {
        PythonValueFlowCollector::observe_module_event(self, node, entering);
    }

    fn module_exports(
        &self,
        bindings: &ScopeBindings,
    ) -> Option<(Vec<crate::semantic::ExportBinding>, serde_json::Value)> {
        PythonValueFlowCollector::module_exports(self, bindings)
            .map(|(exports, lazy)| (exports, serde_json::json!(lazy)))
    }

    fn finish(
        self: Box<Self>,
        collect_module_aliases: bool,
    ) -> (ValueFlowFacts, Option<HashSet<String>>) {
        let aliases = collect_module_aliases.then(|| self.module_aliases());
        ((*self).finish(), aliases)
    }
}

pub(super) fn extract(node: Node<'_>, source: &str) -> ValueFlowFacts {
    collect(node, PythonValueFlowCollector::new(node, source, false))
}

#[cfg(test)]
mod tests {
    use super::extract;

    #[test]
    fn test_persistence_type_only_imports() {
        let source = "from typing import TYPE_CHECKING\n\nclass PersistenceMixin:\n    if TYPE_CHECKING:\n        from contextunity.router.service.payloads import GraphEntry\n";
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_python::language())
            .unwrap();
        for ordinary in ["", "value = 1\n", "def plain():\n    pass\n"] {
            let tree = parser.parse(ordinary, None).unwrap();
            let facts = extract(tree.root_node(), ordinary);
            assert!(
                facts.framework.is_none(),
                "ordinary module needs no framework allocation: {ordinary:?}"
            );
        }
        for source in [
            "def plain() -> None:\n    pass\n",
            "def plain(value: None):\n    pass\n",
        ] {
            let tree = parser.parse(source, None).unwrap();
            let function = tree.root_node().named_child(0).unwrap();
            let facts = extract(function, source);
            assert!(
                facts.framework.is_none(),
                "None annotation needs no framework allocation: {source:?}"
            );
        }
        let annotated = "def plain(value: Input) -> Output:\n    pass\n";
        let tree = parser.parse(annotated, None).unwrap();
        let facts = extract(tree.root_node().named_child(0).unwrap(), annotated);
        assert!(facts.framework.is_some());
        let annotation_references: Vec<_> = facts.annotation_references().collect();
        assert_eq!(annotation_references.len(), 2);
        assert_eq!(annotation_references[0].expression, "Input");
        assert_eq!(annotation_references[1].expression, "Output");
        let tree = parser.parse(source, None).unwrap();
        let facts = extract(tree.root_node(), source);
        assert!(facts.framework.is_some());
        let type_only_imports: Vec<_> = facts.type_only_imports().collect();
        assert_eq!(type_only_imports.len(), 1);
        assert_eq!(type_only_imports[0].alias, "GraphEntry");
    }
}
