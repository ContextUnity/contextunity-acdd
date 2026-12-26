//! Typed code-map database facades: reader handle, locked sessions, query surface, and pipeline entry.

mod batch_facade;
pub(crate) use crate::db::reader::batch::SnippetReadOptions;
pub use batch_facade::SymbolDefiningPathMap;
pub mod codemap;
pub mod codemap_handle;
mod context_facade;
pub mod deferred_tx;
pub mod hook_facts;
pub mod overlay;
pub mod pipeline_facade;
pub(crate) mod read_facade;
mod standalone;
