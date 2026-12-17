//! SQLite index database storage, schema management, and query helpers.

pub mod analyze;
pub mod ast_search;
pub mod cache;
pub mod commitments;
pub mod facade;
#[cfg(feature = "lint")]
pub mod lint;
pub mod paging;
pub mod reader;
#[cfg(feature = "lint")]
pub use facade::codemap::evaluate_edit_pulse;
pub use facade::codemap::{CodeMapReader, LockedCodeMapSession};
pub use facade::codemap_handle::IndexError;
pub mod schema;
pub mod source;
pub use source::LiveSourceOverlay;
pub mod symbols;
pub mod test_scope;
pub mod traversal;
pub mod writer;
