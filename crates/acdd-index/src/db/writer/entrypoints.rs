//! Persist effective entrypoint categories after graph resolution.

use crate::models::compact_graph::CompactGraph;
use crate::models::tags::{EdgeConfidence, EdgeKind, EntrypointCategory, NodeKind};
use crate::typed_facts::TypedFacts;
use anyhow::Result;
use rusqlite::{params, Connection};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Allocate the target set before graph changes so removed occurrences remain visible.
pub(super) fn prepare_candidates(
    conn: &Connection,
) -> Result<super::temp_table::TempTableGuard<'_>> {
    super::temp_table::TempTableGuard::new(
        conn,
        "entrypoint_candidates",
        "(node_hash INTEGER PRIMARY KEY) WITHOUT ROWID",
    )
}

/// Add targets of changed relationships and nodes replaced by a delta.
pub(super) fn add_delta_candidates(
    conn: &Connection,
    replace_files: &BTreeSet<String>,
) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO entrypoint_candidates SELECT dst_hash FROM changed_edge_keys WHERE kind IN ('handles','routes_to','dispatches','listens_to')",
        [],
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO entrypoint_candidates SELECT n.node_hash FROM nodes n JOIN path_dictionary p ON p.path_id=n.owner_path_id WHERE p.path IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(replace_files)?],
    )?;
    Ok(())
}

/// Registration node kinds whose `handles` edges make their target an entrypoint of the paired category.
const REGISTRATIONS: [(NodeKind, EntrypointCategory); 5] = [
    (NodeKind::MainRegistration, EntrypointCategory::Main),
    (NodeKind::Route, EntrypointCategory::HttpRoute),
    (NodeKind::ToolRegistration, EntrypointCategory::McpTool),
    (
        NodeKind::CliCommandRegistration,
        EntrypointCategory::CliCommand,
    ),
    (
        NodeKind::EventHandlerRegistration,
        EntrypointCategory::EventHandler,
    ),
];

fn registration_category(kind: &str) -> Option<EntrypointCategory> {
    REGISTRATIONS
        .iter()
        .find(|(registration, _)| registration.as_str() == kind)
        .map(|&(_, category)| category)
}

pub(super) fn rank(category: &str) -> Option<i64> {
    EntrypointCategory::parse(category).map(EntrypointCategory::rank)
}

pub(super) fn category(rank: i64) -> Option<&'static str> {
    EntrypointCategory::from_rank(rank).map(EntrypointCategory::as_str)
}

/// Effective category: the strongest of the node's intrinsic base and its exact graph registration.
pub(crate) fn effective_category(
    entrypoint_base: Option<&Value>,
    graph_rank: Option<i64>,
) -> Option<&'static str> {
    entrypoint_base
        .and_then(Value::as_str)
        .and_then(rank)
        .into_iter()
        .chain(graph_rank)
        .min()
        .and_then(category)
}

/// Resolve graph categories before cold node insertion, using exact occurrences.
pub(crate) fn cold_ranks<'a>(
    graph: &'a CompactGraph,
    facts: &BTreeMap<String, TypedFacts>,
) -> hashbrown::HashMap<&'a str, Option<i64>> {
    let sources: hashbrown::HashMap<&str, EntrypointCategory> = facts
        .values()
        .flat_map(|file| {
            file.nodes.iter().filter_map(|node| {
                Some((node.id.as_str(), registration_category(node.kind.as_str())?))
            })
        })
        .collect();
    let mut ranks: hashbrown::HashMap<&str, Option<i64>> = hashbrown::HashMap::new();
    for edge in &graph.edges {
        if !matches!(
            edge.kind.as_str(),
            "handles" | "routes_to" | "dispatches" | "listens_to"
        ) {
            continue;
        }
        let current = ranks.entry(edge.dst.as_ref()).or_insert(None);
        if edge.confidence.as_str() != "exact" {
            continue;
        }
        let rank = match edge.kind.as_str() {
            "routes_to" => Some(EntrypointCategory::HttpRoute.rank()),
            "dispatches" | "listens_to" => Some(EntrypointCategory::EventHandler.rank()),
            "handles" => sources
                .get(edge.src.as_ref())
                .copied()
                .map(EntrypointCategory::rank),
            _ => None,
        };
        if let Some(rank) = rank {
            *current = Some(current.map_or(rank, |existing| existing.min(rank)));
        }
    }
    ranks
}

/// Recompute effective categories from intrinsic facts and all current exact graph occurrences.
///
/// Returns only node owners whose serialized navigation details actually changed.
pub(super) fn project(conn: &Connection) -> Result<BTreeSet<String>> {
    let _rank_table = super::temp_table::TempTableGuard::new(
        conn,
        "entrypoint_graph_rank",
        "(node_hash INTEGER PRIMARY KEY, rank INTEGER NOT NULL) WITHOUT ROWID",
    )?;
    let (handles, exact) = (EdgeKind::Handles.as_str(), EdgeConfidence::Exact.as_str());
    let (route, event) = (
        EntrypointCategory::HttpRoute.rank(),
        EntrypointCategory::EventHandler.rank(),
    );
    let registration_rank = REGISTRATIONS
        .iter()
        .map(|(kind, category)| format!("WHEN '{}' THEN {}", kind.as_str(), category.rank()))
        .collect::<Vec<_>>()
        .join(" ");
    let registration_kinds = REGISTRATIONS
        .iter()
        .map(|(kind, _)| format!("'{}'", kind.as_str()))
        .collect::<Vec<_>>()
        .join(",");
    let statement = format!("INSERT INTO entrypoint_graph_rank SELECT edge.dst_hash,min(CASE edge.kind WHEN 'routes_to' THEN {route} WHEN 'dispatches' THEN {event} WHEN 'listens_to' THEN {event} ELSE CASE source.kind {registration_rank} END END) FROM entrypoint_candidates candidate JOIN edges edge ON edge.dst_hash=candidate.node_hash AND edge.kind IN ('{handles}','routes_to','dispatches','listens_to') JOIN nodes source ON source.node_hash=edge.src_hash WHERE (edge.kind IN ('routes_to','dispatches','listens_to') OR (edge.kind='{handles}' AND source.kind IN ({registration_kinds}))) AND EXISTS (SELECT 1 FROM edge_occurrences occurrence JOIN coverage_evidence confidence ON confidence.evidence_id=occurrence.confidence_id WHERE occurrence.src_hash=edge.src_hash AND occurrence.dst_hash=edge.dst_hash AND occurrence.kind=edge.kind AND confidence.evidence='{exact}') GROUP BY edge.dst_hash");
    conn.execute(&statement, [])?;
    let mut statement = conn.prepare(
        "SELECT n.node_hash,n.details,p.path,graph.rank,n.id
         FROM entrypoint_candidates candidate
         JOIN nodes n ON n.node_hash=candidate.node_hash
         JOIN path_dictionary p ON p.path_id=n.owner_path_id
         LEFT JOIN entrypoint_graph_rank graph ON graph.node_hash=n.node_hash
         ORDER BY n.node_hash",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(statement);
    let mut owners = BTreeSet::new();
    let mut intrinsic_by_owner = BTreeMap::new();
    let mut update = conn.prepare_cached("UPDATE nodes SET details=?1 WHERE node_hash=?2")?;
    for (hash, original, owner, graph_rank, id) in rows {
        let details: Value = serde_json::from_str(&original)?;
        let intrinsic = {
            if !intrinsic_by_owner.contains_key(&owner) {
                let blob: Vec<u8> = conn.query_row(
                    "SELECT facts_blob FROM local_facts WHERE path=?1",
                    [&owner],
                    |row| row.get(0),
                )?;
                let facts = crate::typed_facts::decode_facts(&blob)?;
                let ranks: hashbrown::HashMap<String, i64> = facts
                    .facts
                    .nodes
                    .into_iter()
                    .filter_map(|node| {
                        node.detail_get(crate::models::details::NodeDetailKey::ENTRYPOINT_BASE)
                            .and_then(Value::as_str)
                            .and_then(rank)
                            .map(|value| (node.id, value))
                    })
                    .collect();
                intrinsic_by_owner.insert(owner.clone(), ranks);
            }
            intrinsic_by_owner
                .get(&owner)
                .and_then(|ranks| ranks.get(&id))
                .copied()
        };
        let category = intrinsic
            .into_iter()
            .chain(graph_rank)
            .min()
            .and_then(category);
        if details.get("entrypoint").and_then(Value::as_str) == category {
            continue;
        }
        // Preserve the original serialized key order: commitments hash exact bytes,
        // so reserializing the whole Value would make removal differ from a cold build.
        let encoded: String = if let Some(category) = category {
            if details.is_object() {
                conn.query_row(
                    "SELECT json_set(?1,'$.entrypoint',?2)",
                    params![original, category],
                    |row| row.get(0),
                )?
            } else {
                conn.query_row(
                    "SELECT json_set('{}','$.entrypoint_original_json',?1,'$.entrypoint',?2)",
                    params![original, category],
                    |row| row.get(0),
                )?
            }
        } else if let Some(previous) = details.as_object().and_then(|object| {
            (object.len() == 2)
                .then(|| {
                    object
                        .get("entrypoint_original_json")
                        .and_then(Value::as_str)
                })
                .flatten()
        }) {
            previous.to_owned()
        } else {
            conn.query_row(
                "SELECT json_remove(?1,'$.entrypoint')",
                [&original],
                |row| row.get(0),
            )?
        };
        if encoded != original {
            update.execute(params![encoded, hash])?;
            owners.insert(owner);
        }
    }
    Ok(owners)
}
