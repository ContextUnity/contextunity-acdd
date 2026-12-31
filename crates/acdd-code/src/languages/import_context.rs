//! Import context a language linker resolves one import with, its selection operations, and the
//! per-language import state it carries.

use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::types::{ImportPath, LanguageFamily};
use crate::linker::model::types::{ModulesByNamespace, PackageExports};
use crate::models::interner::LinkerInterner;
use crate::models::{Node, Reference};
use hashbrown::HashMap;

/// The crate root a file's `crate::` paths name.
#[derive(Debug, Clone, Copy)]
pub enum CrateRoot<'a> {
    /// The one root module the file proves.
    Unique(&'a Node),
    /// Several crates compile the file or its owning crate is unproven: `crate::` names nothing.
    Ambiguous,
    /// No workspace crate root applies.
    None,
}

impl<'a> CrateRoot<'a> {
    pub fn unique(self) -> Option<&'a Node> {
        match self {
            Self::Unique(root) => Some(root),
            Self::Ambiguous | Self::None => Option::None,
        }
    }
}

/// Opaque per-language import resolver state shared by import and semantic resolution hooks.
pub trait LanguageImportState: Send + Sync {
    fn module_path_visible(&self, _namespace: &str, _requester: &str) -> bool {
        true
    }

    fn resolve_path<'a>(
        &'a self,
        _module: &Node,
        _tail: &str,
        _requester: &str,
        _by_qual: Option<&HashMap<&'a str, Vec<&'a Node>>>,
    ) -> Vec<&'a Node> {
        Vec::new()
    }

    fn external_binding_visible(
        &self,
        _provider: &Node,
        _binding_name: &str,
        _requester: &str,
        _direct_in_provider: bool,
    ) -> bool {
        true
    }

    fn targets(&self, _module: &Node, _name: &str, _requester: &str) -> &[&Node] {
        &[]
    }

    fn visible_bindings(&self, _module: &Node, _requester: &str) -> Vec<(&str, &[&Node])> {
        Vec::new()
    }

    fn workspace_crate_root(
        &self,
        _dependencies: &DependencyRegistry,
        _path: &str,
        _crate_name: &str,
    ) -> CrateRoot<'_> {
        CrateRoot::None
    }

    fn tracks_binding(&self, _scope: &Node, _alias: &str) -> bool {
        false
    }

    fn admits_binding(
        &self,
        _scope: &Node,
        _alias: &str,
        _owner: &Node,
        _at: crate::semantic::types::primitives::SourcePosition,
    ) -> bool {
        true
    }
}
/// Input for a language linker resolving one import.
pub struct ImportContext<'ctx, 'a, 'input> {
    /// Workspace-relative importing file.
    pub path: &'input str,
    /// Canonical symbol and path identities shared by linker indexes.
    pub interner: &'ctx LinkerInterner<'a>,
    /// Dependency data and framework manifests admitted for the indexed workspace.
    pub dependencies: &'ctx DependencyRegistry,
    /// Opaque language-owned state used for visibility and path resolution.
    pub language_state: Option<&'a (dyn LanguageImportState + 'a)>,
    /// Parsed import reference.
    pub reference: &'input Reference,
    /// Normalized import path from the language profile.
    pub normalized: Option<&'input ImportPath>,
    /// Namespace prefix that selected the indexed module.
    pub selected_namespace: &'input str,
    /// Language family of the importing file.
    pub family: LanguageFamily,
    /// Candidate modules for the import.
    pub modules: &'ctx mut Vec<&'a Node>,
    /// Candidate symbols selected by the linker.
    pub candidates: &'ctx mut Vec<&'a Node>,
    /// Modules grouped under language-specific import namespaces.
    pub modules_by_namespace: &'ctx ModulesByNamespace<'a>,
    /// Nodes grouped by source file.
    pub by_module: &'ctx HashMap<&'a str, Vec<&'a Node>>,
    /// Nodes grouped by fully qualified name.
    pub by_qual: &'ctx HashMap<&'a str, Vec<&'a Node>>,
    /// Explicit package re-exports discovered for the workspace.
    pub package_exports: &'ctx PackageExports<'a>,
    /// Reusable buffer for qualified-name lookup.
    pub lookup_key: &'ctx mut String,
}

impl ImportContext<'_, '_, '_> {
    /// Returns the imported symbol suffix, or an empty suffix for a module import.
    pub fn tail(&self) -> Option<&str> {
        let normalized = self.normalized?;
        Some(if normalized.symbol_path {
            normalized
                .namespace
                .strip_prefix(self.selected_namespace)
                .unwrap_or("")
                .trim_start_matches('.')
        } else if self.reference.expression == "*"
            || self.reference.module.as_deref() == Some(&self.reference.expression)
        {
            ""
        } else {
            &self.reference.expression
        })
    }
}

impl<'a> ImportContext<'_, 'a, '_> {
    /// Forgets the selected modules and candidate symbols.
    pub fn clear_selection(&mut self) {
        self.modules.clear();
        self.candidates.clear();
    }

    /// Replaces the selection with `nodes`, which are both the modules and the candidates.
    pub fn select(&mut self, nodes: Vec<&'a Node>) {
        self.modules.clear();
        self.modules.extend(nodes.iter().copied());
        self.candidates.clear();
        self.candidates.extend(nodes);
    }

    /// Replaces the candidate symbols with `nodes`.
    pub fn set_candidates(&mut self, nodes: impl IntoIterator<Item = &'a Node>) {
        self.candidates.clear();
        self.candidates.extend(nodes);
    }

    /// Keeps the candidate symbols that pass `keep`.
    pub fn retain_candidates(&mut self, keep: impl FnMut(&&'a Node) -> bool) {
        self.candidates.retain(keep);
    }

    pub fn push_module(&mut self, module: &'a Node) {
        self.modules.push(module);
    }

    pub fn extend_candidates(&mut self, nodes: impl IntoIterator<Item = &'a Node>) {
        self.candidates.extend(nodes);
    }

    pub fn push_candidate(&mut self, node: &'a Node) {
        self.candidates.push(node);
    }

    pub fn clear_candidates(&mut self) {
        self.candidates.clear();
    }

    /// Adds the declarations indexed under `namespace` for the importing family that pass `keep`.
    pub fn extend_candidates_in_namespace(
        &mut self,
        namespace: &str,
        keep: impl Fn(&Node) -> bool,
    ) {
        self.candidates.extend(
            self.modules_by_namespace
                .get(&self.family)
                .and_then(|namespaces| namespaces.get(namespace))
                .into_iter()
                .flatten()
                .copied()
                .filter(|node| keep(node)),
        );
    }

    /// Treats every selected module as a candidate.
    pub fn promote_modules(&mut self) {
        self.candidates.extend(self.modules.iter().copied());
    }

    /// Adds the modules indexed under `namespace` for the importing family that pass `keep`.
    pub fn extend_modules_in_namespace(&mut self, namespace: &str, keep: impl Fn(&Node) -> bool) {
        self.modules.extend(
            self.modules_by_namespace
                .get(&self.family)
                .and_then(|namespaces| namespaces.get(namespace))
                .into_iter()
                .flatten()
                .copied()
                .filter(|node| keep(node)),
        );
    }

    /// Adds the declarations of `module_path` that pass `keep(key, node)`, where `key` is the
    /// scratch lookup key rebuilt from `key_parts`.
    pub fn extend_candidates_keyed(
        &mut self,
        module_path: &str,
        key_parts: &[&str],
        keep: impl Fn(&str, &Node) -> bool,
    ) {
        self.lookup_key.clear();
        for part in key_parts {
            self.lookup_key.push_str(part);
        }
        let key = self.lookup_key.as_str();
        self.candidates.extend(
            self.by_module
                .get(module_path)
                .into_iter()
                .flatten()
                .copied()
                .filter(|node| keep(key, node)),
        );
    }
}
