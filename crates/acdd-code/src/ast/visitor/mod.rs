use super::places::PlaceScopes;
use super::syntax::ScopeBindings;
use super::walk::walk_in_order_with_ancestors;
use crate::languages::{
    profile::language_profile::ProfileFlags,
    routes,
    types::{KindFlag, SyntaxContext},
};
use crate::models::{details::NodeDetailKey, Diagnostic, Facts};
use std::collections::HashMap;
use tree_sitter::Node as Syntax;

mod declaration;
pub(crate) mod error_handling;
pub(crate) mod integrity_facts;
pub(crate) mod value_position;
use declaration::{classify_declaration_kind, emit_node_references};
pub(super) mod model;
mod publication;
use model::{ScopeFrame, ScopeTraversal, SinglePassExtractor, VisitedNode};
use publication::{ScopePublication, VisitContext, VisitState};

impl<'src> SinglePassExtractor<'src> {
    pub(super) fn visit(
        &mut self,
        node: Syntax<'_>,
        scopes: &mut Vec<String>,
        owner: &str,
        facts: &mut Facts,
    ) -> ScopeBindings {
        let syntax = self
            .profile
            .syntax_grammar_spec_for_language(&node.language())
            .map(|spec| {
                spec.compile_cached(&node.language())
                    .expect("syntax spec validated before parsing")
            });
        let deferred_visit = self
            .profile
            .flags()
            .has(ProfileFlags::SUSPENDED_MODULE_SCOPE)
            && self.route_context.uses_main_walk();
        let mut summary_builder = deferred_visit.then(|| {
            routes::RouteContextBuilder::for_main_walk(
                node,
                self.source,
                self.language_context,
                syntax.clone(),
            )
        });
        let mut hook = crate::languages::profile::begin_visit(
            self.profile,
            node,
            self.source,
            syntax.as_deref(),
            self.language_context,
            &mut self.route_context,
            deferred_visit,
        );
        let prepared_root_bindings = self
            .file
            .take_root_bindings()
            .filter(|(root, _)| *root == node.id())
            .map(|(_, bindings)| bindings);
        let prepared_scope_bindings = if self
            .profile
            .flags()
            .has(ProfileFlags::SUSPENDED_MODULE_SCOPE)
        {
            self.route_context.take_python_bindings()
        } else {
            HashMap::new()
        };
        let context = VisitContext {
            root_id: node.id(),
            source: self.source,
            path: self.path,
            profile: self.profile,
            language: self.profile.id(),
            route_extraction_enabled: self.profile.route_extraction_enabled(),
            language_context: self.language_context,
            rule_ir: &self.rule_ir,
            route_context: &self.route_context,
            deferred_visit,
            syntax,
            file: &self.file,
            module: self.module,
            offset: self.offset,
        };
        let mut state = VisitState {
            symbols: &mut self.symbols,
            ids: &mut self.ids,
            flows: &mut self.flows,
            root_summary: None,
            prepared_root_bindings,
            prepared_scope_bindings,
            projections: HashMap::new(),
            section_marks: HashMap::new(),
            pending_inline: Vec::new(),
        };
        let mut scope_traversal = ScopeTraversal {
            frames: Vec::new(),
            scopes,
            hook: hook.as_deref_mut(),
            deferred_publications: Vec::new(),
        };
        let sc_spec = self
            .profile
            .syntax_grammar_spec()
            .and_then(|gs| gs.special_case.map(|spec| (gs, spec)));
        let sc_is_config = self.profile.flags().has(ProfileFlags::CONFIG_DATA);
        let mut terminal_literal_root: Option<usize> = None;
        walk_in_order_with_ancestors(node, false, &mut |node, ancestors, entering| {
            let node_kind = node.kind();
            if let Some((gs, spec)) = sc_spec {
                if let Some(syn) = context.syntax.as_deref() {
                    observe_special_case_literal(
                        &mut terminal_literal_root,
                        node,
                        entering,
                        (
                            syn,
                            spec,
                            gs.expression_wrappers,
                            context.source,
                            sc_is_config,
                        ),
                        facts,
                    );
                }
            }
            if let Some(hook) = scope_traversal.hook.as_deref_mut() {
                hook.on_visit(node, node_kind, ancestors, context.source, entering);
            }
            if let Some(builder) = &mut summary_builder {
                let prepared_bindings = builder.observe_with_kind(node, node_kind, entering);
                if !entering && prepared_bindings {
                    state
                        .prepared_scope_bindings
                        .extend(builder.take_bindings(node).map(|b| (node.id(), b)));
                }
            }
            scope_traversal.visit_event(
                &context,
                &mut state,
                VisitedNode {
                    node,
                    kind: node_kind,
                    ancestors,
                },
                owner,
                facts,
                entering,
            );
        });
        let mut deferred_publications: Vec<Option<ScopePublication<'_>>> = scope_traversal
            .deferred_publications
            .into_iter()
            .map(Some)
            .collect();
        if let Some(hook) = hook {
            let lexical = summary_builder.map(routes::RouteContextBuilder::finish);
            let symbols = std::mem::take(state.symbols);
            let mut projections = std::mem::take(&mut state.projections);
            let root_summary = state.root_summary.take();
            let finish_args = crate::languages::profile::language_profile::VisitHookFinishArgs {
                source: context.source,
                module: context.module,
                offset: context.offset,
                file: context.file,
                syntax: context.syntax.as_deref(),
                language_context: context.language_context,
                rule_ir: context.rule_ir,
                route_context: context.route_context,
                symbols: &symbols,
                _marker: std::marker::PhantomData,
            };
            let mut publish = |index: usize,
                               facts: &mut Facts,
                               projections: &mut HashMap<
                String,
                crate::semantic::types::model::ValueFlowFacts,
            >| {
                if let Some(publication) =
                    deferred_publications.get_mut(index).and_then(Option::take)
                {
                    state.projections = std::mem::take(projections);
                    publication.publish(&context, &mut state, facts);
                    *projections = std::mem::take(&mut state.projections);
                }
                state.root_summary.take()
            };
            state.root_summary = hook.finish(
                finish_args,
                lexical,
                root_summary,
                facts,
                &mut projections,
                &mut publish,
            );
            *state.symbols = symbols;
            state.projections = projections;
        }
        state.resolve_inline_callables(context.path, facts);
        self.profile
            .finalize_visit_projections(facts, state.flows.as_deref_mut(), context.file);
        populate_special_case_env_reads(self.profile, self.path, self.source, facts);
        state.root_summary.unwrap_or(ScopeBindings {
            all: Vec::new(),
            rebindings: Vec::new(),
        })
    }
}

impl<'a> ScopeTraversal<'_, 'a> {
    fn visit_exit_event(
        &mut self,
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        owner: &str,
        facts: &mut Facts,
    ) {
        let node = event.node;
        let is_export_exit = context.syntax.as_deref().is_some_and(|s| {
            s.classify(node.kind_id())
                .is_some_and(|k| k.is_scope() && !k.has_flag(KindFlag::ModuleScope))
        });
        if context
            .profile
            .flags()
            .has(ProfileFlags::SUSPENDED_MODULE_SCOPE)
            && self
                .frames
                .first()
                .is_some_and(|root| root.suspended_at == Some(node.id()))
            && is_export_exit
        {
            if let Some(root) = self.frames.first_mut() {
                root.observe_module_event(node, context.syntax.as_deref(), false);
            }
        }
        if context.route_extraction_enabled
            && context
                .syntax
                .as_deref()
                .is_none_or(|s| s.allows_route_candidate(node.kind_id()))
        {
            self.extract_exit_routes(context, state, event, owner, facts);
        }
        self.exit_traversal_frames(
            context
                .profile
                .flags()
                .has(ProfileFlags::SUSPENDED_MODULE_SCOPE),
            node,
        );
        if let Some(mut frame) = self.frames.pop_if(|frame| frame.root.id() == node.id()) {
            let named_scope = frame.name.is_some();
            if let Some(parent) = self.frames.last_mut() {
                frame.fold_into(parent);
            }
            if context.deferred_visit {
                if let Some(hook) = self.hook.as_deref_mut() {
                    let index = self.deferred_publications.len();
                    self.deferred_publications
                        .push(frame.prepare_publication(context, state));
                    hook.defer_publication(index);
                } else {
                    frame.publish(context, state, facts);
                }
            } else {
                frame.publish(context, state, facts);
            }
            if named_scope {
                self.scopes.pop();
            }
        } else if let Some(last) = self.frames.last_mut() {
            last.exit_metrics(node.id());
        }
    }

    fn extract_exit_routes(
        &mut self,
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        owner: &str,
        facts: &mut Facts,
    ) {
        let node_owner = self
            .frames
            .last()
            .map_or(owner, |frame| frame.owner.as_ref());
        let ctx = SyntaxContext::with_traversal(
            event.node,
            context.source,
            node_owner,
            context.offset,
            &context.file.state,
            event.kind,
            event.ancestors,
        )
        .with_syntax(context.syntax.as_deref());
        let extraction = crate::languages::RuleExtraction {
            rules: context.language_context,
            rule_ir: context.rule_ir,
            routes: context.route_context,
        };
        if let Some(hook) = self.hook.as_deref_mut() {
            if hook.on_exit_route(
                &ctx,
                facts,
                state.symbols,
                &extraction,
                context.deferred_visit,
            ) {
                return;
            }
        }
        state.with_route_sinks(|symbols, projections| {
            context.profile.extract_routes_with_typed_projections(
                &ctx,
                facts,
                symbols,
                &extraction,
                projections,
            )
        });
    }

    fn exit_traversal_frames(&mut self, tracks_suspended: bool, node: Syntax<'a>) {
        if tracks_suspended {
            let mut first_effective_frame = self.frames.len();
            for (index, frame) in self.frames.iter().enumerate().rev() {
                if frame
                    .suspended_at
                    .is_some_and(|suspended_at| suspended_at != node.id())
                {
                    break;
                }
                first_effective_frame = index;
            }
            for frame in self.frames.iter_mut().skip(first_effective_frame) {
                frame.exit(node);
            }
        } else {
            for frame in self.frames.iter_mut() {
                frame.exit(node);
            }
        }
    }

    fn enter_module_root_frame(
        &mut self,
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        owner: &str,
        facts: &mut Facts,
        is_boundary: bool,
    ) {
        let (node, node_kind) = (event.node, event.kind);
        let prepared_bindings = state.claim_scope_bindings(node.id(), true);
        let mut frame = ScopeFrame::new(
            node,
            std::sync::Arc::from(owner),
            None,
            state.prepared_root_bindings.is_none().then_some(node_kind),
            false,
            context,
            prepared_bindings,
        );
        frame.enter(node, node_kind, is_boundary);
        if let Some(module_index) = facts.nodes.iter().position(|n| n.id == owner) {
            let module = &mut facts.nodes_mut()[module_index];
            context.profile.init_module_details(
                node,
                context.source,
                context.offset,
                context.file,
                module,
            );
            module.set_detail(NodeDetailKey::EXPORTS, serde_json::Value::Null);
            frame.bind_module_node(module_index, module.reserve_scope_slots());
        }
        self.frames.push(frame);
    }

    fn visit_event(
        &mut self,
        context: &VisitContext<'a>,
        state: &mut VisitState<'_, '_>,
        event: VisitedNode<'a, '_>,
        owner: &str,
        facts: &mut Facts,
        entering: bool,
    ) {
        if !entering {
            self.visit_exit_event(context, state, event, owner, facts);
            return;
        }
        let (node, node_kind) = (event.node, event.kind);
        let is_boundary = context
            .syntax
            .as_deref()
            .is_some_and(|s| s.is_scope_boundary(node.kind_id()));
        let syntax_kind = context
            .syntax
            .as_ref()
            .and_then(|syntax| syntax.classify(node.kind_id()));
        for frame in self.frames.iter_mut() {
            if frame.suspended_at.is_some() {
                frame.enter_suspended(node);
            } else {
                frame.enter(node, node_kind, is_boundary);
            }
        }
        if context
            .profile
            .flags()
            .has(ProfileFlags::SUSPENDED_MODULE_SCOPE)
            && self
                .frames
                .first()
                .is_some_and(|root| root.suspended_at.is_none())
            && syntax_kind.is_some_and(|k| k.has_flag(KindFlag::ModuleExportEnter))
        {
            if let Some(root) = self.frames.first_mut() {
                root.observe_module_event(node, context.syntax.as_deref(), true);
            }
        }
        let module_root = node.id() == context.root_id;
        if module_root {
            self.enter_module_root_frame(context, state, event, owner, facts, is_boundary);
        }
        if node.is_error() || node.is_missing() {
            record_syntax_diagnostic(context, node, facts);
        }
        let kind = classify_declaration_kind(context, event, syntax_kind);
        if let Some(kind) = kind {
            self.enter_declaration_node(context, state, event, facts, kind, (owner, is_boundary));
        } else if !module_root {
            if let Some(last) = self.frames.last_mut() {
                last.enter_metrics(node, node_kind, context);
            }
        }
        let node_owner = self.frames.last().map(|frame| frame.owner.clone());
        let node_owner = node_owner.as_deref().unwrap_or(owner);
        let owner_receiver = self
            .frames
            .last()
            .and_then(|frame| frame.receiver_name.clone());
        let refs_start = facts.references.len();
        let places = PlaceScopes(&mut self.frames);
        emit_node_references(
            context,
            event,
            syntax_kind,
            (node_owner, owner_receiver.as_deref()),
            places,
            facts,
            state.pending_inline_mut(),
        );
        if let Some(frame) = self.frames.last() {
            frame.stamp_loop_context(node.id(), &mut facts.references[refs_start..]);
        }
    }
}

fn record_syntax_diagnostic<'a>(context: &VisitContext<'a>, node: Syntax<'a>, facts: &mut Facts) {
    if !context.profile.ignore_syntax_error(context.source, node) {
        let line = node.start_position().row + context.offset + 1;
        let end_line = (node.end_position().row + context.offset + 1).max(line);
        facts.push_error(Diagnostic {
            path: context.path.into(),
            line,
            end_line,
            message: format!(
                "syntax {} at column {}",
                node.kind(),
                node.start_position().column + 1
            ),
        });
    }
}

#[cfg(all(test, feature = "lang-python"))]
mod tree_cursor_walk_tests {
    use super::*;
    use crate::ast::walk::walk_in_order;

    fn reference_walk<'tree>(
        node: Syntax<'tree>,
        reversed: bool,
        events: &mut Vec<(String, usize, usize, bool)>,
    ) {
        events.push((
            node.kind().to_owned(),
            node.start_byte(),
            node.end_byte(),
            true,
        ));
        let mut children: Vec<_> = node.named_children(&mut node.walk()).collect();
        if reversed {
            children.reverse();
        }
        for child in children {
            reference_walk(child, reversed, events);
        }
        events.push((
            node.kind().to_owned(),
            node.start_byte(),
            node.end_byte(),
            false,
        ));
    }

    #[test]
    fn tree_cursor_walk_preserves_named_node_events_in_both_directions() {
        let source =
            "import os\nx = call(1, [2, 3])\ndef f(a):\n    if a:\n        return {'x': a}\n";
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&crate::languages::programming::python::language())
            .expect("Python grammar");
        let tree = parser.parse(source, None).expect("Python syntax tree");
        let root = tree.root_node();

        for reversed in [false, true] {
            let mut expected = Vec::new();
            reference_walk(root, reversed, &mut expected);
            let mut actual = Vec::new();
            walk_in_order(root, reversed, &mut |node, entering| {
                actual.push((
                    node.kind().to_owned(),
                    node.start_byte(),
                    node.end_byte(),
                    entering,
                ));
            });
            assert_eq!(actual, expected, "reversed={reversed}");
            let mut actual_with_ancestors = Vec::new();
            walk_in_order_with_ancestors(root, reversed, &mut |node, ancestors, entering| {
                assert_eq!(ancestors.last().copied(), node.parent());
                actual_with_ancestors.push((
                    node.kind().to_owned(),
                    node.start_byte(),
                    node.end_byte(),
                    entering,
                ));
            });
            assert_eq!(
                actual_with_ancestors, expected,
                "ancestors reversed={reversed}"
            );
        }
    }
}

/// Observes terminal string literals during `SinglePassExtractor::visit` without recursing into `Concat` children.
fn observe_special_case_literal(
    terminal_root: &mut Option<usize>,
    node: Syntax<'_>,
    entering: bool,
    (syn, spec, wrappers, src, is_config): (
        &crate::languages::types::CompiledSyntaxGrammar,
        &'static crate::languages::types::SpecialCaseSpec,
        &[&str],
        &str,
        bool,
    ),
    facts: &mut Facts,
) {
    if !entering {
        if *terminal_root == Some(node.id()) {
            *terminal_root = None;
        }
        return;
    }
    if terminal_root.is_some() {
        return;
    }
    if matches!(
        syn.string_role(node.kind_id()),
        Some(
            crate::languages::types::StringRole::Literal
                | crate::languages::types::StringRole::Concat
        )
    ) {
        if let Some(val) = super::string_literal::decode_string_literal(syn, node, src) {
            let line = node.start_position().row + 1;
            let is_decision = sc_is_decision(node, syn, spec, wrappers, src);
            let is_config_val = is_config && !sc_in_config_key(node, spec);
            facts
                .special_case
                .push_literal(line, val, is_decision, is_config_val);
        }
        *terminal_root = Some(node.id());
    }
}

/// Populates `syntax.special_case` env-read facts after `SinglePassExtractor::visit`.
fn populate_special_case_env_reads(
    profile: &dyn crate::languages::profile::language_profile::LanguageProfile,
    path: &str,
    src: &str,
    facts: &mut Facts,
) {
    let Some(gs) = profile.syntax_grammar_spec() else {
        return;
    };
    let Some(spec) = gs.special_case else { return };
    let Ok(syn) = gs.compile_cached(&profile.grammar(path)) else {
        return;
    };
    populate_env_reads(profile, spec, &syn, path, src, facts);
}

fn populate_env_reads(
    profile: &dyn crate::languages::profile::language_profile::LanguageProfile,
    spec: &'static crate::languages::types::SpecialCaseSpec,
    syn: &crate::languages::types::CompiledSyntaxGrammar,
    path: &str,
    src: &str,
    facts: &mut Facts,
) {
    if spec.env_read_patterns.is_empty()
        || !crate::ast::search::source_may_decode_literal(profile, src, spec.test_env_names)
    {
        return;
    }
    let mut matchers: Vec<crate::ast::search::PreparedAstMatcher> = spec
        .env_read_patterns
        .iter()
        .filter_map(|p| crate::ast::search::PreparedAstMatcher::new(profile.id(), p).ok()) // allow-discard: skip invalid env-read pattern
        .collect();
    let mut active: Vec<&mut crate::ast::search::PreparedAstMatcher> = matchers
        .iter_mut()
        .filter_map(|m| {
            let ok = m
                .required_anchors(path)
                .is_ok_and(|a| crate::ast::search::matchers_satisfy_anchors(profile, &a, src));
            ok.then_some(m)
        })
        .collect();
    if active.is_empty() {
        return;
    }
    let Ok(tree) = super::parse::parse_tree(profile, path, src) else {
        return; // allow-discard: unparseable source skips env-read scan
    };
    let pages = match crate::ast::search::search_matchers_in_tree(
        &mut active,
        &tree,
        src,
        path,
        crate::ast::search::SEARCH_MATCH_HORIZON,
        std::time::Instant::now() + acdd_core::contracts::limits::ast::SPECIAL_CASE_EVAL_TIMEOUT,
    ) {
        Ok(pages) => pages,
        Err(err) => {
            facts.special_case.mark_incomplete(format!(
                "incomplete special_case env-read evaluation for '{path}': {err}"
            ));
            return;
        }
    };
    for entry in pages {
        if !entry.page.complete || entry.page.work_limited {
            facts.special_case.mark_incomplete(format!(
                "incomplete special_case env-read evaluation for '{path}'"
            ));
            return;
        }
        for (sp, m) in entry.page.iter_matches() {
            let Some(node) = tree.root_node().descendant_for_byte_range(sp.start, sp.end) else {
                continue;
            };
            let key = m
                .get("captures")
                .and_then(|c| c.get("KEY"))
                .and_then(|v| v.as_str());
            if let Some(name) = sc_env_name(node, syn, spec, src, key) {
                facts
                    .special_case
                    .push_env_read(node.start_position().row + 1, name);
            }
        }
    }
}

fn sc_in_config_key(node: Syntax<'_>, spec: &crate::languages::types::SpecialCaseSpec) -> bool {
    let mut cur = node.parent();
    while let Some(p) = cur {
        if spec
            .config_key_fields
            .iter()
            .any(|(k, f)| *k == p.kind() && sc_in_field(p, node.id(), *f, false))
        {
            return true;
        }
        cur = p.parent();
    }
    false
}

fn sc_in_field(parent: Syntax<'_>, target: usize, field: Option<&str>, direct: bool) -> bool {
    let Some(name) = field else { return true };
    let mut c = parent.walk();
    let hit = parent.children_by_field_name(name, &mut c).any(|ch| {
        if direct {
            ch.id() == target
        } else {
            ch.id() == target || sc_has_desc(ch, target)
        }
    });
    hit
}

fn sc_has_desc(node: Syntax<'_>, target: usize) -> bool {
    if node.id() == target {
        return true;
    }
    let mut c = node.walk();
    let hit = node.children(&mut c).any(|ch| sc_has_desc(ch, target));
    hit
}

fn sc_is_decision(
    node: Syntax<'_>,
    syn: &crate::languages::types::CompiledSyntaxGrammar,
    spec: &crate::languages::types::SpecialCaseSpec,
    wrappers: &[&str],
    src: &str,
) -> bool {
    let mut cur = node;
    while let Some(p) = cur.parent() {
        let kind = p.kind();
        if let Some((_, field, op)) = spec.decision_contexts.iter().find(|(k, _, _)| *k == kind) {
            if !sc_in_field(p, cur.id(), *field, true) {
                return false;
            }
            return op.is_none_or(|o| {
                p.child_by_field_name(o)
                    .is_some_and(|n| spec.comparison_ops.contains(&super::syntax::text(n, src)))
            });
        }
        let bare = {
            let mut c = p.walk();
            p.children(&mut c)
                .filter(|ch| !ch.is_extra())
                .last()
                .is_some_and(|ch| ch.id() == cur.id())
        };
        if spec.value_wrappers.contains(&kind)
            || (!spec.tail_containers.is_empty() && wrappers.contains(&kind) && bare)
        {
            cur = p;
            continue;
        }
        let last_named =
            std::iter::successors(cur.next_named_sibling(), |n| n.next_named_sibling())
                .all(|n| n.is_extra());
        if spec.tail_containers.contains(&kind) && last_named {
            if p.parent().is_some_and(|gp| {
                syn.classify(gp.kind_id())
                    .is_some_and(|c| c.is_callable_scope())
            }) {
                return true;
            }
            cur = p;
            continue;
        }
        return false;
    }
    false
}

fn sc_find_exact<'t>(node: Syntax<'t>, src: &str, want: &str) -> Option<Syntax<'t>> {
    if super::syntax::text(node, src) == want {
        return Some(node);
    }
    let mut c = node.walk();
    let found = node
        .children(&mut c)
        .find_map(|ch| sc_find_exact(ch, src, want));
    found
}

fn sc_env_name(
    node: Syntax<'_>,
    syn: &crate::languages::types::CompiledSyntaxGrammar,
    spec: &crate::languages::types::SpecialCaseSpec,
    src: &str,
    key: Option<&str>,
) -> Option<String> {
    let Some(raw) = key else {
        let tail = crate::languages::types::last_any(super::syntax::text(node, src));
        return spec.test_env_names.contains(&tail).then(|| tail.to_owned());
    };
    let kn = sc_find_exact(node, src, raw)?;
    if matches!(
        syn.string_role(kn.kind_id()),
        Some(
            crate::languages::types::StringRole::Literal
                | crate::languages::types::StringRole::Concat
        )
    ) {
        return super::string_literal::decode_string_literal(syn, kn, src)
            .filter(|v| spec.test_env_names.contains(&v.as_str()));
    }
    (kn.child_count() == 0)
        .then(|| super::syntax::text(kn, src))
        .filter(|t| spec.test_env_names.contains(t))
        .map(str::to_owned)
}
