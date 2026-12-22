//! Visibility model vocabulary that language profiles declare and language-free lints consume.

/// What a public declaration is visible to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VisibilityModel {
    /// The declaring package is a boundary (`pub` versus `pub(crate)`).
    PackageScoped,
    /// Only files and barrel re-exports bound a symbol; an import alone consumes nothing.
    FileAndBarrel,
}
