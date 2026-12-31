//! Built-in and repository rule catalog: rule loading, selectors, and engine rule entries.

// Example modules are compiled unconditionally because `acdd-code lint eval` runs them.
mod diff_integrity_examples;
pub(crate) mod embedded_examples;
pub(crate) mod engine_catalog;
mod error_handling_examples;
pub(crate) mod fixtures;
mod hardening_examples;
mod language_support;
pub(crate) mod membership;
mod perf_examples;
pub(crate) mod rules;
mod test_strength_examples;
#[cfg(test)]
mod tests;
