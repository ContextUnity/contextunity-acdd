//! Core traits implemented by compiled language profiles and their linkers.

/// Import and module resolution hooks.
pub mod imports;
/// Syntax-extraction profile contract.
pub mod language_profile;
/// Language-owned member indexes.
pub mod member_index;
/// Reference-resolution hooks.
pub mod references;
/// Type and symbol resolution hooks.
pub mod type_resolution;
/// Value-flow hooks.
pub mod value_flow;

use crate::languages::{dependency_registry::DependencyRegistry, import_context::ImportContext};
use crate::models::Node;
use imports::{
    prefixed_module_namespace, resolve_default_import_with_options, ImportLinker, ImportResolution,
};
use language_profile::LanguageProfile;
use references::ReferenceLinker;
use type_resolution::TypeLinker;
use value_flow::ValueFlowLinker;

/// Owns language-specific import, receiver, and incremental-linking rules, composed from the
/// import, reference, type, and value-flow hook groups.
pub(crate) trait LanguageLinker:
    ImportLinker + ReferenceLinker + TypeLinker + ValueFlowLinker + Send + Sync
{
}

/// Generic linker used by profiles without language-specific resolution rules.
pub(crate) struct GenericLanguageLinker;

/// Shared generic linker instance.
pub(crate) static GENERIC_LINKER: GenericLanguageLinker = GenericLanguageLinker;

/// Crate-private dispatch for the cross-file linker associated with a profile.
pub(crate) trait ProfileLinker {
    fn linker(&self) -> &'static dyn LanguageLinker;
}

impl<T: LanguageProfile + ?Sized> ProfileLinker for T {
    fn linker(&self) -> &'static dyn LanguageLinker {
        match self.id() {
            #[cfg(feature = "lang-html")]
            "html" => &crate::languages::markup::html::HTML_LINKER,
            #[cfg(feature = "lang-python")]
            "python" => &crate::linker::python::profile_linker::PYTHON_LINKER,
            #[cfg(feature = "lang-rust")]
            "rust" => &crate::linker::rust::linker_impl::RUST_LINKER,
            #[cfg(feature = "lang-typescript")]
            "typescript" | "javascript" | "vue" => {
                &crate::linker::typescript::profile_linker::TYPESCRIPT_LINKER
            }
            _ => &GENERIC_LINKER,
        }
    }
}

impl ImportLinker for GenericLanguageLinker {
    fn allows_multi_file_modules(&self) -> bool {
        true
    }

    fn module_namespaces(
        &self,
        profile: &dyn LanguageProfile,
        node: &Node,
        dependency_registry: &DependencyRegistry,
        out: &mut Vec<String>,
    ) {
        for mp in dependency_registry.module_prefixes_for_path(profile.family(), &node.path) {
            if let Some((full, rel_mod)) = prefixed_module_namespace(profile, &node.path, mp) {
                for alias in [full, rel_mod] {
                    if !alias.is_empty() && !out.contains(&alias) {
                        out.push(alias);
                    }
                }
            }
        }
    }

    fn resolve_import<'ctx, 'a, 'input>(
        &self,
        context: &mut ImportContext<'ctx, 'a, 'input>,
    ) -> ImportResolution<'a> {
        resolve_default_import_with_options(context, true)
    }
}

impl ReferenceLinker for GenericLanguageLinker {}

impl TypeLinker for GenericLanguageLinker {}

impl ValueFlowLinker for GenericLanguageLinker {}

impl LanguageLinker for GenericLanguageLinker {}
