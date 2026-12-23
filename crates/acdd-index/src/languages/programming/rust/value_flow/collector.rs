use super::closures::{enclosing_call_argument, push_builtin_closure_projections};
use super::expr::{sanitize_binding_value, value_depth};
use super::macros::{
    collect_ancestor_shadows, encloses, file_macro_facts, parse_thread_local_statics,
    FileMacroFacts,
};
use super::paths::{callee_name, strip_pattern_wrappers};
use super::types::{
    extract_callable_signature, generic_names, generic_param_serializer_bound, is_async,
    type_expr_has_unknown, type_expr_inner,
};
use crate::ast::syntax::{text, ScopeVisitor};
use crate::ast::walk::{collect, SyntaxCollector};
use crate::languages::support::value_flow_core::{ScopeFrameFlags, ValueFlowCollectorCore};
use crate::semantic::types::{
    model::{CallSiteEvidence, ValueExpr, ValueFlowFacts},
    primitives::{SourcePosition, TypeExpr},
};
use std::collections::HashSet;
use tree_sitter::Node;

pub(crate) struct RustValueFlowCollector<'source, 'tree> {
    pub(super) root: Node<'tree>,
    body: Option<Node<'tree>>,
    pub(super) source: &'source str,
    file_facts: std::sync::Arc<FileMacroFacts>,
    pub(super) core: ValueFlowCollectorCore,
    pub(super) generic_names: Option<HashSet<&'source str>>,
    block_shadows: Vec<HashSet<&'static str>>,
    closure_depth: usize,
}

#[derive(Clone, Copy)]
pub(super) struct PatternBindOptions {
    pub(super) position: SourcePosition,
    pub(super) body_end: Option<SourcePosition>,
    pub(super) conditional: bool,
    pub(super) skip_uppercase_ident: bool,
    pub(super) wrap_unknown: bool,
}

impl<'source, 'tree> RustValueFlowCollector<'source, 'tree> {
    pub(crate) fn new(node: Node<'tree>, source: &'source str) -> Self {
        let file_facts = file_macro_facts(node, source);
        let root_shadows = collect_ancestor_shadows(node, &file_facts);
        let block_shadows = vec![root_shadows];
        let mut core = ValueFlowCollectorCore::with_scope_capacity(16);
        collect_enclosing_thread_locals(node, &file_facts, &mut core);

        let mut generics = None;
        let mut collector = Self {
            root: node,
            body: node.child_by_field_name("body"),
            source,
            file_facts,
            core,
            generic_names: None,
            block_shadows,
            closure_depth: 0,
        };
        if matches!(node.kind(), "type_item" | "const_item" | "static_item") {
            let names = generics.get_or_insert_with(|| generic_names(node, source));
            let alias = node
                .child_by_field_name("type")
                .map(|ty| type_expr_inner(ty, source, names, 0));
            collector.core.facts_mut().set_alias_type_if_none(alias);
        }
        if matches!(node.kind(), "function_item" | "function_signature_item") {
            let names = generics.get_or_insert_with(|| generic_names(node, source));
            collector.init_function_facts(node, names);
        }
        if node.kind() == "struct_item" {
            let names = generics.get_or_insert_with(|| generic_names(node, source));
            collector.init_struct_fields(names);
        }
        collector.generic_names = generics;
        collector
    }

    fn init_function_facts(&mut self, fn_node: Node<'tree>, names: &HashSet<&'source str>) {
        let source = self.source;
        let ret_ty = fn_node.child_by_field_name("return_type").map(|ty| {
            if is_async(fn_node, source) {
                TypeExpr::Unknown
            } else {
                type_expr_inner(ty, source, names, 0)
            }
        });
        if let Some(sig) = extract_callable_signature(fn_node, source, names, ret_ty.clone()) {
            self.core.facts_mut().callable_signature = Some(sig);
        }
        self.core.facts_mut().set_return_type_if_none(ret_ty);
        let Some(parameters) = fn_node.child_by_field_name("parameters") else {
            return;
        };
        let mut cursor = parameters.walk();
        for parameter in parameters.named_children(&mut cursor) {
            self.init_function_parameter(fn_node, parameter, names);
        }
    }

    fn init_function_parameter(
        &mut self,
        fn_node: Node<'tree>,
        parameter: Node<'tree>,
        names: &HashSet<&'source str>,
    ) {
        let source = self.source;
        if super::super::params::is_receiver(parameter) {
            let syntax = text(parameter, source).trim();
            let mut type_expr = TypeExpr::Named {
                name: "Self".to_owned(),
            };
            if syntax.starts_with('&') {
                type_expr = TypeExpr::Applied {
                    base: if syntax
                        .split_whitespace()
                        .any(|part| matches!(part, "mut" | "&mut"))
                    {
                        "&mut"
                    } else {
                        "&"
                    }
                    .to_owned(),
                    args: vec![type_expr],
                };
            }
            let position = parameter.end_position();
            self.core.push_binding(
                "self".to_owned(),
                SourcePosition {
                    line: position.row + 1,
                    column: position.column,
                },
                ValueExpr::Annotated { type_expr },
                false,
            );
            return;
        }
        let (Some(pattern), Some(annotation)) = (
            parameter.child_by_field_name("pattern"),
            parameter.child_by_field_name("type"),
        ) else {
            return;
        };
        let position = parameter.end_position();
        let bind_pos = SourcePosition {
            line: position.row + 1,
            column: position.column,
        };
        let resolved = match type_expr_inner(annotation, source, names, 0) {
            TypeExpr::Unknown
                if annotation.kind() == "type_identifier"
                    && generic_param_serializer_bound(
                        fn_node,
                        text(annotation, source).trim(),
                        source,
                    ) =>
            {
                TypeExpr::Named {
                    name: "serde::Serializer".to_owned(),
                }
            }
            other => other,
        };
        let nominal = super::types::unwrap_reference_type(annotation);
        if (nominal.kind() == "primitive_type" && text(nominal, source) != "str")
            || matches!(resolved, TypeExpr::Unknown)
        {
            return;
        }
        self.bind_rust_pattern(
            pattern,
            ValueExpr::Annotated {
                type_expr: resolved,
            },
            PatternBindOptions {
                position: bind_pos,
                body_end: None,
                conditional: false,
                skip_uppercase_ident: false,
                wrap_unknown: false,
            },
        );
    }

    fn init_struct_fields(&mut self, names: &HashSet<&'source str>) {
        let Some(body) = self.body else {
            return;
        };
        let source = self.source;
        let mut cursor = body.walk();
        if body.kind() == "ordered_field_declaration_list" {
            for (ordinal, ty) in body.children_by_field_name("type", &mut cursor).enumerate() {
                let position = ty.start_position();
                self.core.push_field(
                    ordinal.to_string(),
                    SourcePosition {
                        line: position.row + 1,
                        column: position.column,
                    },
                    ValueExpr::Annotated {
                        type_expr: type_expr_inner(ty, source, names, 0),
                    },
                    false,
                );
            }
        } else {
            for field in body.named_children(&mut cursor) {
                if field.kind() != "field_declaration" {
                    continue;
                }
                if let (Some(name), Some(ty)) = (
                    field.child_by_field_name("name"),
                    field.child_by_field_name("type"),
                ) {
                    let position = field.start_position();
                    self.core.push_field(
                        text(name, source).to_owned(),
                        SourcePosition {
                            line: position.row + 1,
                            column: position.column,
                        },
                        ValueExpr::Annotated {
                            type_expr: type_expr_inner(ty, source, names, 0),
                        },
                        false,
                    );
                }
            }
        }
        self.body = None;
    }

    pub(super) fn current_shadows(&self) -> HashSet<&'static str> {
        self.block_shadows.iter().flatten().copied().collect()
    }

    pub(super) fn push_binding_checked(
        &mut self,
        name: String,
        position: SourcePosition,
        value: ValueExpr,
        conditional: bool,
    ) {
        if name.is_empty() || name.len() > 4_096 || position.line == 0 {
            return;
        }
        self.core
            .push_binding(name, position, sanitize_binding_value(value), conditional);
    }

    pub(crate) fn enter(&mut self, current: Node<'tree>, kind: &str) {
        let parent = self.core.scope_state().current_or_default();
        let active = self.body == Some(current)
            || (parent.is_active()
                && !matches!(
                    kind,
                    "function_item" | "impl_item" | "trait_item" | "mod_item"
                ));
        let branch_conditional = parent.is_branch_conditional()
            || (self.body != Some(current)
                && matches!(
                    kind,
                    "if_expression"
                        | "match_expression"
                        | "while_expression"
                        | "for_expression"
                        | "loop_expression"
                ));
        self.core.scope_state_mut().push(
            ScopeFrameFlags::new()
                .with(ScopeFrameFlags::ACTIVE, active)
                .with(ScopeFrameFlags::BRANCH_CONDITIONAL, branch_conditional)
                .with(ScopeFrameFlags::COLLECT_FACTS, active),
        );
        if !active {
            return;
        }
        match kind {
            "macro_invocation" => self.handle_thread_local_macro(current),
            "block" => self.push_block_macro_shadows(current),
            "macro_definition" => self.record_block_macro_shadow(current),
            "for_expression" => self.handle_for_expression(current),
            "closure_expression" => self.handle_closure_expression(current),
            "let_declaration" if self.closure_depth == 0 => {
                self.handle_let_or_assignment(current);
            }
            "assignment_expression" | "compound_assignment_expr" => {
                self.handle_let_or_assignment(current);
            }
            "let_condition" => self.handle_let_condition(current),
            "match_arm" => self.handle_match_arm(current),
            _ => {}
        }
    }

    fn handle_thread_local_macro(&mut self, current: Node<'tree>) {
        let Some(m_name) = current.child_by_field_name("macro") else {
            return;
        };
        if !matches!(
            text(m_name, self.source).trim(),
            "thread_local" | "std::thread_local"
        ) {
            return;
        }
        let Some(tree) = current
            .named_children(&mut current.walk())
            .find(|c| c.kind() == "token_tree")
        else {
            return;
        };
        let cond = self.core.scope_state().is_conditional();
        for (name, pos, ty_expr) in parse_thread_local_statics(tree, self.source) {
            self.push_binding_checked(
                name,
                pos,
                ValueExpr::Annotated {
                    type_expr: TypeExpr::Applied {
                        base: "std::thread::LocalKey".to_owned(),
                        args: vec![ty_expr],
                    },
                },
                cond,
            );
        }
    }

    fn push_block_macro_shadows(&mut self, current: Node<'tree>) {
        let start = current.start_byte();
        let block_set = self
            .file_facts
            .scopes
            .iter()
            .find(|scope| scope.is_block && scope.range.start == start)
            .map(|scope| scope.imports.clone())
            .unwrap_or_default();
        self.block_shadows.push(block_set);
    }

    fn record_block_macro_shadow(&mut self, current: Node<'tree>) {
        if let Some(m_name) = current.child_by_field_name("name") {
            let name = text(m_name, self.source).trim();
            if let Some(last) = self.block_shadows.last_mut() {
                if name == "vec" {
                    last.insert("vec");
                } else if name == "format" {
                    last.insert("format");
                }
            }
        }
    }

    fn handle_for_expression(&mut self, current: Node<'tree>) {
        let (Some(pattern), Some(iterable), Some(body)) = (
            current.child_by_field_name("pattern"),
            current.child_by_field_name("value"),
            current.child_by_field_name("body"),
        ) else {
            return;
        };
        let start = body.start_position();
        let end = body.end_position();
        let body_pos = SourcePosition {
            line: start.row + 1,
            column: start.column,
        };
        let body_end = SourcePosition {
            line: end.row + 1,
            column: end.column,
        };
        let iter_expr = value_depth(iterable, self.source, 0, &self.current_shadows());
        let iter_item = match iter_expr {
            ValueExpr::RustProject {
                value,
                operation: crate::semantic::types::model::RustProjection::ClosureFlatMap,
            } => ValueExpr::RustProject {
                value,
                operation: crate::semantic::types::model::RustProjection::FlatMapItem,
            },
            ValueExpr::RustProject {
                operation: crate::semantic::types::model::RustProjection::ClosureFilterMap,
                ..
            } => ValueExpr::RustProject {
                value: Box::new(iter_expr),
                operation: crate::semantic::types::model::RustProjection::IteratorItem,
            },
            other => ValueExpr::RustProject {
                value: Box::new(ValueExpr::Project {
                    value: Box::new(other),
                    member: "into_iter".to_owned(),
                }),
                operation: crate::semantic::types::model::RustProjection::IteratorItem,
            },
        };
        self.bind_rust_pattern(
            pattern,
            iter_item,
            PatternBindOptions {
                position: body_pos,
                body_end: Some(body_end),
                conditional: false,
                skip_uppercase_ident: false,
                wrap_unknown: true,
            },
        );
    }

    fn handle_closure_expression(&mut self, current: Node<'tree>) {
        self.closure_depth += 1;
        let body_end_pos = current.end_position();
        let body_end = SourcePosition {
            line: body_end_pos.row + 1,
            column: body_end_pos.column,
        };
        let inferred_param_values = self.infer_closure_param_values(current);
        let Some(params) = current.child_by_field_name("parameters") else {
            return;
        };
        let mut cursor = params.walk();
        for (idx, param) in params.named_children(&mut cursor).enumerate() {
            let (param_node, explicit_type) = if param.kind() == "parameter" {
                (
                    param.child_by_field_name("pattern"),
                    param.child_by_field_name("type").map(|ty| {
                        let names = self
                            .generic_names
                            .get_or_insert_with(|| generic_names(self.root, self.source));
                        type_expr_inner(ty, self.source, names, 0)
                    }),
                )
            } else {
                (Some(param), None)
            };
            let Some(param_node) = param_node else {
                continue;
            };
            let val_expr = if let Some(ty) = explicit_type {
                ValueExpr::Annotated { type_expr: ty }
            } else if let Some(Some(inferred)) = inferred_param_values.get(idx) {
                inferred.clone()
            } else {
                ValueExpr::Unknown
            };
            let pos = param.end_position();
            let position = SourcePosition {
                line: pos.row + 1,
                column: pos.column,
            };
            self.bind_rust_pattern(
                param_node,
                val_expr,
                PatternBindOptions {
                    position,
                    body_end: Some(body_end),
                    conditional: false,
                    skip_uppercase_ident: false,
                    wrap_unknown: true,
                },
            );
        }
    }

    fn infer_closure_param_values(&self, closure: Node<'_>) -> Vec<Option<ValueExpr>> {
        let mut inferred = Vec::new();
        let Some((parent, arg_node, arg_idx, call)) = enclosing_call_argument(closure) else {
            return inferred;
        };
        let Some(func) = call.child_by_field_name("function").map(|f| {
            if f.kind() == "generic_function" {
                f.child_by_field_name("function").unwrap_or(f)
            } else {
                f
            }
        }) else {
            return inferred;
        };
        let param_count = closure
            .child_by_field_name("parameters")
            .map_or(0, |p| p.named_child_count());
        if func.kind() == "field_expression" {
            let Some(field) = func.child_by_field_name("field") else {
                return inferred;
            };
            let recv_opt = func.child_by_field_name("value");
            let method_name = text(field, self.source);
            let recv_val_opt = recv_opt.and_then(|recv| {
                let shadows = self.current_shadows();
                let val = value_depth(recv, self.source, 0, &shadows);
                (!matches!(val, ValueExpr::Unknown)).then_some(val)
            });
            if push_builtin_closure_projections(
                method_name,
                parent,
                arg_node,
                param_count,
                recv_val_opt.as_ref(),
                &mut inferred,
            ) {
                return inferred;
            }
            if let Some(recv_val) = recv_val_opt {
                let pos = call.start_position();
                let call_expr = ValueExpr::Call {
                    callee: method_name.to_owned(),
                    site: Some(CallSiteEvidence {
                        position: SourcePosition {
                            line: pos.row + 1,
                            column: pos.column,
                        },
                        receiver: Some(Box::new(recv_val)),
                        arguments: Vec::new(),
                    }),
                };
                for param_idx in 0..param_count {
                    inferred.push(Some(ValueExpr::CallbackParam {
                        callee: Box::new(call_expr.clone()),
                        arg_index: arg_idx,
                        param_index: param_idx,
                    }));
                }
            }
        } else if let Some(callee) = callee_name(func, self.source) {
            let call_expr = ValueExpr::Call {
                callee: callee.into_owned(),
                site: None,
            };
            for param_idx in 0..param_count {
                inferred.push(Some(ValueExpr::CallbackParam {
                    callee: Box::new(call_expr.clone()),
                    arg_index: arg_idx,
                    param_index: param_idx,
                }));
            }
        }
        inferred
    }

    fn handle_let_or_assignment(&mut self, current: Node<'tree>) {
        let is_conditional = self.core.scope_state().is_conditional();
        let declaration = current.kind() == "let_declaration";
        let lexical_end = declaration
            .then(|| find_enclosing_block_end(current, self.body))
            .flatten();
        let Some(pattern) = current
            .child_by_field_name("pattern")
            .or_else(|| current.child_by_field_name("left"))
        else {
            return;
        };
        if !declaration
            && !matches!(
                pattern.kind(),
                "identifier" | "tuple_pattern" | "mut_pattern"
            )
        {
            return;
        }
        let pos = current.end_position();
        let bind_pos = SourcePosition {
            line: pos.row + 1,
            column: pos.column,
        };
        if declaration && pattern.kind() == "tuple_pattern" {
            self.handle_let_tuple_pattern(current, pattern, bind_pos, lexical_end, is_conditional);
            return;
        }
        let val_expr = if declaration {
            self.let_declaration_value(current, pattern)
        } else {
            self.assignment_value(current)
        };
        self.bind_rust_pattern(
            pattern,
            val_expr,
            PatternBindOptions {
                position: bind_pos,
                body_end: lexical_end,
                conditional: is_conditional,
                skip_uppercase_ident: false,
                wrap_unknown: true,
            },
        );
    }

    fn let_declaration_value(&mut self, current: Node<'tree>, pattern: Node<'_>) -> ValueExpr {
        let Some(val_node) = current.child_by_field_name("value") else {
            return ValueExpr::Unknown;
        };
        if matches!(strip_pattern_wrappers(pattern).kind(), "identifier") {
            let complete_type = current.child_by_field_name("type").and_then(|ty| {
                let names = self
                    .generic_names
                    .get_or_insert_with(|| generic_names(self.root, self.source));
                let expr = type_expr_inner(ty, self.source, names, 0);
                (!type_expr_has_unknown(&expr)).then_some(ValueExpr::Annotated { type_expr: expr })
            });
            if let Some(expr) = complete_type {
                return expr;
            }
        }
        let shadows = self.current_shadows();
        value_depth(val_node, self.source, 0, &shadows)
    }

    fn assignment_value(&self, current: Node<'tree>) -> ValueExpr {
        let Some(val) = current
            .child_by_field_name("right")
            .or_else(|| current.child_by_field_name("value"))
        else {
            return ValueExpr::Unknown;
        };
        let shadows = self.current_shadows();
        let expr = value_depth(val, self.source, 0, &shadows);
        if matches!(
            expr,
            ValueExpr::Project { .. }
                | ValueExpr::RustField { .. }
                | ValueExpr::RustProject { .. }
                | ValueExpr::Alias { .. }
        ) || matches!(
            &expr,
            ValueExpr::Call { callee, .. }
                if matches!(callee.as_str(), "Some" | "Ok" | "Err" | "None")
        ) {
            expr
        } else {
            ValueExpr::Unknown
        }
    }

    fn handle_let_condition(&mut self, current: Node<'tree>) {
        let (Some(pattern), Some(val_node)) = (
            current.child_by_field_name("pattern"),
            current.child_by_field_name("value"),
        ) else {
            return;
        };
        let body_end = find_let_condition_body_end(current);
        let is_conditional = body_end.is_none() || self.core.scope_state().is_conditional();
        let pos = current.end_position();
        let bind_pos = SourcePosition {
            line: pos.row + 1,
            column: pos.column,
        };
        let shadows = self.current_shadows();
        let cond_opts = PatternBindOptions {
            position: bind_pos,
            body_end,
            conditional: is_conditional,
            skip_uppercase_ident: true,
            wrap_unknown: body_end.is_some(),
        };
        if pattern.kind() == "tuple_pattern" && val_node.kind() == "tuple_expression" {
            let mut p_cursor = pattern.walk();
            let mut v_cursor = val_node.walk();
            let pat_els: Vec<_> = pattern.named_children(&mut p_cursor).collect();
            let val_els: Vec<_> = val_node.named_children(&mut v_cursor).collect();
            for (idx, pat_el) in pat_els.into_iter().enumerate() {
                let slot_val = val_els.get(idx).map_or(ValueExpr::Unknown, |v| {
                    value_depth(*v, self.source, 0, &shadows)
                });
                self.bind_rust_pattern(pat_el, slot_val, cond_opts);
            }
            return;
        }
        let base_val = value_depth(val_node, self.source, 0, &shadows);
        self.bind_rust_pattern(pattern, base_val, cond_opts);
    }

    fn handle_match_arm(&mut self, current: Node<'tree>) {
        let scrutinee = current
            .parent()
            .and_then(|block| block.parent())
            .filter(|m| m.kind() == "match_expression")
            .and_then(|m| m.child_by_field_name("value"));
        let mut pattern_opt = current.child_by_field_name("pattern");
        if let Some(pat) = pattern_opt.filter(|p| p.kind() == "match_pattern") {
            pattern_opt = pat.named_child(0);
        }
        let (Some(pat), Some(val_node)) = (pattern_opt, scrutinee) else {
            return;
        };
        let end = current.end_position();
        let body_end = SourcePosition {
            line: end.row + 1,
            column: end.column,
        };
        let pos = pat.end_position();
        let bind_pos = SourcePosition {
            line: pos.row + 1,
            column: pos.column,
        };
        let shadows = self.current_shadows();
        let base_val = value_depth(val_node, self.source, 0, &shadows);
        self.bind_rust_pattern(
            pat,
            base_val,
            PatternBindOptions {
                position: bind_pos,
                body_end: Some(body_end),
                conditional: true,
                skip_uppercase_ident: true,
                wrap_unknown: true,
            },
        );
    }

    pub(crate) fn exit(&mut self, node: Node<'tree>) {
        // Only an active scope counted a closure or pushed block shadows on entry.
        if self.core.scope_state().current_or_default().is_active() {
            match node.kind() {
                "closure_expression" => {
                    self.closure_depth = self.closure_depth.saturating_sub(1);
                }
                "block" if self.block_shadows.len() > 1 => {
                    self.block_shadows.pop();
                }
                _ => {}
            }
        }
        self.core.scope_state_mut().pop();
    }

    pub(crate) fn finish(self) -> ValueFlowFacts {
        self.core.finish()
    }
}

impl<'tree> SyntaxCollector<'tree> for RustValueFlowCollector<'_, 'tree> {
    type Output = ValueFlowFacts;
    fn enter(&mut self, node: Node<'tree>) {
        RustValueFlowCollector::enter(self, node, node.kind());
    }
    fn exit(&mut self, node: Node<'tree>) {
        RustValueFlowCollector::exit(self, node);
    }
    fn finish(self) -> ValueFlowFacts {
        RustValueFlowCollector::finish(self)
    }
}

impl<'source, 'tree> ScopeVisitor<'source, 'tree> for RustValueFlowCollector<'source, 'tree> {
    fn enter(&mut self, node: Node<'tree>) {
        RustValueFlowCollector::enter(self, node, node.kind());
    }

    fn enter_with_kind(&mut self, node: Node<'tree>, kind: &str) {
        RustValueFlowCollector::enter(self, node, kind);
    }

    fn exit(&mut self, node: Node<'tree>) {
        RustValueFlowCollector::exit(self, node);
    }

    /// An inactive boundary (nested `fn`/`impl`/`trait`/`mod`) keeps its whole subtree inactive;
    /// closures stay active and feed the enclosing frame.
    fn wants_suspended(&self) -> bool {
        self.core.scope_state().current_or_default().is_active()
    }

    fn enter_suspended(&mut self, node: Node<'tree>) {
        RustValueFlowCollector::enter(self, node, node.kind());
    }

    fn exit_suspended(&mut self, node: Node<'tree>) {
        RustValueFlowCollector::exit(self, node);
    }

    fn finish(
        self: Box<Self>,
        _collect_module_aliases: bool,
    ) -> (ValueFlowFacts, Option<HashSet<String>>) {
        ((*self).finish(), None)
    }
}

pub(in super::super) fn extract_rust_value_flow(node: Node<'_>, source: &str) -> ValueFlowFacts {
    collect(node, RustValueFlowCollector::new(node, source))
}

fn collect_enclosing_thread_locals(
    node: Node<'_>,
    file_facts: &FileMacroFacts,
    core: &mut ValueFlowCollectorCore,
) {
    for (scope, name, _pos, ty_expr) in &file_facts.thread_locals {
        if encloses(scope, node) {
            core.push_binding(
                name.clone(),
                SourcePosition { line: 1, column: 0 },
                ValueExpr::Annotated {
                    type_expr: TypeExpr::Applied {
                        base: "std::thread::LocalKey".to_owned(),
                        args: vec![ty_expr.clone()],
                    },
                },
                false,
            );
        }
    }
}

fn find_enclosing_block_end(current: Node<'_>, body: Option<Node<'_>>) -> Option<SourcePosition> {
    let mut parent = current.parent();
    while let Some(node) = parent {
        if node.kind() == "block" {
            if Some(node) != body {
                let position = node.end_position();
                return Some(SourcePosition {
                    line: position.row + 1,
                    column: position.column,
                });
            }
            return None;
        }
        parent = node.parent();
    }
    None
}

fn find_let_condition_body_end(current: Node<'_>) -> Option<SourcePosition> {
    let mut p = current.parent();
    while let Some(parent) = p {
        if parent.kind() == "if_expression" || parent.kind() == "while_expression" {
            let block = if parent.kind() == "if_expression" {
                parent.child_by_field_name("consequence")
            } else {
                parent.child_by_field_name("body")
            }?;
            let pos = block.end_position();
            return Some(SourcePosition {
                line: pos.row + 1,
                column: pos.column,
            });
        }
        if parent.kind() == "block" || parent.kind() == "function_item" {
            return None;
        }
        p = parent.parent();
    }
    None
}
