//! Dictionary-keyed graph-owned table copy from an attached overlay database (`ov`).
use anyhow::Result;
use rusqlite::Connection;
use std::collections::BTreeSet;

/// Copies only the 5 dictionary-keyed graph-owned tables for `affected` owners from `ov`.
pub(super) fn copy_graph_owned_tables(
    conn: &Connection,
    affected: &BTreeSet<String>,
) -> Result<()> {
    let affected_json = serde_json::to_string(affected)?;
    conn.execute_batch(
        r#"
INSERT OR IGNORE INTO path_dictionary(path) SELECT path FROM ov.path_dictionary;
INSERT OR IGNORE INTO coverage_evidence(evidence) SELECT evidence FROM ov.coverage_evidence;
INSERT OR IGNORE INTO coverage_expressions(expression) SELECT expression FROM ov.coverage_expressions;
INSERT OR IGNORE INTO coverage_reasons(reason_id, name) SELECT reason_id, name FROM ov.coverage_reasons;
"#,
    )?;
    conn.execute(
        r#"
INSERT OR REPLACE INTO edge_occurrences(owner_id, ordinal, src_hash, dst_hash, kind, line, evidence_id, confidence_id, in_loop)
SELECT mp.path_id, eo.ordinal, eo.src_hash, eo.dst_hash, eo.kind, eo.line, me.evidence_id, mc.evidence_id, eo.in_loop
FROM ov.edge_occurrences eo
JOIN ov.path_dictionary op ON op.path_id = eo.owner_id
JOIN ov.coverage_evidence oe ON oe.evidence_id = eo.evidence_id
JOIN ov.coverage_evidence oc ON oc.evidence_id = eo.confidence_id
JOIN path_dictionary mp ON mp.path = op.path
JOIN coverage_evidence me ON me.evidence = oe.evidence
JOIN coverage_evidence mc ON mc.evidence = oc.evidence
WHERE op.path IN (SELECT value FROM json_each(?1))"#,
        [&affected_json],
    )?;
    conn.execute(
        r#"
INSERT OR REPLACE INTO dependencies(owner_id, ordinal, target_hash, kind, symbol, resolution)
SELECT mp.path_id, d.ordinal, d.target_hash, d.kind, d.symbol, d.resolution
FROM ov.dependencies d
JOIN ov.path_dictionary op ON op.path_id = d.owner_id
JOIN path_dictionary mp ON mp.path = op.path
WHERE op.path IN (SELECT value FROM json_each(?1))"#,
        [&affected_json],
    )?;
    conn.execute(
        r#"
INSERT OR REPLACE INTO resolution_coverage(path_id, line, span, expression_id, status, evidence_id, reason_id, in_loop)
SELECT mp.path_id, rc.line, rc.span, mx.expression_id, rc.status, me.evidence_id, rc.reason_id, rc.in_loop
FROM ov.resolution_coverage rc
JOIN ov.path_dictionary op ON op.path_id = rc.path_id
JOIN ov.coverage_expressions ox ON ox.expression_id = rc.expression_id
JOIN ov.coverage_evidence oe ON oe.evidence_id = rc.evidence_id
JOIN path_dictionary mp ON mp.path = op.path
JOIN coverage_expressions mx ON mx.expression = ox.expression
JOIN coverage_evidence me ON me.evidence = oe.evidence
WHERE op.path IN (SELECT value FROM json_each(?1))"#,
        [&affected_json],
    )?;
    conn.execute(
        r#"
INSERT OR REPLACE INTO coverage_owner_language(path_id, line, span, expression_id, status, evidence_id, language)
SELECT mp.path_id, cl.line, cl.span, mx.expression_id, cl.status, me.evidence_id, cl.language
FROM ov.coverage_owner_language cl
JOIN ov.path_dictionary op ON op.path_id = cl.path_id
JOIN ov.coverage_expressions ox ON ox.expression_id = cl.expression_id
JOIN ov.coverage_evidence oe ON oe.evidence_id = cl.evidence_id
JOIN path_dictionary mp ON mp.path = op.path
JOIN coverage_expressions mx ON mx.expression = ox.expression
JOIN coverage_evidence me ON me.evidence = oe.evidence
WHERE op.path IN (SELECT value FROM json_each(?1))"#,
        [&affected_json],
    )?;
    conn.execute(
        r#"
INSERT OR REPLACE INTO coverage_language_counts(path_id, language, status, records)
SELECT mp.path_id, c.language, c.status, c.records
FROM ov.coverage_language_counts c
JOIN ov.path_dictionary op ON op.path_id = c.path_id
JOIN path_dictionary mp ON mp.path = op.path
WHERE op.path IN (SELECT value FROM json_each(?1))"#,
        [&affected_json],
    )?;
    Ok(())
}
