use super::shared::{extract_typed_source_with_digest, open_and_read_verified_source};
use crate::{
    languages::dependency_registry::DependencyRegistry,
    models::{FileEntry, SourceSnapshotMismatch},
    typed_facts::TypedFacts,
};
use acdd_core::config::Adapter;
use anyhow::Result;
use std::path::Path;

pub(super) fn extract_typed_file(
    root: &Path,
    file: &FileEntry,
    adapter: &Adapter,
    dependencies: &DependencyRegistry,
    source: &mut String,
) -> Result<TypedFacts> {
    open_and_read_verified_source(root, adapter, &file.path, file.bytes, None, source)?;
    let source_digest = acdd_core::format::hash::sha256_hex(source.as_bytes());
    if source_digest != file.digest {
        return Err(SourceSnapshotMismatch(format!(
            "source changed during extraction: {}",
            file.path
        ))
        .into());
    }
    let spec_paths = adapter.spec_paths();
    let zones = adapter.index_zones.keys().cloned().collect();
    extract_typed_source_with_digest(
        file,
        source,
        &source_digest,
        dependencies,
        &spec_paths,
        Some(&zones),
    )
}
