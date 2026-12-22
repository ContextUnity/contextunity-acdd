pub mod c_cpp;
pub mod cargo;
pub mod csharp;
pub mod go;
pub mod jvm;
pub mod npm;
pub mod php;
pub mod python;
pub mod ruby;

use super::parser::{filename_matches, ManifestParser};

/// Registered ecosystem manifest parsers evaluated during workspace discovery.
pub(crate) static MANIFEST_PARSERS: &[&'static dyn ManifestParser] = &[
    &cargo::CARGO_PARSER,
    &npm::NPM_PARSER,
    &python::PYTHON_PARSER,
    &go::GO_PARSER,
    &jvm::JVM_PARSER,
    &php::PHP_PARSER,
    &csharp::CSHARP_PARSER,
    &ruby::RUBY_PARSER,
    &c_cpp::C_CPP_PARSER,
];

/// Reports whether a filename matches any registered parser manifest pattern.
pub fn is_dependency_manifest_filename(filename: &str) -> bool {
    MANIFEST_PARSERS.iter().any(|parser| {
        parser
            .filenames()
            .iter()
            .any(|pattern| filename_matches(pattern, filename))
    })
}

/// Lockfile basenames: dependency evidence that is inventoried independently of source exclusion.
const LOCKFILE_NAMES: &[&str] = &[
    "uv.lock",
    "Cargo.lock",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "go.sum",
];

/// Reports whether `filename` is a lockfile whose parser is compiled in (`go.sum` needs `lang-go`).
pub(crate) fn is_lockfile_filename(filename: &str) -> bool {
    LOCKFILE_NAMES.contains(&filename) && is_dependency_manifest_filename(filename)
}
