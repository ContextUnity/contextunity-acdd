//! Shared leaf pipeline types, snapshot verification, and DB target guards.

use crate::models::{json_usize, SourceSnapshotMismatch};
use crate::{
    ast, docs,
    languages::dependency_registry::DependencyRegistry,
    models::{details::NodeDetailKey, DocSection, Facts, FileEntry, Node},
    semantic::typed_facts::TypedFacts,
};
use acdd_core::config::{resolve_file_path, Adapter};
use acdd_core::file_roles::{
    FileRoleClassifier, FileRoleConfig, FileRolePatterns, GeneratedEvidence,
};
use acdd_core::ports::code_client::BuildModeView;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, path::Path, sync::atomic::AtomicU64};

/// Builds the ingest-time file-role classifier from the declared `file_roles:` patterns, framework `test_context_paths`,
/// and the documentation roots (`docs:` entries plus spec collection paths).
pub(super) fn file_role_classifier(
    adapter: &Adapter,
    dependencies: &DependencyRegistry,
) -> FileRoleClassifier {
    let config = FileRoleConfig::from_adapter(adapter);
    let mut test = config.patterns.test;
    test.extend(dependencies.test_context_paths());
    FileRoleClassifier::new(FileRoleConfig {
        patterns: FileRolePatterns {
            test,
            ..config.patterns
        },
        ..config
    })
}

/// Marks every node of `typed` generated when `classifier` classifies the file as generated from its path plus
/// extraction evidence (header comment in `source`, or a declaration-only companion/ambient stub); declared
/// `production` patterns win for every evidence kind. Persistence derives `nodes.generated`, `files.generated`,
/// and `files.file_role` from these flags (cold and delta alike).
pub(super) fn mark_generated(
    typed: &mut TypedFacts,
    classifier: &FileRoleClassifier,
    file: &FileEntry,
    source: &str,
) {
    let stub = crate::languages::by_id(&file.language)
        .is_some_and(|profile| profile.is_declaration_file(&file.path));
    let evidence = if stub {
        GeneratedEvidence::DeclarationStub
    } else {
        GeneratedEvidence::from_source(source)
    };
    if classifier
        .classify_with(&file.path, evidence)
        .is_generated()
    {
        typed
            .facts
            .nodes
            .iter_mut()
            .for_each(|n| n.generated = true);
    }
}

pub(super) static NONCE: AtomicU64 = AtomicU64::new(0);
pub(super) const EXTRACTION_MEMORY_MULTIPLIER: u64 = 8;

/// The indexing operation being performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum BuildMode {
    /// Build an index from a complete scan.
    Cold,
    /// Update an existing index from changed paths.
    IncrementalDelta,
    /// Existing verified index already matches the current workspace snapshot.
    UpToDate,
}

impl BuildMode {
    /// Returns static string identifier of the build mode.
    pub(super) const fn as_str(&self) -> &'static str {
        match self {
            BuildMode::Cold => "Cold",
            BuildMode::IncrementalDelta => "IncrementalDelta",
            BuildMode::UpToDate => "UpToDate",
        }
    }
}

impl From<BuildMode> for BuildModeView {
    fn from(mode: BuildMode) -> Self {
        match mode {
            BuildMode::Cold => Self::Cold,
            BuildMode::IncrementalDelta => Self::IncrementalDelta,
            BuildMode::UpToDate => Self::UpToDate,
        }
    }
}

impl std::fmt::Display for BuildMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Removes classic value flow on globals before catalog storage or linking.
pub(super) fn sanitize_extracted_facts(facts: &mut TypedFacts) {
    for node in facts.facts.nodes_mut() {
        if node.detail_bool(NodeDetailKey::CLASSIC_GLOBAL) == Some(true) {
            node.take_detail(NodeDetailKey::VALUE_FLOW);
        }
    }
}

/// Caps per-file non-module fact extraction for `ProfileFlags::CONFIG_DATA` profiles while
/// keeping the `NodeKind::Module` node marked with `NodeDetailKey::FACT_LIMIT_EXCEEDED`.
fn enforce_config_data_fact_budget(file: &FileEntry, typed: &mut TypedFacts) {
    use crate::languages::profile::language_profile::ProfileFlags;
    use crate::models::tags::NodeKind;
    let is_config_data = crate::languages::by_id(&file.language)
        .is_some_and(|profile| profile.flags().has(ProfileFlags::CONFIG_DATA));
    if !is_config_data {
        return;
    }
    let non_module_count = typed
        .facts
        .nodes
        .iter()
        .filter(|n| n.kind != NodeKind::Module)
        .count();
    if non_module_count <= acdd_core::contracts::limits::ingestion::CONFIG_DATA_MAX_NON_MODULE_NODES
    {
        return;
    }
    typed.facts.retain_nodes(|n| n.kind == NodeKind::Module);
    typed.facts.edges.clear();
    typed.facts.references.clear();
    let empty_ids = std::collections::HashSet::new();
    typed.flows_mut().retain_nodes(&empty_ids);
    for node in typed.facts.nodes_mut() {
        node.set_detail(NodeDetailKey::FACT_LIMIT_EXCEEDED, json!(true));
    }
}

/// Reads a workspace file through the single `scanner::admission` classifier into `source`,
/// returning `Ok(Ok(file))` for text, `Ok(Err(reason))` when skipped (`Binary | Unreadable`),
/// or `Err(SourceSnapshotMismatch)` on TOCTOU growth, mismatch, or symlink/non-regular swap.
pub(super) fn open_and_read_classified_source(
    root: &Path,
    adapter: &Adapter,
    rel_path: &str,
    expected_bytes: Option<u64>,
    source: &mut String,
) -> Result<Result<fs::File, acdd_core::contracts::facts::AdmissionSkipReason>> {
    use crate::scanner::admission::{read_classified_source, ClassifiedSource};
    use acdd_core::contracts::facts::AdmissionSkipReason;
    let path = resolve_file_path(root, adapter, rel_path)?;
    match read_classified_source(&path, adapter.limits.max_file_bytes)? {
        None | Some(ClassifiedSource::Skip(AdmissionSkipReason::Oversized)) => Err(
            SourceSnapshotMismatch(format!("source changed during extraction: {rel_path}")).into(),
        ),
        Some(ClassifiedSource::Skip(reason)) => Ok(Err(reason)),
        Some(ClassifiedSource::Text { file, bytes }) => {
            if expected_bytes.is_some_and(|b| bytes.len() as u64 != b) {
                return Err(SourceSnapshotMismatch(format!(
                    "source changed during extraction: {rel_path}"
                ))
                .into());
            }
            source.clear();
            let text = String::from_utf8(bytes)
                .map_err(|_| anyhow::anyhow!("unexpected non-UTF-8 text classification"))?;
            *source = text;
            Ok(Ok(file))
        }
    }
}

/// Reads a workspace file with `O_NOFOLLOW` into `source`, failing closed with
/// `SourceSnapshotMismatch` if the file changed, grew past `max_file_bytes`, or became unreadable/binary.
pub(super) fn open_and_read_verified_source(
    root: &Path,
    adapter: &Adapter,
    rel_path: &str,
    expected_bytes: Option<u64>,
    source: &mut String,
) -> Result<fs::File> {
    match open_and_read_classified_source(root, adapter, rel_path, expected_bytes, source)? {
        Ok(file) => Ok(file),
        Err(_) => Err(SourceSnapshotMismatch(format!(
            "source changed during extraction: {rel_path}"
        ))
        .into()),
    }
}

/// Extracts typed facts from an in-memory source slice whose digest already matches `file.digest`.
pub(super) fn extract_typed_source_with_digest(
    file: &FileEntry,
    source: &str,
    source_digest: &str,
    dependencies: &DependencyRegistry,
    spec_paths: &[String],
    known_zones: Option<&BTreeSet<String>>,
) -> Result<TypedFacts> {
    if source_digest != file.digest {
        return Err(SourceSnapshotMismatch(format!(
            "source changed during extraction: {}",
            file.path
        ))
        .into());
    }
    let mut typed = if file.is_doc {
        extract_document_facts(file, source, spec_paths, known_zones)?
    } else {
        ast::extract_typed_with_registry(
            &file.path,
            &file.language,
            source,
            file.role,
            dependencies,
        )?
    };
    sanitize_extracted_facts(&mut typed);
    enforce_config_data_fact_budget(file, &mut typed);
    Ok(typed)
}

fn extract_document_facts(
    file: &FileEntry,
    source: &str,
    spec_paths: &[String],
    known_zones: Option<&BTreeSet<String>>,
) -> Result<TypedFacts> {
    let parsed = docs::extract_with_details_with_zones(
        &file.path,
        source,
        file.mtime_ns as f64 / 1e9,
        spec_paths,
        known_zones,
    )?;
    let diagnostic = |line: usize, message: String| crate::models::Diagnostic {
        path: file.path.clone(),
        line,
        end_line: line,
        message,
    };
    let mut nodes = Vec::new();
    let mut errors: Vec<_> = parsed
        .first()
        .and_then(|(_, metadata)| metadata.get("frontmatter_error"))
        .and_then(Value::as_str)
        .map(|err_msg| diagnostic(1, format!("invalid frontmatter: {err_msg}")))
        .into_iter()
        .collect();
    for (doc, metadata) in &parsed {
        let line = metadata["line"].as_u64().map_or(1, json_usize);
        let rule_errors = metadata.get("arch_rule_errors").and_then(Value::as_array);
        errors.extend(rule_errors.into_iter().flatten().filter_map(|err| {
            let message = err["message"].as_str()?.to_owned();
            Some(diagnostic(
                err["line"].as_u64().map_or(line, json_usize),
                message,
            ))
        }));
        push_document_section_nodes(file, doc, metadata, line, &mut nodes);
    }
    Ok(TypedFacts::from_public(Facts {
        docs: parsed.into_iter().map(|(doc, _)| doc).collect(),
        nodes,
        errors,
        ..Facts::default()
    }))
}

/// Emits the document node for one parsed Markdown section followed by its declared invariant nodes.
fn push_document_section_nodes(
    file: &FileEntry,
    doc: &DocSection,
    metadata: &Value,
    line: usize,
    nodes: &mut Vec<Node>,
) {
    let end_line = metadata["end_line"].as_u64().map_or(line, json_usize);
    let mut details = json!({
        "doc_type": doc.doc_type,
        "is_invariant": doc.is_invariant,
        "status": metadata["status"],
        "citations": metadata["citations"],
        "symbol_claims": metadata["symbol_claims"],
        "declared_invariants": metadata["declared_invariants"],
    });
    if let Some(obj) = details.as_object_mut() {
        if metadata["status"].is_null() {
            obj.remove("status");
        }
        if let Some(is_spec_doc) = metadata.get("is_spec_doc").and_then(Value::as_bool) {
            obj.insert("is_spec_doc".to_owned(), Value::Bool(is_spec_doc));
        }
        if let Some(spec) = metadata.get("spec").and_then(Value::as_str) {
            obj.insert("spec".to_owned(), Value::String(spec.to_owned()));
        }
        if file.role.is_archive() {
            obj.insert("archived".to_owned(), Value::Bool(true));
        }
        if let Some(rules) = metadata
            .get(NodeDetailKey::ARCH_RULES)
            .filter(|v| v.as_array().is_some_and(|a| !a.is_empty()))
        {
            obj.insert(NodeDetailKey::ARCH_RULES.to_owned(), rules.clone());
        }
    }
    nodes.push(Node {
        native_semantic: None,
        id: doc.doc_id.as_str().to_owned(),
        kind: crate::models::tags::NodeKind::Document,
        name: doc.section_title.clone(),
        qualname: doc.doc_id.as_str().to_owned(),
        path: doc.path.clone(),
        line,
        end_line,
        is_test: false,
        language: crate::models::tags::LanguageId::Markdown,
        generated: false,
        details,
    });
    let invariants = metadata["declared_invariants"]
        .as_array()
        .into_iter()
        .flatten();
    for invariant in invariants {
        let Some(name) = invariant["id"].as_str() else {
            continue;
        };
        let invariant_line = invariant["line"].as_u64().map_or(line, json_usize);
        nodes.push(Node {
            native_semantic: None,
            id: format!("invariant:{}:{invariant_line}:{name}", doc.path),
            kind: crate::models::tags::NodeKind::Invariant,
            name: name.to_owned(),
            qualname: format!("{}::{name}", doc.doc_id),
            path: doc.path.clone(),
            line: invariant_line,
            end_line: invariant_line,
            is_test: false,
            language: crate::models::tags::LanguageId::Markdown,
            generated: false,
            details: json!({
                "document_id": doc.doc_id,
                "rule": invariant["rule"],
                "status": metadata["status"],
            }),
        });
    }
}
