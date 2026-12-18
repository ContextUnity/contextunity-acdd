mod closures;
pub(crate) mod collector;
mod expr;
mod macros;
mod paths;
mod pattern_bindings;
mod types;

pub(crate) use macros::clear_file_macro_facts;

pub(super) use collector::extract;
pub(super) use expr::value;
pub(super) use paths::callee_name;
pub(super) use types::{is_async, type_expr, type_references};
