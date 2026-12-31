//! Language-specific linker hook contracts and dynamic profile-to-linker dispatch slot.

use super::import_context::ImportContext;
use super::imports::{
    prefixed_module_namespace, resolve_default_import_with_options, ImportLinker, ImportResolution,
};
use super::references::ReferenceLinker;
use super::type_resolution::TypeLinker;
use super::value_flow::ValueFlowLinker;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::profile::language_profile::LanguageProfile;
use crate::models::Node;

/// Owns language-specific import, receiver, and incremental-linking rules, composed from the
/// import, reference, type, and value-flow hook groups.
pub(crate) trait LanguageLinker:
    ImportLinker + ReferenceLinker + TypeLinker + ValueFlowLinker + Send + Sync
{
    /// Return `true` when this linker handles the given language profile identifier.
    fn matches_profile(&self, _id: &str) -> bool {
        false
    }
}

/// Generic linker used by profiles without language-specific resolution rules.
pub(crate) struct GenericLanguageLinker;

/// Shared generic linker instance.
pub(crate) static GENERIC_LINKER: GenericLanguageLinker = GenericLanguageLinker;

static PROFILE_LINKER_DISPATCH: std::sync::OnceLock<fn(&str) -> &'static dyn LanguageLinker> =
    std::sync::OnceLock::new();

/// Register the static profile-to-linker dispatch table once from `linker/mod.rs`
/// so `linker/profile` stays acyclic with concrete language linker modules.
pub(in crate::linker) fn register_profile_linker_dispatch(
    dispatch: fn(&str) -> &'static dyn LanguageLinker,
) {
    PROFILE_LINKER_DISPATCH.get_or_init(|| dispatch);
}

/// Crate-private dispatch for the cross-file linker associated with a profile.
pub(crate) trait ProfileLinker {
    fn linker(&self) -> &'static dyn LanguageLinker;
}

impl<T: LanguageProfile + ?Sized> ProfileLinker for T {
    fn linker(&self) -> &'static dyn LanguageLinker {
        let dispatch = PROFILE_LINKER_DISPATCH.get().expect(
            "linker::ensure_profile_linker_dispatch() must be called before ProfileLinker::linker()",
        );
        dispatch(self.id())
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
