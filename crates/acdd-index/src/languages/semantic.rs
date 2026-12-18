//! Strict storage adapter for facts shared by existing language and linker owners.
use crate::models::Node;

pub use super::manifests::semantic::EffectiveSemanticRule;
pub(crate) use super::manifests::semantic::{SemanticRelation, SemanticTarget};

pub(crate) use crate::semantic::{SemanticFact, SemanticFactRole, SemanticIdentity};

/// Decodes semantic facts stored in node details.
pub(crate) fn decode(node: &Node) -> anyhow::Result<Vec<SemanticFact>> {
    match node.detail_get(crate::models::details::NodeDetailKey::SEMANTIC_FACTS) {
        None => Ok(Vec::new()),
        Some(value) => Ok(serde_json::from_value(value.clone())?),
    }
}
