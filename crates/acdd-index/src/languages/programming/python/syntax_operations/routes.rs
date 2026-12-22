//! Python route extraction: call-to-file rules and the deferred route events of the incremental walk.

use super::super::{lexical::lexical_binding_owner, projections, template_loaders};
use super::visit::DeferredEvent;
use super::{default_table, receiver_registration};
use crate::ast::syntax::text;
use crate::languages::context::{
    execute_call_rules, CallRulesInput, CallRulesResolvers, LanguageContext,
};
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::routes;
use crate::languages::types::SyntaxContext;
use crate::models::Facts;
use std::collections::HashMap;

pub(in super::super) fn prepare_deferred<'tree>(
    profile: &dyn LanguageProfile,
    ctx: &SyntaxContext<'_, 'tree>,
    facts: &mut Facts,
    symbols: &HashMap<usize, String>,
    rules: &LanguageContext,
    rule_ir: &crate::languages::RuleIRHandle,
) -> Option<DeferredEvent<'tree>> {
    let kind = ctx.node.kind();
    if matches!(kind, "assignment" | "annotated_assignment") {
        default_table::record_model_factory(ctx);
        default_table::record_model_attribute(ctx, symbols, rules);
        default_table::extract_class_attribute(
            ctx.node, ctx.source, ctx.owner, ctx.offset, facts, rules,
        );
    }
    let frontiers = (facts.nodes.len(), facts.edges.len(), facts.references.len());
    let declaration = matches!(kind, "function_definition" | "class_definition")
        && routes::registration::declaration_candidate(
            ctx,
            ctx.syntax.expect("Python syntax spec"),
            rule_ir,
        );
    let registration_guards = std::cell::RefCell::new(Vec::new());
    if kind == "call" {
        // This admission precedes prefix proof in the existing extractor. Keep
        // its incremental Facts cursor at the original event, then stop before
        // the unavailable completed-summary proof or any emitted route facts.
        routes::registration::registration_with_context_filtered(
            ctx,
            facts,
            symbols,
            rule_ir,
            &routes::RouteContext::default(),
            |rule, facts| {
                if rule.registration_guard.as_deref().is_none_or(|guard| {
                    receiver_registration::is_receiver_registration(
                        ctx.node, ctx.source, symbols, facts, guard,
                    )
                }) {
                    registration_guards
                        .borrow_mut()
                        .push(rule.registration_guard.clone());
                }
                false
            },
        );
        call_to_file(ctx, facts, rules);
        routes::client_calls::client_call(ctx, facts, rules, "python");
    }
    profile.extract_routes(ctx, facts, symbols);
    let projection = projections::candidate(ctx, rules);
    let registration_guards = registration_guards.into_inner();
    ((kind == "class_definition" && ctx.node.child_by_field_name("superclasses").is_some())
        || declaration
        || !registration_guards.is_empty()
        || projection)
        .then(|| DeferredEvent {
            node: ctx.node,
            owner: ctx.owner.to_owned(),
            frontiers,
            reference_frontier: facts.references.len(),
            declaration,
            registration_guards,
            projection,
        })
}

pub(in super::super) fn finish_deferred(
    event: &DeferredEvent<'_>,
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    symbols: &HashMap<usize, String>,
    extraction: &crate::languages::RuleExtraction<'_>,
    projections: &mut HashMap<String, crate::semantic::types::model::ValueFlowFacts>,
) {
    let crate::languages::RuleExtraction {
        rules,
        rule_ir,
        routes: lexical,
    } = *extraction;
    if ctx.node.kind() == "class_definition" {
        default_table::extract_default_table(ctx, facts, rules, lexical);
    }
    if event.declaration {
        routes::registration::declaration_with_context(
            ctx,
            ctx.syntax.expect("Python syntax spec"),
            facts,
            rule_ir,
            lexical,
        );
    }
    if !event.registration_guards.is_empty() {
        routes::registration::registration_with_context_filtered(
            ctx,
            facts,
            symbols,
            rule_ir,
            lexical,
            |rule, _| event.registration_guards.contains(&rule.registration_guard),
        );
    }
    if event.projection {
        projections::extract_with_frontier(
            ctx,
            facts,
            rules,
            lexical,
            symbols,
            event.reference_frontier,
            projections,
        );
    }
}

pub(in super::super) fn call_to_file(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    rules: &LanguageContext,
) {
    let indices = rules
        .prepared_projections("python")
        .map_or(&[][..], |prepared| prepared.call_to_file.as_slice());
    if indices.is_empty() {
        return;
    }
    let Some(callee) = ctx
        .node
        .child_by_field_name("function")
        .filter(|node| node.kind() == "identifier")
    else {
        return;
    };
    let alias = text(callee, ctx.source);
    execute_call_rules(
        CallRulesInput {
            ctx,
            rules,
            indices,
            language: "python",
            alias,
        },
        &CallRulesResolvers {
            candidate: &|module| projections::imported_module_candidate(alias, module),
            argument_value: &|index| {
                let arguments = ctx.node.child_by_field_name("arguments")?;
                let mut cursor = arguments.walk();
                let mut positional_index = 0;
                let mut target = None;
                let mut keyword_seen = false;
                for argument in arguments.named_children(&mut cursor) {
                    match argument.kind() {
                        "comment" => continue,
                        "keyword_argument" => keyword_seen = true,
                        "list_splat" | "dictionary_splat" => return None,
                        _ => {
                            if keyword_seen {
                                return None;
                            }
                            if positional_index == index {
                                target = Some(argument);
                            }
                            positional_index += 1;
                        }
                    }
                }
                target.and_then(|node| template_loaders::literal(node, ctx.source))
            },
            imported: &|module, export| {
                let Some(scope) = lexical_binding_owner(ctx.node, ctx.source, alias) else {
                    return false;
                };
                let root = match scope.kind() {
                    "module" => scope,
                    "function_definition" => {
                        let Some(body) = scope.child_by_field_name("body") else {
                            return false;
                        };
                        body
                    }
                    _ => return false,
                };
                template_loaders::imported(
                    root,
                    ctx.source,
                    alias,
                    module,
                    export,
                    ctx.node.start_byte(),
                )
            },
        },
        facts,
    );
}
