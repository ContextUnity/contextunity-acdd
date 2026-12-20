//! Built-in and repository rule catalog: rule loading, selectors, and engine rule entries.

pub(super) mod embedded_examples;
pub(super) mod engine_catalog;
mod error_handling_examples;
pub(super) mod fixtures;
mod hardening_examples;
mod language_support;
pub(super) mod membership;
pub(super) mod rules;
mod test_strength_examples;
#[cfg(test)]
mod tests;
