//! Language-specific linker hook contracts and static profile-to-linker dispatch.

mod contract;
/// Import context shared by language linkers.
pub(crate) mod import_context;
/// Import and module resolution hooks.
pub mod imports;
/// Language-owned member indexes.
pub mod member_index;
/// Reference-resolution hooks.
pub mod references;
/// Shared linker extension traits.
pub mod traits;
/// Type and symbol resolution hooks.
pub mod type_resolution;
/// Value-flow hooks.
pub mod value_flow;

pub(in crate::linker) use contract::register_profile_linker_dispatch;
pub(crate) use contract::{LanguageLinker, ProfileLinker, GENERIC_LINKER};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_linkers_report_multi_file_module_support() {
        crate::linker::ensure_profile_linker_dispatch();
        for profile in crate::languages::profiles() {
            let expected = !matches!(
                profile.id(),
                "python" | "rust" | "typescript" | "javascript" | "vue"
            );
            assert_eq!(
                profile.linker().allows_multi_file_modules(),
                expected,
                "{}",
                profile.id()
            );
        }
    }
}
