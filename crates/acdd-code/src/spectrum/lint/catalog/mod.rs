//! Built-in and repository rule catalog: rule loading, selectors, and engine rule entries.

#[cfg(any(test, feature = "test-support"))]
mod diff_integrity_examples;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod embedded_examples;
pub(crate) mod engine_catalog;
#[cfg(any(test, feature = "test-support"))]
mod error_handling_examples;
pub(crate) mod fixtures;
#[cfg(any(test, feature = "test-support"))]
mod hardening_examples;
mod language_support;
pub(crate) mod membership;
#[cfg(any(test, feature = "test-support"))]
mod perf_examples;
pub(crate) mod rules;
#[cfg(any(test, feature = "test-support"))]
mod test_strength_examples;
#[cfg(test)]
mod tests;
