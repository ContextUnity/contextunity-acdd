//! Symbol inspection, explanation, search, source previews, and test discovery queries.

mod inspect;
mod preview;
mod search;
mod signatures;
mod types;

#[cfg(any(test, feature = "test-support"))]
pub use inspect::inspect_with_path_options;
pub(crate) use inspect::{
    explain_paged_response, inspect_paged_response, inspect_with_path_options_inner,
};
pub use inspect::{explain_with_path_options, snippet_paged_with_response_budget};
pub(crate) use preview::source_preview_with_previous;
#[cfg(any(test, feature = "test-support"))]
pub use search::search_results_with_navigation;
#[cfg(any(test, feature = "test-support"))]
pub use search::search_with_options;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) use search::search_with_options;
pub(crate) use search::{normalize_search_path, search_code_with_navigation};
pub use search::{search_signature_hits, SearchSignatureHit};
pub use signatures::{changed_public_signatures, normalize_sig};
#[cfg(any(test, feature = "test-support"))]
pub use types::SearchNodesResult;
pub use types::{
    FederatedSearch, InspectOptions, SearchOptions, SearchScope, SymbolExplainOptions,
    SymbolSnippet,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{
        commitments::{write_metadata, MetadataKey},
        reader::{self, ExplainDirection},
        schema::initialize_code_map_schema,
    };
    use acdd_core::response::{
        CoverageOptions, Detail, QueryOptions, ResponsePolicy, SourceOptions,
    };
    use rusqlite::Connection;
    use std::path::Path;

    #[test]
    fn explain_options_compose_direction_and_search_filters_work_in_memory() {
        let conn = Connection::open_in_memory().unwrap();
        initialize_code_map_schema(&conn).unwrap();
        write_metadata(&conn, MetadataKey::OutputRoot, "gen1").unwrap();
        conn.execute(
            "INSERT INTO path_dictionary(path_id, path) VALUES (1, 'src/lib.rs')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO coverage_evidence(evidence_id, evidence) VALUES (1, 'exact')",
            [],
        )
        .unwrap();
        let h_a = crate::models::stable_hash64("fn:src/lib.rs:1:alpha");
        let h_b = crate::models::stable_hash64("fn:src/lib.rs:5:beta");
        conn.execute(
            "INSERT INTO nodes(node_hash, id, kind, name, qualname, path_id, owner_path_id, line, end_line, language, generated, details, is_test)
             VALUES (?1,'fn:src/lib.rs:1:alpha','function','alpha','lib.alpha',1,1,1,3,'rust',0,'{\"signature\":\"fn alpha()\"}',0),
                    (?2,'fn:src/lib.rs:5:beta','function','beta','lib.beta',1,1,5,7,'rust',0,'{\"signature\":\"fn beta()\"}',0)",
            rusqlite::params![h_a, h_b],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO edges(src_hash, dst_hash, kind, path_id, line, evidence_id, confidence_id, occurrence_count)
             VALUES (?1, ?2, 'calls', 1, 2, 1, 1, 1)",
            rusqlite::params![h_a, h_b],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO node_search(rowid, search_text)
             VALUES (?1, 'alpha lib.alpha src/lib.rs'),
                    (?2, 'beta lib.beta src/lib.rs')",
            rusqlite::params![h_a, h_b],
        )
        .unwrap();

        let page = QueryOptions::resolve(
            &ResponsePolicy::default(),
            Some(10),
            0,
            Some(Detail::Compact),
            None,
        )
        .unwrap();
        let source =
            SourceOptions::resolve(&ResponsePolicy::default(), Some(false), None, None, 0).unwrap();

        let explained = explain_with_path_options(
            &conn,
            Path::new("."),
            "alpha",
            Some("src/lib.rs"),
            &SymbolExplainOptions {
                explain: reader::ExplainOptions {
                    direction: ExplainDirection::Outgoing,
                    show_doc: false,
                    page: &page,
                },
                source: &source,
                coverage: CoverageOptions::default(),
            },
        )
        .unwrap();
        assert_eq!(explained.node.name, "alpha");
        assert_eq!(
            explained.direction,
            acdd_core::ports::code_client::nav::CodeExplainDirection::Outgoing
        );
        match &explained.outgoing {
            acdd_core::ports::code_client::nav::ExplainRelationView::Paged(edges) => {
                assert_eq!(edges.total, 1);
            }
            other => panic!("expected paged outgoing edges, got {other:?}"),
        }
        match &explained.incoming {
            acdd_core::ports::code_client::nav::ExplainRelationView::Omitted(omitted) => {
                assert!(omitted.omitted);
            }
            other => panic!("expected omitted incoming edges, got {other:?}"),
        }

        let searched = search_with_options(
            &conn,
            "alpha",
            &SearchOptions {
                kind: Some("function"),
                classification: None,
                path: Some("file://./src"),
                include_docs: false,
                exact: true,
                page: &page,
            },
        )
        .unwrap();
        assert_eq!(searched.nodes.total, 1);
        assert_eq!(searched.nodes.items[0].name.as_deref(), Some("alpha"));
    }
}
