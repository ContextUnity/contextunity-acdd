//! Spectrometer `CodeMapReader` facade and read/context/batch/hook helpers.

mod batch_facade;
mod context_facade;
pub mod facade;
pub mod hook_facts;
pub(crate) mod read_facade;
pub mod search;

pub use batch_facade::SymbolDefiningPathMap;
#[cfg(any(test, feature = "test-support"))]
pub use facade::LockedCodeMapSession;
pub use facade::{evaluate_edit_pulse, CodeMapReader};
