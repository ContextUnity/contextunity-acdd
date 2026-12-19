//! Value-flow linker hooks and the evaluation state they receive.

use crate::linker::value_flow::types::{ReadTrace, SemanticResolver, TypeTarget, ValueFlowLookup};
use crate::models::Node;
use hashbrown::HashMap;

/// Owns language-specific import, receiver, and incremental-linking rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LanguageValueProjection {
    GenericCall,
    Array,
    Tuple,
    BranchJoin,
    Reference { mutable: bool },
    Field(String),
    Adapter,
}

/// Shared evaluation state passed to [`ValueFlowLinker`] hooks.
pub(crate) struct CallEvalContext<'c, 'a, 't> {
    /// Read-only view into scopes, fields, and returns computed so far.
    pub index: &'c (dyn ValueFlowLookup<'a> + 'a),
    /// Enclosing declaration whose body contains the expression.
    pub owner: &'a Node,
    /// Source coordinates of the call or projection site.
    pub at: crate::semantic::types::primitives::SourcePosition,
    /// Shared symbol and configured-rule resolver.
    pub resolver: &'c dyn SemanticResolver<'a>,
    /// Dependency epoch recorder for memoized fixed-point re-evaluation.
    pub trace: Option<&'c ReadTrace<'a, 't>>,
}

/// Language hooks for value-flow evaluation, projection, and callable-result inference.
pub(crate) trait ValueFlowLinker: Send + Sync {
    fn structural_operation_admitted<'a>(
        &self,
        _owner: &'a Node,
        _operation: crate::semantic::types::model::RustProjection,
        _at: crate::semantic::types::primitives::SourcePosition,
        _resolver: &dyn SemanticResolver<'a>,
    ) -> bool {
        false
    }
    fn external_field_projection(&self) -> bool {
        false
    }
    fn builtin_field_projection(&self, _owner: &Node) -> bool {
        false
    }
    fn payload_uses_async_return(&self) -> bool {
        false
    }
    fn reaching_payload_wrapper(&self, target: &TypeTarget<'_>) -> bool {
        matches!(target, TypeTarget::Promise(_))
    }
    fn join_language_targets<'a>(
        &self,
        _targets: &[TypeTarget<'a>],
        _join: &dyn Fn(Vec<TypeTarget<'a>>) -> TypeTarget<'a>,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn evaluate_language_value<'a>(
        &self,
        _eval: &CallEvalContext<'_, 'a, '_>,
        _value: &crate::semantic::types::model::ValueExpr,
        _limits: crate::linker::value_flow::SemanticLimits,
        _evaluate: &dyn Fn(&crate::semantic::types::model::ValueExpr) -> TypeTarget<'a>,
        _payload: &dyn Fn(&crate::semantic::types::model::ValueExpr) -> TypeTarget<'a>,
        _join: &dyn Fn(Vec<TypeTarget<'a>>) -> TypeTarget<'a>,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn special_index_projection<'a>(
        &self,
        _target: &TypeTarget<'a>,
        _index: &str,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn special_field_projection<'a>(
        &self,
        _target: &TypeTarget<'a>,
        _member: &str,
        _owner: &'a Node,
        _at: crate::semantic::types::primitives::SourcePosition,
        _resolver: &dyn SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn callback_receiver<'a>(
        &self,
        _receiver: &TypeTarget<'a>,
        _method: &str,
        _arg_index: usize,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn incomplete_receiver(&self, _receiver: &TypeTarget<'_>) -> bool {
        false
    }
    fn special_member_call<'a>(
        &self,
        _eval: &CallEvalContext<'_, 'a, '_>,
        _receiver: &crate::semantic::types::model::ValueExpr,
        _member: &str,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn accept_member_return(&self, _member: &str, _result: &TypeTarget<'_>) -> bool {
        true
    }
    fn member_call_result<'a>(
        &self,
        receiver: &TypeTarget<'a>,
        member: &str,
        owner: &'a Node,
        at: crate::semantic::types::primitives::SourcePosition,
        resolver: &dyn SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        resolver.resolve_member_result(receiver, member, owner, at)
    }
    fn indirect_call_result<'a>(
        &self,
        _eval: &CallEvalContext<'_, 'a, '_>,
        _callee: &str,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn collection_return(&self, _target: &crate::linker::value_flow::TypeTarget<'_>) -> bool {
        false
    }
    fn project_fields<'a>(
        &self,
        _fields: &mut HashMap<&'a str, HashMap<String, crate::linker::value_flow::TypeTarget<'a>>>,
        _owners: &[&'a Node],
        _resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) {
    }
    fn project_reference<'a>(&self, target: TypeTarget<'a>, _mutable: bool) -> TypeTarget<'a> {
        target
    }
    fn project_tuple<'a>(&self, items: Vec<TypeTarget<'a>>) -> TypeTarget<'a> {
        TypeTarget::Tuple(items)
    }
    fn project_applied_return<'a>(
        &self,
        _name: &str,
        _first: &TypeTarget<'a>,
        _second: &mut dyn FnMut() -> Option<TypeTarget<'a>>,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn collection_item<'a>(&self, _target: &TypeTarget<'a>) -> Option<TypeTarget<'a>> {
        None
    }
    fn generic_sequence_return(&self) -> bool {
        true
    }

    /// Resolves the element type of a language-specific collection return.
    fn collection_return_element<'a>(
        &self,
        _owner: &'a Node,
        _expression: &crate::semantic::types::primitives::TypeExpr,
        _resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
        _limits: crate::linker::value_flow::SemanticLimits,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        None
    }

    /// Resolves a language-specific constructor or direct call expression before fallback expression lookup.
    fn evaluate_call_fallback<'a>(
        &self,
        _eval: &CallEvalContext<'_, 'a, '_>,
        _callee: &str,
        _site: Option<&crate::semantic::types::model::CallSiteEvidence>,
    ) -> Option<TypeTarget<'a>> {
        None
    }

    /// Resolves dotted/chained call targets after direct expression type lookup misses.
    fn evaluate_dotted_call<'a>(
        &self,
        _eval: &CallEvalContext<'_, 'a, '_>,
        _callee: &str,
    ) -> Option<TypeTarget<'a>> {
        None
    }

    /// Resolves platform or synthetic member-call return types when standard lookup finds none.
    fn evaluate_member_call_fallback<'a>(
        &self,
        _eval: &CallEvalContext<'_, 'a, '_>,
        _receiver: &TypeTarget<'a>,
        _callee: &str,
    ) -> Option<TypeTarget<'a>> {
        None
    }

    /// Resolves a language-owned synthetic property type for `receiver.member`.
    fn synthetic_property_result<'a>(
        &self,
        _owner: &'a Node,
        _receiver: &TypeTarget<'a>,
        _member: &str,
    ) -> Option<TypeTarget<'a>> {
        None
    }

    /// Extracts a local class/struct declaration from a resolved receiver type.
    fn local_receiver_class<'a>(&self, target: &TypeTarget<'a>) -> Option<&'a Node> {
        match target {
            TypeTarget::Local(node) => Some(*node),
            _ => None,
        }
    }

    /// Unwraps language reference wrappers (e.g., `&T` / `&mut T`) around a target type.
    fn unwrap_reference<'t, 'a>(&self, target: &'t TypeTarget<'a>) -> &'t TypeTarget<'a> {
        target
    }

    /// Resolves a language-specific constructor expression before lexical lookup.
    fn construct_value<'a>(&self, _owner: &'a Node, _callee: &str) -> Option<TypeTarget<'a>> {
        None
    }

    /// Resolves a language-specific constructor result using the shared semantic resolver.
    fn constructor_result<'a>(
        &self,
        _owner: &'a Node,
        _callee: &str,
        _at: crate::semantic::types::primitives::SourcePosition,
        _resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        None
    }

    /// Identifies opaque callable marker values whose invocation is handled by this language.
    fn callable_marker_evidence(&self, _receiver: &TypeTarget<'_>) -> Option<&'static str> {
        None
    }

    /// Classifies an opaque language projection for the shared value-flow reducer.
    fn value_projection(&self, _member: &str) -> Option<LanguageValueProjection> {
        None
    }
    fn structural_value<'a>(
        &self,
        _target: &TypeTarget<'a>,
        _operation: crate::semantic::types::model::RustProjection,
        _resolver: &dyn SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn adapter_value<'a>(
        &self,
        _target: &TypeTarget<'a>,
        _member: &str,
        _resolver: &dyn SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn declared_adapter_value<'a>(
        &self,
        _target: &TypeTarget<'a>,
        _member: &str,
        _owner: &'a Node,
        _at: crate::semantic::types::primitives::SourcePosition,
        _resolver: &dyn SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn deserialize_value<'a>(
        &self,
        _owner: &'a Node,
        _callee: &str,
        _payload: &crate::semantic::types::primitives::TypeExpr,
        _at: crate::semantic::types::primitives::SourcePosition,
        _resolver: &dyn SemanticResolver<'a>,
        _limits: crate::linker::value_flow::SemanticLimits,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn is_value_adapter(&self, _member: &str) -> bool {
        false
    }
    fn value_payload<'a>(&self, _target: &TypeTarget<'a>) -> Option<TypeTarget<'a>> {
        None
    }
    fn stable_immutable_capture(&self, _writes: &[crate::linker::value_flow::Binding<'_>]) -> bool {
        false
    }
    fn callable_target_return<'s, 'a>(
        &self,
        _index: &'s (dyn ValueFlowLookup<'a> + 'a),
        _target: &'s TypeTarget<'a>,
        _owner: &'a Node,
        _at: crate::semantic::types::primitives::SourcePosition,
        _resolver: &dyn SemanticResolver<'a>,
        _trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&'s TypeTarget<'a>> {
        None
    }
}
