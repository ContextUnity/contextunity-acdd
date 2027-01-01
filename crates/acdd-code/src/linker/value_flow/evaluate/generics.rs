//! Result types of generic callables, bound from the identity of their arguments.

use super::super::lookup::IndexAccess;
use super::super::types::{
    same_target, symbol_type, ReadTrace, SemanticResolver, SymbolRole, TypeTarget,
};
use crate::models::Node;
use crate::semantic::types::primitives::TypeMarker;
use crate::semantic::types::{
    model::{CallSiteEvidence, StaticArgument, ValueExpr},
    primitives::SourcePosition,
};

impl<'a> dyn IndexAccess<'a> + 'a {
    /// `None` unless `callee` returns its own type variable; then the one type every argument
    /// that mentions it agrees on, and `Unknown` when any of them is unbound or differs.
    pub(super) fn evaluate_generic_call(
        &self,
        owner: &'a Node,
        callee: &str,
        site: &CallSiteEvidence,
        at: SourcePosition,
        (resolver, trace): (&impl SemanticResolver<'a>, Option<&ReadTrace<'a, '_>>),
        evaluate: &dyn Fn(&ValueExpr) -> TypeTarget<'a>,
    ) -> Option<TypeTarget<'a>> {
        let callable = self.callable_expression_tracked(owner, callee, at, resolver, trace)?;
        let signature = resolver.callable_signature(callable)?;
        signature
            .return_type
            .as_ref()?
            .marked(TypeMarker::Variable)?;
        let mut bound: Option<TypeTarget<'a>> = None;
        for (index, parameter) in signature.params.iter().enumerate() {
            let declared = &parameter.type_expr;
            let class_argument = declared.marked(TypeMarker::ClassOfVariable).is_some();
            if !class_argument && declared.marked(TypeMarker::Variable).is_none() {
                continue;
            }
            // A nameless mention is one that no argument can prove.
            let value_argument = declared.marked_name(TypeMarker::Variable).is_some();
            let target = match site.arguments.get(index) {
                Some(StaticArgument::Value { value }) if value_argument => evaluate(value),
                Some(StaticArgument::Value { value }) if class_argument => match value.as_ref() {
                    // A local of the same name hides the class it would otherwise name.
                    ValueExpr::Alias { name } if self.lookup(owner, name, at, trace).is_none() => {
                        symbol_type(resolver.resolve_symbol(owner, name, at, SymbolRole::Type))
                    }
                    _ => TypeTarget::Unknown,
                },
                _ => TypeTarget::Unknown,
            };
            if matches!(target, TypeTarget::Unknown | TypeTarget::Ambiguous)
                || bound
                    .as_ref()
                    .is_some_and(|previous| !same_target(previous, &target))
            {
                return Some(TypeTarget::Unknown);
            }
            bound = Some(target);
        }
        Some(bound.unwrap_or(TypeTarget::Unknown))
    }
}
