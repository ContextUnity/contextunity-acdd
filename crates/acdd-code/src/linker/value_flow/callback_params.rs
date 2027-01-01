//! Types of callback parameters, proven by the callee's signature or by the receiver it is
//! registered on.

use super::evaluate::third_party_origin;
use super::lookup::{resolve_type, IndexAccess};
use super::types::{node_position, SemanticResolver, TypeTarget};
use crate::linker::profile::ProfileLinker;
use crate::models::Node;
use crate::semantic::types::primitives::SourcePosition;

impl<'a> dyn IndexAccess<'a> + 'a {
    /// The scope that evaluates the call a callback is passed to. When `owner` is the callback
    /// itself, its enclosing scope reads the callee, before any later rebinding could be captured.
    pub(super) fn callback_call_scope(&self, owner: &'a Node, at: SourcePosition) -> &'a Node {
        let enclosing = (at == node_position(owner))
            .then(|| self.scope(owner.id.as_str())?.parents.first())
            .flatten()
            .and_then(|id| self.base().local_types.get(id));
        match enclosing {
            Some(TypeTarget::Local(scope)) => scope,
            _ => owner,
        }
    }

    pub(super) fn callback_param_from_signature(
        &self,
        callable: &'a Node,
        arg_index: usize,
        param_index: usize,
        resolver: &impl SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        let sig = resolver.callable_signature(callable)?;
        let param = sig.params.get(arg_index)?;
        let callback_ty = param.callback_params.get(param_index)?;
        let resolved = resolve_type(
            callable,
            callback_ty,
            node_position(callable),
            resolver,
            self.base().limits,
        );
        (!matches!(resolved, TypeTarget::Unknown)).then_some(resolved)
    }

    pub(super) fn callback_param_from_receiver(
        owner: &Node,
        receiver: &TypeTarget<'a>,
        method: &str,
        arg_index: usize,
        param_index: usize,
    ) -> TypeTarget<'a> {
        let external = || third_party_origin(owner, receiver).unwrap_or(TypeTarget::Unknown);
        // Only the first parameter has language or collection semantics.
        if param_index != 0 {
            return external();
        }
        if let Some(result) = crate::languages::by_id(owner.language.as_str()).and_then(|profile| {
            profile
                .linker()
                .callback_receiver(receiver, method, arg_index)
        }) {
            return result;
        }
        match receiver {
            TypeTarget::Collection { item, .. }
                if arg_index == 0 && collection_callback(owner, method) =>
            {
                (**item).clone()
            }
            _ => external(),
        }
    }
}

/// Whether `method` takes an element callback on a collection of the `owner`'s language.
fn collection_callback(owner: &Node, method: &str) -> bool {
    crate::languages::by_id(owner.language.as_str())
        .is_some_and(|profile| profile.collection_callbacks().contains(&method))
}
