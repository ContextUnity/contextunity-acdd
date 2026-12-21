//! Typed code-map database facades: reader handle, locked sessions, query surface, and pipeline entry.

pub mod codemap;
pub mod codemap_handle;
mod context_facade;
pub mod hook_facts;
pub mod overlay;
pub mod pipeline_facade;
pub(crate) mod read_facade;
