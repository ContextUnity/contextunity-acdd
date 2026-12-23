//! Semantic value-flow fact schema, reference-key extraction, and ingress validation.

mod callable_signature;
mod flow_facts;
pub mod framework_facts;
pub mod model;
pub mod primitives;
mod reference_keys;
mod rust_projection;
pub(crate) mod validation;
