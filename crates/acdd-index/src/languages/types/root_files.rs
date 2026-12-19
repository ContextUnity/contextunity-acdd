//! Module-root and package-root files declared by the compiled profiles.

fn root_file_names(package_only: bool) -> impl Iterator<Item = &'static str> {
    crate::languages::profiles().flat_map(move |profile| {
        let syntax = profile.type_syntax();
        let modules: &[&str] = if package_only {
            &[]
        } else {
            syntax.module_root_files
        };
        modules.iter().chain(syntax.package_root_files).copied()
    })
}

/// Whether the file name of `path` roots a whole package (`lib.rs`) or, when `package_only` is
/// false, makes its directory a module (`mod.rs`, `__init__.py`).
pub fn is_root_file(path: &str, package_only: bool) -> bool {
    std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| root_file_names(package_only).any(|root| root == name))
}

/// Names a root file contributes to its module qualname (`lib`, `mod`, `__init__`).
pub fn root_file_stems() -> Vec<&'static str> {
    root_file_names(false)
        .filter_map(|name| name.split('.').next())
        .collect()
}
