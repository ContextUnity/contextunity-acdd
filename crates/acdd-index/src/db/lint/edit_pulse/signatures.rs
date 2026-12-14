//! Public signature diff detection and batched external caller / covering test lookup.

use super::super::types::is_test_line;
use super::types::{EditPulseFinding, LiveCodeFile, PRIORITY_SIGNATURE_CHANGED};
use crate::models::{
    details::{NodeDetailFlags, NodeDetailKey},
    tags::{EdgeKind, NodeKind},
    Facts, Node,
};
use crate::typed_facts::TypedFacts;
use acdd_core::contracts::facts::TestRole;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::BTreeMap;

const MAX_EXTERNAL_CALLERS: usize = 5;
const MAX_COVERING_TESTS: usize = 3;

/// Whitespace-normalized signature text compared by the public-signature diff.
pub fn normalize_sig(sig: &str) -> String {
    sig.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Canonical public non-test callables of a file: the surface the public-signature diff compares.
pub fn public_callable_nodes<'a, 'b>(
    facts: &'a Facts,
    file_is_test: bool,
    test_spans: &'b [(usize, usize)],
) -> impl Iterator<Item = &'a Node> + use<'a, 'b> {
    facts.nodes.iter().filter(move |node| {
        matches!(node.kind, NodeKind::Function | NodeKind::Method)
            && !node.is_test
            && !is_test_line(test_spans, file_is_test, node.line)
            && NodeDetailFlags::from_value(&node.details).is_public
    })
}

/// Public callables of `rel` keyed by `(kind, qualname)`; overloads keep one entry each.
fn signature_surface<'a>(
    rel: &str,
    typed: &'a TypedFacts,
) -> BTreeMap<(&'a str, &'a str), Vec<(String, &'a Node)>> {
    let (file_is_test, test_spans) = super::compute_test_scope(rel, typed);
    let mut surface: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for node in public_callable_nodes(&typed.facts, file_is_test, &test_spans) {
        let sig = node
            .detail_str(NodeDetailKey::SIGNATURE)
            .unwrap_or_default();
        surface
            .entry((node.kind.as_str(), node.qualname.as_str()))
            .or_default()
            .push((normalize_sig(sig), node));
    }
    surface
}

/// The one public-signature diff shared by edit pulse and the host signature-scope check:
/// baseline public callables whose whitespace-normalized signature no live overload keeps,
/// paired with the line to report (the new live overload, else the baseline line).
pub fn changed_public_signatures<'a>(
    rel: &str,
    base: &'a TypedFacts,
    live: &TypedFacts,
) -> Vec<(&'a Node, usize)> {
    let live_surface = signature_surface(rel, live);
    let mut changed = Vec::new();
    for (key, overloads) in signature_surface(rel, base) {
        let live_overloads = live_surface.get(&key).map_or(&[][..], Vec::as_slice);
        let kept = |sig: &String, side: &[(String, &Node)]| side.iter().any(|(s, _)| s == sig);
        let mut new_lines: Vec<usize> = live_overloads
            .iter()
            .filter(|(sig, _)| !kept(sig, &overloads))
            .map(|(_, node)| node.line)
            .collect();
        let removed: Vec<&Node> = overloads
            .iter()
            .filter(|(sig, _)| !kept(sig, live_overloads))
            .map(|(_, node)| *node)
            .collect();
        // Each new overload anchors one removed signature. Same-line pairs go first, so the
        // remaining removed lines and new lines are disjoint and every report line is distinct.
        let mut lines: Vec<Option<usize>> = removed
            .iter()
            .map(|node| {
                let slot = new_lines.iter().position(|&line| line == node.line);
                slot.map(|i| new_lines.remove(i))
            })
            .collect();
        for (node, line) in removed.into_iter().zip(&mut lines) {
            let line = line.get_or_insert_with(|| {
                if new_lines.is_empty() {
                    node.line
                } else {
                    new_lines.remove(0)
                }
            });
            changed.push((node, *line));
        }
    }
    changed
}

struct ChangedSignature<'a> {
    path: &'a str,
    qualname: &'a str,
    line: usize,
}

pub(super) fn evaluate_signature_changes(
    conn: Option<&Connection>,
    pairs: &[(&LiveCodeFile, &TypedFacts)],
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    let mut changed: Vec<ChangedSignature<'_>> = Vec::new();
    for &(live, base) in pairs {
        changed.extend(
            changed_public_signatures(&live.path, base, &live.typed)
                .into_iter()
                .map(|(node, line)| ChangedSignature {
                    path: &live.path,
                    qualname: &node.qualname,
                    line,
                }),
        );
    }
    if changed.is_empty() {
        return Ok(());
    }

    let mut callers_by_target: BTreeMap<(&str, &str), Vec<String>> = BTreeMap::new();
    let mut tests_by_target: BTreeMap<(&str, &str), Vec<String>> = BTreeMap::new();
    if let Some(conn) = conn {
        let req_json = serde_json::to_string(
            &changed
                .iter()
                .map(|c| (c.path, c.qualname))
                .collect::<Vec<_>>(),
        )?;
        let mut stmt = conn.prepare(&format!(
            "WITH RECURSIVE
             req_targets AS (
                 SELECT DISTINCT
                     json_extract(r.value, '$[0]') AS target_path,
                     json_extract(r.value, '$[1]') AS target_qualname,
                     target.node_hash AS target_hash,
                     target.path_id AS target_path_id
                 FROM json_each(?1) r
                 JOIN path_dictionary tp ON tp.path = json_extract(r.value, '$[0]')
                 JOIN nodes target ON target.path_id = tp.path_id
                   AND target.qualname = json_extract(r.value, '$[1]')
                   AND target.kind IN ('function', 'method')
             ),
             direct_ext_callers AS (
                 SELECT DISTINCT
                     rt.target_path,
                     rt.target_qualname,
                     cp.path || ':' || caller.qualname AS item_label,
                     0 AS sort_depth
                 FROM req_targets rt
                 JOIN edges e ON e.dst_hash = rt.target_hash
                   AND e.kind IN ({direct})
                 JOIN nodes caller ON caller.node_hash = e.src_hash AND caller.is_test = 0
                 JOIN path_dictionary cp ON cp.path_id = caller.path_id
                 WHERE caller.path_id != rt.target_path_id
             ),
             inbound_walk(target_path, target_qualname, node_hash, depth) AS (
                 SELECT rt.target_path, rt.target_qualname, rt.target_hash, 0
                 FROM req_targets rt
                 UNION
                 SELECT w.target_path, w.target_qualname, e.src_hash, w.depth + 1
                 FROM inbound_walk w
                 JOIN edges e ON e.dst_hash = w.node_hash AND e.kind IN ({walk})
                 WHERE w.depth < 6
             ),
             covering AS (
                 SELECT
                     w.target_path,
                     w.target_qualname,
                     tp.path || ':' || tc.name AS item_label,
                     MIN(w.depth) AS sort_depth
                 FROM inbound_walk w
                 JOIN nodes tc ON tc.node_hash = w.node_hash
                 JOIN path_dictionary tp ON tp.path_id = tc.path_id
                 WHERE w.depth > 0
                   AND tc.is_test = 1
                   AND json_extract(tc.details, '$.test_role') = '{test_case}'
                 GROUP BY w.target_path, w.target_qualname, item_label
             )
             SELECT 'caller' AS kind, target_path, target_qualname, item_label, sort_depth FROM direct_ext_callers
             UNION ALL
             SELECT 'test' AS kind, target_path, target_qualname, item_label, sort_depth FROM covering
            ORDER BY target_path, target_qualname, kind, sort_depth, item_label",
            test_case = TestRole::TestCase,
            direct = [EdgeKind::Calls, EdgeKind::PossibleCalls, EdgeKind::Imports, EdgeKind::Implements, EdgeKind::Overrides].map(|k| format!("'{k}'")).join(", "),
            walk = [EdgeKind::Calls, EdgeKind::PossibleCalls].map(|k| format!("'{k}'")).join(", "),
        ))?;
        let rows = stmt.query_map([&req_json], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (kind, target_path, target_qualname, label) = row?;
            for c in &changed {
                if c.path == target_path && c.qualname == target_qualname {
                    let key = (c.path, c.qualname);
                    if kind == "caller" {
                        let list = callers_by_target.entry(key).or_default();
                        if list.len() < MAX_EXTERNAL_CALLERS && !list.contains(&label) {
                            list.push(label.clone());
                        }
                    } else {
                        let list = tests_by_target.entry(key).or_default();
                        if list.len() < MAX_COVERING_TESTS && !list.contains(&label) {
                            list.push(label.clone());
                        }
                    }
                }
            }
        }
    }

    for item in changed {
        let key = (item.path, item.qualname);
        let external_callers = callers_by_target.get(&key).cloned().unwrap_or_default();
        let covering_tests = tests_by_target.get(&key).cloned().unwrap_or_default();
        let mut message = format!("public signature changed for `{}`", item.qualname);
        if !external_callers.is_empty() {
            message.push_str(&format!(
                "; {} external_callers: [{}]",
                external_callers.len(),
                external_callers.join(", ")
            ));
        }
        if !covering_tests.is_empty() {
            message.push_str(&format!(
                "; {} covering_tests: [{}]",
                covering_tests.len(),
                covering_tests.join(", ")
            ));
        }
        out.push(EditPulseFinding {
            priority: PRIORITY_SIGNATURE_CHANGED,
            kind: "signature_changed".to_owned(),
            path: item.path.to_owned(),
            line: item.line.max(1),
            message,
            external_callers,
            covering_tests,
        });
    }
    Ok(())
}
