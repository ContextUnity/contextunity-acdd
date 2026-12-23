#![cfg(feature = "lang-python")]
use acdd_index::semantic::types::{
    model::{ValueExpr, ValueFlowFacts},
    primitives::TypeExpr,
};
use acdd_index::{ast, db::commitments};
pub(crate) mod linker {
    pub(crate) fn link(
        all: &std::collections::BTreeMap<String, acdd_index::models::Facts>,
    ) -> acdd_index::models::Graph {
        crate::common::link_facts(all)
    }
}
use std::collections::BTreeMap;

use crate::common::Workspace;

fn build_workspace(files: &[(&str, &str)]) -> (Workspace, rusqlite::Connection) {
    let workspace = Workspace::new();
    for (path, source) in files {
        workspace.write(path, source);
    }
    workspace.build();
    let connection = workspace.open();
    (workspace, connection)
}

fn receiver_snapshot() -> rusqlite::Connection {
    use crate::common::sqlite::PersistedSnapshot;
    static SNAPSHOT: std::sync::OnceLock<PersistedSnapshot> = std::sync::OnceLock::new();
    SNAPSHOT
        .get_or_init(|| {
            let files: Vec<_> = bindings::PERSISTED_FILES
                .iter()
                .chain(branch_joins::PERSISTED_FILES)
                .chain(class_members::PERSISTED_FILES)
                .copied()
                .collect();
            let (_workspace, db) = build_workspace(&files);
            PersistedSnapshot::from_connection(&db)
        })
        .open()
}

fn persisted_coverage(
    db: &rusqlite::Connection,
    path: &str,
    expression: &str,
) -> Vec<(String, String)> {
    let mut statement = db
        .prepare(&format!(
            "SELECT CASE WHEN coverage.reason_id={} THEN 'unresolved' ELSE coverage.status END, evidence.evidence \
             FROM resolution_coverage AS coverage \
             JOIN path_dictionary AS paths ON paths.path_id = coverage.path_id \
             JOIN coverage_expressions AS expressions ON expressions.expression_id = coverage.expression_id \
             JOIN coverage_evidence AS evidence ON evidence.evidence_id = coverage.evidence_id \
             WHERE paths.path = ?1 AND expressions.expression = ?2 \
             ORDER BY coverage.line, coverage.status",
            acdd_core::contracts::facts::UnresolvedReason::NoWorkspaceMethod.id()
        ))
        .unwrap();
    statement
        .query_map([path, expression], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn persisted_edge(
    db: &rusqlite::Connection,
    owner_path: &str,
    kind: &str,
    expression: &str,
    target_path: &str,
    target_qualname: &str,
) -> bool {
    db.query_row(
        "SELECT EXISTS( \
         SELECT 1 FROM edge_occurrences AS occurrence \
         JOIN path_dictionary AS owner ON owner.path_id = occurrence.owner_id \
         JOIN coverage_evidence AS evidence ON evidence.evidence_id = occurrence.evidence_id \
         JOIN nodes AS target ON target.node_hash = occurrence.dst_hash \
         WHERE owner.path = ?1 AND occurrence.kind = ?2 AND evidence.evidence = ?3 \
         AND (SELECT path FROM path_dictionary WHERE path_id=target.path_id) = ?4 AND target.qualname = ?5)",
        rusqlite::params![owner_path, kind, expression, target_path, target_qualname],
        |row| row.get(0),
    )
    .unwrap()
}

fn persisted_edge_provenance(
    db: &rusqlite::Connection,
    owner_path: &str,
    expression: &str,
) -> Vec<(String, String, String, String)> {
    let mut statement = db
        .prepare(
            "SELECT occurrence.kind, evidence.evidence, target.qualname, confidence.evidence \
             FROM edge_occurrences AS occurrence \
             JOIN path_dictionary AS owner ON owner.path_id = occurrence.owner_id \
             JOIN coverage_evidence AS evidence ON evidence.evidence_id = occurrence.evidence_id \
             JOIN coverage_evidence AS confidence ON confidence.evidence_id = occurrence.confidence_id \
             JOIN nodes AS target ON target.node_hash = occurrence.dst_hash \
             WHERE owner.path = ?1 AND evidence.evidence = ?2 \
             ORDER BY occurrence.kind, target.qualname",
        )
        .unwrap();
    statement
        .query_map([owner_path, expression], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

mod bindings;
mod branch_joins;
mod builtin_members;
mod c3_mro;
mod class_members;
mod collections;
mod external_api;
mod external_provenance;
mod factories;
mod fields;
mod return_boundaries;

/// Authority outcome of a linked row: an `external` row with an empty compact subject is typed
/// `NoWorkspaceMethod` (no provider claim) and reads as `unresolved`.
fn outcome(coverage: &acdd_index::models::types::Coverage) -> &str {
    if coverage.status == "external" && coverage.evidence.is_empty() {
        "unresolved"
    } else {
        &coverage.status
    }
}

fn persisted_reason(db: &rusqlite::Connection, path: &str, expression: &str) -> String {
    db.query_row(
        "SELECT reasons.name FROM resolution_coverage AS coverage \
         JOIN path_dictionary AS paths ON paths.path_id = coverage.path_id \
         JOIN coverage_reasons AS reasons ON reasons.reason_id = coverage.reason_id \
         JOIN coverage_expressions AS expressions ON expressions.expression_id = coverage.expression_id \
         WHERE paths.path = ?1 AND expressions.expression = ?2",
        [path, expression],
        |row| row.get(0),
    )
    .unwrap()
}
