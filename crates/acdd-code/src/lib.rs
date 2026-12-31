//! ContextUnity ACDD AST extraction, linking, lint contracts, and index persistence.

pub mod ast;
pub mod docs;
pub mod languages;
pub mod linker;
pub mod lint_contract;
pub mod models;
pub mod pipeline;
pub mod reader;
pub mod scanner;
pub mod semantic;
pub mod spectrum;
pub mod store;

pub(crate) use models::FactsLookup;
