//! Pure CPU preparation helpers for delta catalog storage rows and commitment leaves.

use super::ingest::append_node_search_text;
use super::payload_store::{NodeDocumentation, PackedStrings, PreparedCatalogStorage};
use super::{node_domain, seal};
use crate::models::{FileEntry, NodeDetailKey};
use crate::typed_facts::TypedFacts;
use anyhow::{Context, Result};
use serde_json::Value;

/// Computes the deterministic commitment leaf entry for a file's compressed local facts blob.
pub(crate) fn local_facts_leaf(file: &FileEntry, facts_blob: &[u8]) -> (String, String) {
    node_domain::local_facts_leaf(
        &file.path,
        &file.digest,
        &file.language,
        file.role.is_test(),
        facts_blob,
    )
}

fn non_empty_detail(value: &Value) -> bool {
    !value.is_null()
        && !value.as_str().is_some_and(str::is_empty)
        && !value.as_array().is_some_and(Vec::is_empty)
}

/// Prepares delta catalog storage rows for a file using extracted typed facts.
pub(crate) fn prepare_catalog_storage_with_facts(
    file: &FileEntry,
    facts: &TypedFacts,
) -> Result<PreparedCatalogStorage> {
    let mut search_texts = PackedStrings::default();
    let mut node_docs = Vec::new();
    for (index, node) in facts.nodes.iter().enumerate() {
        search_texts.append_with(|buf| append_node_search_text(buf, node, facts))?;
        if let Some(details) = node.details.as_object() {
            let doc = details
                .get(NodeDetailKey::DOC)
                .filter(|value| non_empty_detail(value))
                .cloned();
            let docstring = details
                .get(NodeDetailKey::DOCSTRING)
                .filter(|value| non_empty_detail(value))
                .cloned();
            if doc.is_some() || docstring.is_some() {
                node_docs.push(NodeDocumentation {
                    index: u32::try_from(index).context("node index exceeds u32")?,
                    doc,
                    docstring,
                });
            }
        }
    }
    let doc_bodies = facts
        .docs
        .iter()
        .map(|doc| (doc.content.clone(), doc.invariants.clone()))
        .collect();
    let reference_keys = facts
        .reference_keys()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let leaves = seal::file_domain_leaves(file, facts, &reference_keys)?
        .into_iter()
        .map(|(domain, leaves)| (domain.as_str().to_owned(), leaves))
        .collect();
    Ok(PreparedCatalogStorage {
        node_docs,
        doc_bodies,
        search_texts,
        reference_keys,
        leaves,
    })
}
