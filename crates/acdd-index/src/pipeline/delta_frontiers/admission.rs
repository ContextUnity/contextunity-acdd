//! The admitted delta generation shared by frontier expansion and its template child.

use crate::db::{cache, writer::pipeline_session::PipelineDbSession};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::models::FileEntry;
use crate::scanner;
use acdd_core::config::Adapter;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

pub(in crate::pipeline) struct DeltaAdmission {
    pub(in crate::pipeline) root: PathBuf,
    pub(in crate::pipeline) adapter: Adapter,
    pub(in crate::pipeline) dependencies: DependencyRegistry,
    pub(in crate::pipeline) scan: scanner::ScanReport,
    pub(in crate::pipeline) inventory: BTreeMap<String, FileEntry>,
    pub(in crate::pipeline) previous: Vec<FileEntry>,
    pub(in crate::pipeline) modified: BTreeSet<String>,
    pub(in crate::pipeline) scan_ms: f64,
    pub(in crate::pipeline) generation_lock: acdd_core::platform::lock::FileLockGuard,
    pub(in crate::pipeline) idle_readers_guard: crate::db::reader::idle::IdleReadersGuard,
    pub(in crate::pipeline) admitted: PipelineDbSession,
    pub(in crate::pipeline) admitted_identity: cache::Identity,
    pub(in crate::pipeline) expected: String,
}
