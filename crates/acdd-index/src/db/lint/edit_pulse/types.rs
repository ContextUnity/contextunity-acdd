//! Shared advisory finding and live-file overlay types for `evaluate_edit_pulse`.

use super::super::duplicates::BaselineCallableEntry;
use crate::db::facade::codemap_handle::CodeMapReader;
use crate::models::DocSection;
use crate::typed_facts::TypedFacts;
use acdd_core::lint::{ArchitectureConfig, LintSeverity};
use acdd_core::path_policy::WorkspacePathPolicy;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

/// Injected linker callback so `db::lint::edit_pulse` stays isolated from `crate::linker`.
pub type EditPulseLinkFn = fn(
    &BTreeMap<String, TypedFacts>,
    Option<&BTreeSet<String>>,
    Option<&Path>,
    &crate::languages::dependency_registry::DependencyRegistry,
) -> crate::models::compact_graph::CompactGraph;

pub(super) const MAX_PULSE_LINES: usize = 6;

pub(super) const PRIORITY_SYNTAX_OR_ERROR: u8 = 0;
pub(super) const PRIORITY_CLONE: u8 = 1;
pub(super) const PRIORITY_WARN_RULE: u8 = 2;
pub(super) const PRIORITY_SIGNATURE_CHANGED: u8 = 3;
pub(super) const PRIORITY_REUSE_HINT: u8 = 4;
pub(super) const PRIORITY_DOC_LINK: u8 = 5;

/// Request for strictly read-only post-edit advisory evaluation.
pub struct EditPulseRequest<'a> {
    pub workspace_root: &'a Path,
    pub paths: &'a [String],
    pub reader: Option<&'a CodeMapReader>,
    pub architecture: Option<&'a ArchitectureConfig>,
    pub policy: &'a WorkspacePathPolicy,
    pub git_baseline: Option<&'a str>,
    pub adapter: Option<&'a crate::scanner::Adapter>,
    pub link_fn: Option<EditPulseLinkFn>,
}

/// Priority-ordered advisory finding emitted by `evaluate_edit_pulse`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EditPulseFinding {
    pub priority: u8,
    pub kind: String,
    pub path: String,
    pub line: usize,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_callers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covering_tests: Vec<String>,
}

impl EditPulseFinding {
    pub(super) fn new(
        priority: u8,
        kind: &str,
        path: impl Into<String>,
        line: usize,
        message: impl Into<String>,
    ) -> Self {
        Self {
            priority,
            kind: kind.to_owned(),
            path: path.into(),
            line: line.max(1),
            message: message.into(),
            external_callers: Vec::new(),
            covering_tests: Vec::new(),
        }
    }
}

/// Bounded read-only post-edit pulse report (`<= 6` priority lines).
#[derive(Debug, Clone, Default, Serialize)]
pub struct EditPulseReport {
    pub checked_paths: Vec<String>,
    pub skipped_paths: Vec<String>,
    pub findings: Vec<EditPulseFinding>,
    pub lines: Vec<String>,
}

pub(super) struct LiveCodeFile {
    pub(super) path: String,
    pub(super) lang: &'static str,
    pub(super) source: String,
    pub(super) typed: TypedFacts,
    pub(super) file_is_test: bool,
    pub(super) test_spans: Vec<(usize, usize)>,
    pub(super) unchanged_callables: Option<HashSet<BaselineCallableEntry>>,
}

pub(super) struct LiveDocFile {
    pub(super) path: String,
    pub(super) sections: Vec<(DocSection, Value)>,
    pub(super) anchors: HashSet<String>,
}

/// Pulse priority of a finding at its resolved `severity`: errors rank first, warnings keep the
/// finding family's own rank (`PRIORITY_WARN_RULE` for rule findings, advisory ranks for clones/hints).
pub(super) fn severity_priority(severity: LintSeverity, warn_priority: u8) -> u8 {
    match severity {
        LintSeverity::Error => PRIORITY_SYNTAX_OR_ERROR,
        LintSeverity::Warn => warn_priority,
    }
}

pub(super) fn is_test_line(test_spans: &[(usize, usize)], file_is_test: bool, line: usize) -> bool {
    file_is_test
        || test_spans
            .iter()
            .any(|&(start, end)| line >= start && line <= end)
}
