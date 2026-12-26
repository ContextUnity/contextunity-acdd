#[cfg(feature = "lang-python")]
pub(crate) mod base_resolution;
#[cfg(feature = "lang-python")]
pub(crate) mod package_exports;
#[cfg(feature = "lang-python")]
pub(crate) mod profile_linker;
pub(crate) mod protocols;
pub(crate) mod receivers;
pub(in crate::linker) mod resolution;
pub(in crate::linker) mod semantic_context;
pub(crate) mod semantic_relations;
pub(in crate::linker) mod typing_applied;
pub(in crate::linker) mod value_flow;
