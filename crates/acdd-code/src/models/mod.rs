pub mod compact_graph;
pub mod details;
pub mod facts;
pub mod interner;
pub(crate) mod navigation;
pub mod node_id;
pub mod semantic;
pub mod tags;
pub mod types;

pub use details::{NodeDetailFlags, NodeDetailKey};
pub use facts::{Facts, FactsLookup};
pub use node_id::{NodeId, RuleIdRef, SymbolNodeId, SymbolNodeIdRef};
pub use types::{
    stable_hash64, CallableFingerprints, Diagnostic, DocSection, Edge, FileEntry, Graph, Node,
    ReceiverHint, Reference, SourceSnapshotMismatch, StatementFingerprint, INDEX_SEMANTICS_VERSION,
};

/// Converts a persisted SQLite `INTEGER` line, column, or count to `usize`, raising negative
/// sentinels and smaller values to `min` and saturating on targets narrower than 64 bits.
pub(crate) fn sql_usize(value: i64, min: usize) -> usize {
    usize::try_from(value).map_or(if value < 0 { min } else { usize::MAX }, |v| v.max(min))
}

/// Converts a serialized JSON `u64` line or column to `usize`, saturating on 32-bit targets.
pub(crate) fn json_usize(value: u64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::tags::{EdgeKind, LanguageId};
    use super::NodeDetailKey;

    #[test]
    fn wire_tags_and_detail_keys_roundtrip_expected_constants() {
        for (variant, wire) in [
            (LanguageId::Bash, "bash"),
            (LanguageId::Css, "css"),
            (LanguageId::Json, "json"),
        ] {
            assert_eq!(
                (variant.as_str(), LanguageId::parse(wire)),
                (wire, Some(variant))
            );
            assert!(LanguageId::ALL.contains(&variant) && LanguageId::WIRE_NAMES.contains(&wire));
        }
        for (variant, wire) in [
            (EdgeKind::Governs, "governs"),
            (EdgeKind::Documents, "documents"),
            (EdgeKind::ReferencesDoc, "references_doc"),
            (EdgeKind::Overrides, "overrides"),
            (EdgeKind::Extends, "extends"),
        ] {
            assert_eq!(
                (variant.as_str(), EdgeKind::parse(wire)),
                (wire, Some(variant))
            );
            assert!(EdgeKind::ALL.contains(&variant));
        }
        assert_eq!(EdgeKind::parse("nonexistent_edge_kind"), None);
        assert_eq!(NodeDetailKey::parse("visibility"), None);
        for (actual, expected) in [
            (NodeDetailKey::SIGNATURE, "signature"),
            (NodeDetailKey::DOC, "doc"),
            (NodeDetailKey::PARAMS, "params"),
            (NodeDetailKey::ASYNC, "async"),
            (NodeDetailKey::DEFAULT_EXPORT, "default_export"),
            (NodeDetailKey::RETURN_TYPE, "return_type"),
            (NodeDetailKey::RULE, "rule"),
        ] {
            assert_eq!(actual, expected);
            assert_eq!(
                NodeDetailKey::parse(expected).map(NodeDetailKey::as_str),
                Some(expected)
            );
        }
    }
}
