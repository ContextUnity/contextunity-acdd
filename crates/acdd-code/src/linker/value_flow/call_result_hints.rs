//! Precomputed receiver types for constructor and call-result reference hints.

use super::lookup::ValueFlowIndex;
use super::types::{symbol_type, SemanticLimits, SemanticResolver, SymbolRole, TypeTarget};
use super::validation::valid_value;
use crate::languages::profile::ProfileLinker;
use crate::models::{Node, ReceiverHint, Reference};
use crate::semantic::types::{model::ValueExpr, primitives::SourcePosition};
use hashbrown::HashMap;
use rayon::prelude::*;

impl<'a> ValueFlowIndex<'a> {
    pub(super) fn compute_call_result_hints(
        &mut self,
        all: &'a dyn crate::FactsLookup,
        interner: &crate::models::interner::LinkerInterner<'a>,
        by_id: &HashMap<crate::models::interner::SymbolId, &'a Node>,
        resolver: &impl SemanticResolver<'a>,
        limits: SemanticLimits,
    ) {
        let hinted: Vec<(&'a Node, &'a Reference)> = all
            .values_facts()
            .flat_map(|facts| &facts.references)
            .filter(|reference| {
                matches!(
                    reference.receiver_hint,
                    Some(
                        ReceiverHint::ConstructorResult { .. }
                            | ReceiverHint::CallResult { .. }
                            | ReceiverHint::TypedCallResult { .. }
                    )
                )
            })
            .filter_map(|reference| {
                let owner = interner.lookup_node(by_id, reference.source.as_str())?;
                Some((owner, reference))
            })
            .collect();
        // Evaluation never reads `computed`, so hints resolve in any order and merge in file order.
        let index = &*self;
        let targets: Vec<_> = hinted
            .par_iter()
            .map(|&(owner, reference)| {
                index.evaluate_reference_hint(
                    owner,
                    reference,
                    reference.position(),
                    resolver,
                    limits,
                )
            })
            .collect();
        for ((owner, reference), target) in hinted.into_iter().zip(targets) {
            let Some(target) = target else {
                continue;
            };
            self.computed
                .entry((
                    owner.id.as_str(),
                    reference.position(),
                    reference.expression.as_str(),
                    reference.kind.as_str(),
                ))
                .and_modify(|existing| *existing = existing.merge(&target))
                .or_insert(target);
        }
    }

    fn evaluate_reference_hint(
        &self,
        owner: &'a Node,
        reference: &Reference,
        at: SourcePosition,
        resolver: &impl SemanticResolver<'a>,
        limits: SemanticLimits,
    ) -> Option<TypeTarget<'a>> {
        let target = match reference.receiver_hint.as_ref() {
            Some(ReceiverHint::TypedCallResult { value, .. }) => {
                if valid_value(value, limits, 0) {
                    self.evaluate(owner, value, at, resolver, None)
                } else {
                    TypeTarget::Unknown
                }
            }
            Some(ReceiverHint::ConstructorResult { callee, .. }) => {
                if callee.len() > limits.name_bytes {
                    TypeTarget::Unknown
                } else {
                    symbol_type(resolver.resolve_symbol(owner, callee, at, SymbolRole::Constructor))
                }
            }
            Some(ReceiverHint::CallResult { callee, .. }) => {
                self.evaluate_call_result_hint(owner, callee, at, resolver, limits)
            }
            _ => return None,
        };
        Some(target)
    }

    fn evaluate_call_result_hint(
        &self,
        owner: &'a Node,
        callee: &str,
        at: SourcePosition,
        resolver: &impl SemanticResolver<'a>,
        limits: SemanticLimits,
    ) -> TypeTarget<'a> {
        if callee.len() > limits.name_bytes || callee.matches('.').count() > limits.alias_depth {
            return TypeTarget::Unknown;
        }
        let eval = crate::languages::profile::value_flow::CallEvalContext {
            index: self,
            owner,
            at,
            resolver,
            trace: None,
        };
        if let Some(result) = crate::languages::by_id(owner.language.as_str())
            .and_then(|profile| profile.linker().indirect_call_result(&eval, callee))
        {
            return result;
        }
        let (callee_name, is_try) = match callee.strip_suffix('?') {
            Some(base) => (base, true),
            None => (callee, false),
        };
        let call_expr = ValueExpr::Call {
            callee: callee_name.to_owned(),
            site: None,
        };
        let expr = if is_try {
            ValueExpr::Project {
                value: Box::new(call_expr),
                member: "?".to_owned(),
            }
        } else {
            call_expr
        };
        self.evaluate(owner, &expr, at, resolver, None)
    }
}
