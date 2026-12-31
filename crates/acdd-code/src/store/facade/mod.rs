//! Typed code-map database store facades: handle errors, overlay, standalone, and pipeline entry.

pub(crate) use crate::store::reader::batch::SnippetReadOptions;
pub mod codemap_handle;
pub mod overlay;
pub mod pipeline_facade;
mod standalone;
