//! Shared linker model: compact graph parts, contract facts, and core types.

pub(in crate::linker) mod compact;
pub mod contracts;
pub(in crate::linker) mod structural;
pub(in crate::linker) mod symbol_interning;
pub(crate) mod types;
