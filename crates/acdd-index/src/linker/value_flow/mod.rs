//! Value-flow evaluation and type target resolution.

mod evaluate;
pub(in crate::linker) use evaluate::collection_callback;
mod call_result_hints;
mod initialize;
mod lookup;
mod scope_init;
pub mod types;
mod validation;

pub(in crate::linker) use lookup::resolve_type;
pub(crate) use lookup::stored_type_expr;
pub use lookup::ValueFlowIndex;
pub(in crate::linker) use types::node_position;
pub(crate) use types::{Binding, MAX_CANDIDATE_BRANCH_JOINS};
pub use types::{
    ConfiguredCallResult, ConfiguredNominalReceiver, ConfiguredReceiverAuthority, RustWrapperKind,
    SemanticLimits, SemanticResolver, Symbol, SymbolRole, TypeTarget,
};
pub(crate) use validation::valid_scope;

#[cfg(test)]
mod tests;
