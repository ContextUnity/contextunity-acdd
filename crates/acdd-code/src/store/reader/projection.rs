//! SQL column-projection fragments for node, doc, edge, and coverage rows.

use acdd_core::response::Detail;

/// Formats standard SQL projection columns for nodes with dictionary path.
pub(crate) fn nodes(alias: &str, detail: Detail) -> String {
    nodes_with_path(
        alias,
        detail,
        &format!("(SELECT path FROM path_dictionary WHERE path_id={alias}.path_id)"),
    )
}

/// Formats SQL projection columns for nodes with a custom path expression.
pub(crate) fn nodes_with_path(alias: &str, detail: Detail, path_expression: &str) -> String {
    let path = format!("{path_expression} AS path");
    if detail == Detail::Full {
        format!(
            "{alias}.node_id,{alias}.id,{alias}.kind,{alias}.name,{alias}.qualname,{alias}.path_id,{path},{alias}.line,{alias}.end_line,{alias}.is_test,{alias}.language,{alias}.generated,{alias}.details,{alias}.node_hash,{alias}.owner_path_id"
        )
    } else {
        format!(
            "{alias}.id,{alias}.kind,{alias}.name,{alias}.qualname,{path},{alias}.line,{alias}.end_line,{alias}.language"
        )
    }
}

pub(crate) fn docs(alias: &str, detail: Detail) -> String {
    columns(
        alias,
        detail,
        &[
            "doc_id",
            "path",
            "section_title",
            "doc_type",
            "size",
            "is_invariant",
        ],
    )
}

pub(crate) fn edges(alias: &str, detail: Detail) -> String {
    let src = format!("(SELECT id FROM nodes WHERE node_hash={alias}.src_hash) AS src_public_id");
    let dst = format!("(SELECT id FROM nodes WHERE node_hash={alias}.dst_hash) AS dst_public_id");
    let path = format!("(SELECT path FROM path_dictionary WHERE path_id={alias}.path_id) AS path");
    let confidence = format!(
        "(SELECT evidence FROM coverage_evidence WHERE evidence_id={alias}.confidence_id) AS confidence"
    );
    if detail == Detail::Full {
        let evidence = format!(
            "(SELECT evidence FROM coverage_evidence WHERE evidence_id={alias}.evidence_id) AS evidence"
        );
        format!(
            "{src},{dst},{alias}.kind,{path},{alias}.line,{evidence},{confidence},{alias}.occurrence_count"
        )
    } else {
        format!(
            "{src},{dst},{alias}.kind,{path},{alias}.line,{confidence},{alias}.occurrence_count"
        )
    }
}

pub(crate) fn coverage(alias: &str, detail: Detail) -> String {
    let expression = format!(
        "(SELECT expression FROM coverage_expressions WHERE expression_id={alias}.expression_id) AS expression"
    );
    if detail == Detail::Full {
        format!(
            "(SELECT path FROM path_dictionary WHERE path_id={alias}.path_id) AS path,{alias}.line,{alias}.span,{expression},{alias}.status,(SELECT evidence FROM coverage_evidence WHERE evidence_id={alias}.evidence_id) AS evidence"
        )
    } else {
        format!("{alias}.line,{expression},{alias}.status")
    }
}

pub(crate) fn parse_json_string_vec(raw: Option<String>) -> Vec<String> {
    raw.and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default()
}

fn columns(alias: &str, detail: Detail, names: &[&str]) -> String {
    if detail == Detail::Full {
        format!("{alias}.*")
    } else {
        names
            .iter()
            .map(|name| format!("{alias}.{name}"))
            .collect::<Vec<_>>()
            .join(",")
    }
}
