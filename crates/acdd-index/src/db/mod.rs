//! SQLite index database storage, schema management, and query helpers.

pub mod analyze;
pub mod ast_search;
pub mod cache;
pub mod codemap;
pub mod codemap_handle;
pub mod commitments;
pub mod cycles;
pub mod lint;
pub mod paging;
pub mod pipeline_facade;
pub(crate) mod read_facade;
pub mod reader;
pub use codemap_handle::{CodeMapReader, IndexError, LockedCodeMapSession};
pub mod schema;
pub mod source;
pub mod symbols;
pub mod traversal;
pub mod writer;
