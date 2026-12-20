//! Built-in and repository rule catalog: rule loading, selectors, and engine rule entries.

pub(super) mod embedded_examples;
pub(super) mod engine_catalog;
mod error_handling_examples;
pub(super) mod fixtures;
mod language_support;
pub(super) mod membership;
pub(super) mod rules;
#[cfg(test)]
mod tests;
