//! The Rust language linker type and its value-flow hooks.

use super::typing;
use crate::languages::profile::value_flow::ValueFlowLinker;
use crate::models::Node;

pub(crate) struct RustLinker;
pub(crate) static RUST_LINKER: RustLinker = RustLinker;

impl ValueFlowLinker for RustLinker {
    fn incomplete_receiver(&self, receiver: &crate::linker::value_flow::TypeTarget<'_>) -> bool {
        matches!(receiver, crate::linker::value_flow::TypeTarget::RustReference { target, .. } if matches!(target.as_ref(), crate::linker::value_flow::TypeTarget::Unknown))
    }
    fn callback_receiver<'a>(
        &self,
        receiver: &crate::linker::value_flow::TypeTarget<'a>,
        method: &str,
        arg_index: usize,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        crate::linker::rust::value_flow::callback_receiver(receiver, method, arg_index)
    }
    fn special_index_projection<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
        index: &str,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        use crate::linker::value_flow::TypeTarget;
        match target {
            TypeTarget::RustTuple(items) => Some(
                index
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| items.get(index))
                    .cloned()
                    .unwrap_or(TypeTarget::Unknown),
            ),
            TypeTarget::RustCollection { item }
            | TypeTarget::RustSlice { item }
            | TypeTarget::RustTypedContainer { item, .. } => Some((**item).clone()),
            _ => None,
        }
    }
    fn special_field_projection<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
        owner: &'a Node,
        at: crate::semantic::types::primitives::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        use crate::linker::value_flow::{Symbol, TypeTarget};
        match target {
            TypeTarget::RustTuple(_) => self.special_index_projection(target, member),
            TypeTarget::RustReference { .. } | TypeTarget::RustDeref { .. } => {
                Some(match resolver.resolve_member(target, member, owner, at) {
                    Symbol::Type(target) => target,
                    Symbol::Callable(node) => TypeTarget::Callable(node),
                    Symbol::Ambiguous => TypeTarget::Ambiguous,
                    _ => TypeTarget::Unknown,
                })
            }
            _ => None,
        }
    }
    fn evaluate_language_value<'a>(
        &self,
        eval: &crate::languages::profile::value_flow::CallEvalContext<'_, 'a, '_>,
        value: &crate::semantic::types::model::ValueExpr,
        limits: crate::linker::value_flow::SemanticLimits,
        evaluate: &dyn Fn(
            &crate::semantic::types::model::ValueExpr,
        ) -> crate::linker::value_flow::TypeTarget<'a>,
        payload: &dyn Fn(
            &crate::semantic::types::model::ValueExpr,
        ) -> crate::linker::value_flow::TypeTarget<'a>,
        join: &dyn Fn(
            Vec<crate::linker::value_flow::TypeTarget<'a>>,
        ) -> crate::linker::value_flow::TypeTarget<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        crate::linker::rust::value_flow::evaluate_language_value(
            self, eval, value, limits, evaluate, payload, join,
        )
    }
    fn join_language_targets<'a>(
        &self,
        targets: &[crate::linker::value_flow::TypeTarget<'a>],
        join: &dyn Fn(
            Vec<crate::linker::value_flow::TypeTarget<'a>>,
        ) -> crate::linker::value_flow::TypeTarget<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        crate::linker::rust::value_flow::join_targets(targets, join)
    }
    fn external_field_projection(&self) -> bool {
        true
    }
    fn reaching_payload_wrapper(&self, target: &crate::linker::value_flow::TypeTarget<'_>) -> bool {
        use crate::linker::value_flow::TypeTarget;
        matches!(target, TypeTarget::RustWrapper { .. })
            || matches!(target, TypeTarget::Builtin(name) if matches!(name.as_str(), "Option" | "Result"))
    }
    fn structural_operation_admitted<'a>(
        &self,
        owner: &'a Node,
        operation: crate::semantic::types::model::RustProjection,
        at: crate::semantic::types::primitives::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> bool {
        operation != crate::semantic::types::model::RustProjection::IdentitySome
            || resolver.unshadowed_global(owner, "Some", at)
    }
    fn member_call_result<'a>(
        &self,
        receiver: &crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
        owner: &'a Node,
        at: crate::semantic::types::primitives::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        typing::member_call_result(self, receiver, member, owner, at, resolver)
    }
    fn project_fields<'a>(
        &self,
        fields: &mut hashbrown::HashMap<
            &'a str,
            hashbrown::HashMap<String, crate::linker::value_flow::TypeTarget<'a>>,
        >,
        owners: &[&'a Node],
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) {
        crate::linker::rust::value_flow::project_deref_fields(fields, owners, resolver);
    }
    fn project_reference<'a>(
        &self,
        target: crate::linker::value_flow::TypeTarget<'a>,
        mutable: bool,
    ) -> crate::linker::value_flow::TypeTarget<'a> {
        crate::linker::value_flow::TypeTarget::RustReference {
            mutable,
            target: Box::new(target),
        }
    }
    fn project_tuple<'a>(
        &self,
        items: Vec<crate::linker::value_flow::TypeTarget<'a>>,
    ) -> crate::linker::value_flow::TypeTarget<'a> {
        crate::linker::value_flow::TypeTarget::RustTuple(items)
    }
    fn generic_sequence_return(&self) -> bool {
        false
    }
    fn collection_item<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        use crate::linker::value_flow::TypeTarget;
        match target {
            TypeTarget::RustIterator { item }
            | TypeTarget::RustCollection { item }
            | TypeTarget::RustSlice { item }
            | TypeTarget::RustTypedContainer { item, .. } => Some((**item).clone()),
            TypeTarget::RustReference { target, .. } => self.collection_item(target),
            // A map yields its value by key.
            TypeTarget::RustDeref {
                wrapper: "HashMap" | "BTreeMap" | "IndexMap",
                target,
            } => match target.as_ref() {
                TypeTarget::RustTuple(pair) => pair.get(1).cloned(),
                _ => None,
            },
            _ => None,
        }
    }
    fn project_applied_return<'a>(
        &self,
        name: &str,
        first: &crate::linker::value_flow::TypeTarget<'a>,
        second: &mut dyn FnMut() -> Option<crate::linker::value_flow::TypeTarget<'a>>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        typing::project_applied_return(name, first, second)
    }
    fn structural_value<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
        operation: crate::semantic::types::model::RustProjection,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        crate::linker::rust::value_flow::project_structural(target, operation, resolver)
    }
    fn adapter_value<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        crate::linker::rust::value_flow::project(target, member, resolver)
    }
    fn declared_adapter_value<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
        owner: &'a Node,
        at: crate::semantic::types::primitives::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        crate::linker::rust::value_flow::declared_adapter_result(
            target, member, owner, at, resolver,
        )
    }
    fn deserialize_value<'a>(
        &self,
        owner: &'a Node,
        callee: &str,
        payload: &crate::semantic::types::primitives::TypeExpr,
        at: crate::semantic::types::primitives::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
        limits: crate::linker::value_flow::SemanticLimits,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        crate::linker::rust::value_flow::deserializer_result(
            owner, callee, payload, at, resolver, limits,
        )
    }
    fn is_value_adapter(&self, member: &str) -> bool {
        crate::linker::rust::value_flow::is_adapter(member)
    }
    fn value_payload<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        crate::linker::rust::value_flow::unwrap_payload(target)
    }

    fn callable_marker_evidence(
        &self,
        receiver: &crate::linker::value_flow::TypeTarget<'_>,
    ) -> Option<&'static str> {
        matches!(receiver, crate::linker::value_flow::TypeTarget::RustClosure)
            .then_some("invocation of a lexically proven Rust closure")
    }

    fn value_projection(
        &self,
        member: &str,
    ) -> Option<crate::languages::profile::value_flow::LanguageValueProjection> {
        use crate::languages::profile::value_flow::LanguageValueProjection as Projection;
        Some(match member {
            adapter if crate::linker::rust::value_flow::is_adapter(adapter) => Projection::Adapter,
            _ => return None,
        })
    }

    fn evaluate_call_fallback<'a>(
        &self,
        eval: &crate::languages::profile::value_flow::CallEvalContext<'_, 'a, '_>,
        callee: &str,
        _site: Option<&crate::semantic::types::model::CallSiteEvidence>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        crate::linker::rust::value_flow::constructor_result(
            eval.index,
            eval.owner,
            callee,
            eval.at,
            eval.resolver,
            eval.trace,
        )
    }

    fn local_receiver_class<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
    ) -> Option<&'a Node> {
        crate::linker::rust::value_flow::local_class(target)
    }

    fn unwrap_reference<'t, 'a>(
        &self,
        target: &'t crate::linker::value_flow::TypeTarget<'a>,
    ) -> &'t crate::linker::value_flow::TypeTarget<'a> {
        crate::linker::rust::value_flow::referent(target).0
    }
}
