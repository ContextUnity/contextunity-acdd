pub(crate) mod ancestry;
mod collect;
mod framework_packs;
mod language_context;
/// Trait-isolated ecosystem manifest parser interface and registry.
pub(crate) mod parser;
/// Built-in ecosystem manifest parser implementations.
pub(crate) mod parsers;
pub(crate) mod provenance;
pub(crate) mod python_roots;
pub(crate) mod registry;
#[cfg(test)]
mod tests;

pub(crate) use collect::lockfile_paths;
pub(crate) use framework_packs::{
    active_component_module_additions, component_environment_config_path,
    component_export_matches_provider,
};
pub use parsers::is_dependency_manifest_filename;
pub use registry::DependencyRegistry;
pub(crate) use registry::{named_binding_project, StoredExportName};
// Re-exported unconditionally for production `acdd-code lint eval`.
pub use registry::{ManifestSource, WorkspaceManifestSources};
