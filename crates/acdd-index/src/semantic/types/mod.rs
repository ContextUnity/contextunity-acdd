//! Semantic value-flow fact schema, reference-key extraction, and ingress validation.

mod model;
mod reference_keys;
mod validation;

pub(in crate::semantic) use model::bounded_projection_vector;
pub use model::*;
pub(crate) use validation::deserialize_typed_call;
