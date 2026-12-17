//! ContextUnity ACDD AST extraction, linking, and index persistence.

#![cfg_attr(
    not(feature = "lint"),
    allow(
        dead_code,
        reason = "shared index facts whose only readers are lint evaluators"
    )
)]

pub mod ast;
pub mod commitments;
pub mod db;
pub mod docs;
pub mod docs_check;
pub mod interner;
pub mod languages;
pub mod linker;
pub mod lint_config;
pub mod models;
pub mod pipeline;
pub mod reader;
pub mod scanner;
pub mod semantic;
pub mod typed_facts;

pub(crate) use models::FactsLookup;
