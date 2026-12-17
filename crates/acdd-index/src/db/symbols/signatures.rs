//! Public callable signature surface and the one baseline-vs-live public-signature diff.

use crate::db::test_scope::compute_test_scope;
use crate::models::{
    details::{NodeDetailFlags, NodeDetailKey},
    tags::NodeKind,
    Facts, Node,
};
use crate::typed_facts::TypedFacts;
use acdd_core::file_roles::is_test_line;
use std::collections::BTreeMap;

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

/// Public callables keyed by `(kind, qualname)`; overloads keep one entry each.
fn signature_surface(typed: &TypedFacts) -> BTreeMap<(&str, &str), Vec<(String, &Node)>> {
    let (file_is_test, test_spans) = compute_test_scope(typed);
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
    base: &'a TypedFacts,
    live: &TypedFacts,
) -> Vec<(&'a Node, usize)> {
    let live_surface = signature_surface(live);
    let mut changed = Vec::new();
    for (key, overloads) in signature_surface(base) {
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
