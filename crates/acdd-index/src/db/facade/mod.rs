//! Typed code-map database facades: reader handle, locked sessions, query surface, and pipeline entry.

mod batch_facade;
pub use batch_facade::SymbolDefiningPathMap;
pub(crate) use crate::db::reader::batch::SnippetReadOptions;
pub mod codemap;
pub mod codemap_handle;
mod context_facade;
pub mod hook_facts;
pub mod overlay;
pub mod pipeline_facade;
pub(crate) mod read_facade;
