pub(crate) use crate::languages::types::Ecosystem;

/// Workspace-relative module namespace prefix declared by a dependency manifest.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ModulePrefix {
    /// Ecosystem owning this prefix.
    pub ecosystem: Ecosystem,
    /// Declared namespace prefix (e.g. `example.com/app`, `App`, `Acme.Billing`).
    pub prefix: String,
    /// Directory root this prefix maps to (relative to manifest during parsing, workspace-relative in registry).
    pub source_root: String,
    /// Manifest origin path that declared this prefix.
    pub origin: String,
}

/// Candidate entrypoint declared inside a dependency manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedEntrypoint {
    pub name: String,
    pub target: String,
    pub python: bool,
}

/// Cargo crate library/target metadata extracted alongside dependencies.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RustManifestInfo {
    pub package_library: Option<String>,
    pub root_crate: Option<String>,
}

/// Typed output produced by a [`ManifestParser`] plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedManifest {
    /// Ecosystem owning this manifest.
    pub ecosystem: Ecosystem,
    /// External dependencies declared by the manifest.
    pub dependencies: Vec<String>,
    /// Own package identities declared by the manifest.
    pub own_packages: Vec<String>,
    /// Module namespace prefixes declared by the manifest.
    pub module_prefixes: Vec<ModulePrefix>,
    /// Normalized relative Python import roots (`pythonpath`, `extraPaths`).
    pub(crate) python_import_roots: Vec<String>,
    /// Candidate entrypoints declared by the manifest.
    pub(crate) entrypoints: Vec<ParsedEntrypoint>,
    /// Optional Cargo library metadata.
    pub(crate) rust_info: Option<RustManifestInfo>,
    /// True for workspace/path-config manifests (e.g. `tsconfig*.json`, `pnpm-workspace.yaml`).
    pub(crate) skip_dependency_recording: bool,
    /// True when the manifest failed to parse, so its declarations are unknown.
    pub(crate) malformed: bool,
}

impl ParsedManifest {
    pub(crate) fn new(ecosystem: Ecosystem) -> Self {
        Self {
            ecosystem,
            dependencies: Vec::new(),
            own_packages: Vec::new(),
            module_prefixes: Vec::new(),
            python_import_roots: Vec::new(),
            entrypoints: Vec::new(),
            rust_info: None,
            skip_dependency_recording: false,
            malformed: false,
        }
    }

    /// Marks a manifest that failed to parse.
    pub(crate) fn mark_malformed(&mut self) {
        self.malformed = true;
    }

    pub(crate) fn push_own_package(&mut self, name: &str) {
        self.own_packages.push(name.to_owned());
    }

    pub(crate) fn push_entrypoint(&mut self, name: String, target: &str, python: bool) {
        self.entrypoints.push(ParsedEntrypoint {
            name,
            target: target.to_owned(),
            python,
        });
    }

    pub(crate) fn push_dependency(&mut self, name: impl Into<String>) {
        self.dependencies.push(name.into());
    }

    pub(crate) fn extend_dependencies(&mut self, names: impl IntoIterator<Item = String>) {
        self.dependencies.extend(names);
    }

    /// Declares a module namespace prefix of this manifest rooted at `source_root` (relative to it).
    pub(crate) fn push_module_prefix(&mut self, prefix: String, source_root: String) {
        self.module_prefixes.push(ModulePrefix {
            ecosystem: self.ecosystem,
            prefix,
            source_root,
            origin: String::new(),
        });
    }

    /// Declares the manifest's own namespace: an own package and a module prefix at its root.
    pub(crate) fn declare_root_namespace(&mut self, namespace: String) {
        self.own_packages.push(namespace.clone());
        self.push_module_prefix(namespace, String::new());
    }

    /// Records a normalized relative Python import root declared by this manifest.
    pub(crate) fn push_python_import_root(&mut self, root: String) {
        self.python_import_roots.push(root);
    }

    pub(crate) fn set_rust_info(&mut self, info: RustManifestInfo) {
        self.rust_info = Some(info);
    }

    /// Marks a workspace/path-config manifest whose dependencies are not recorded.
    pub(crate) fn skip_recording_dependencies(&mut self) {
        self.skip_dependency_recording = true;
    }

    pub(crate) fn finish(mut self) -> Self {
        self.dependencies.sort_unstable();
        self.dependencies.dedup();
        self.module_prefixes.sort_unstable();
        self.module_prefixes.dedup();
        self.python_import_roots.sort_unstable();
        self.python_import_roots.dedup();
        self
    }
}

/// Trait implemented by ecosystem-specific dependency manifest parsers.
pub(crate) trait ManifestParser: Send + Sync {
    /// Exact filenames or wildcard patterns (`*.ext`, `prefix*.ext`) recognized by this parser.
    fn filenames(&self) -> &'static [&'static str];

    /// Reports whether `filename` (basename) matches any pattern owned by this parser.
    fn matches_filename(&self, filename: &str) -> bool {
        self.filenames()
            .iter()
            .any(|pattern| filename_matches(pattern, filename))
    }

    /// Parses manifest `content` for basename `filename` into a typed [`ParsedManifest`].
    fn parse(&self, filename: &str, content: &str) -> ParsedManifest;
}

/// Matches an exact filename or single-wildcard (`*`) filename pattern.
pub(crate) fn filename_matches(pattern: &str, filename: &str) -> bool {
    match pattern.split_once('*') {
        Some((prefix, suffix)) => {
            filename.len() >= prefix.len() + suffix.len()
                && filename.starts_with(prefix)
                && filename.ends_with(suffix)
        }
        None => pattern == filename,
    }
}
