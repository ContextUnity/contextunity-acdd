use super::rules::{edge_kind_and_confidence_match_rule, selector_matches_node};
use crate::db::lint::types::IndexedNode;
use acdd_core::contracts::facts::{EdgeConfidence, EdgeKind};
use acdd_core::lint::{ArchRuleSpec, ZoneSelector};
use std::collections::BTreeMap;

fn rule(extra: &str) -> ArchRuleSpec {
    let yaml = format!(
        "id: R1\nkind: forbid_dependency\nfrom: {{ paths: [a] }}\nto: {{ paths: [b] }}\n{extra}"
    );
    serde_yaml::from_str(&yaml).unwrap()
}

/// Every persisted edge kind is nameable by a rule and matches exactly itself; the unnamed default set is unchanged.
#[test]
fn each_persisted_edge_kind_is_selectable_and_matches_only_itself() {
    for &named in EdgeKind::ALL {
        let spec = rule(&format!(
            "edge_kinds: [{named}]\nconfidences: [heuristic]\n"
        ));
        for &kind in EdgeKind::ALL {
            let matches = |confidence| edge_kind_and_confidence_match_rule(kind, confidence, &spec);
            assert_eq!(
                matches(EdgeConfidence::Heuristic),
                kind == named,
                "{named} vs {kind}"
            );
            assert!(
                !matches(EdgeConfidence::Exact),
                "confidence filter ignored for {kind}"
            );
        }
    }
    let default_kinds = rule("");
    let matched: Vec<_> = EdgeKind::ALL
        .iter()
        .filter(|&&kind| {
            edge_kind_and_confidence_match_rule(kind, EdgeConfidence::Exact, &default_kinds)
        })
        .map(|kind| kind.as_str())
        .collect();
    assert_eq!(
        matched,
        [
            "calls",
            "possible_calls",
            "imports",
            "references",
            "inherits",
            "implements",
            "bases",
            "overrides",
            "extends"
        ]
    );
}

/// Node-fact predicates require every configured fact; facts a node lacks never match.
#[test]
fn node_fact_predicates_require_every_listed_fact() {
    let node = |kind: &str, public: Option<bool>, role: &str, entry: &str| IndexedNode {
        hash: 1,
        id: "n".into(),
        kind: kind.into(),
        name: "n".into(),
        qualname: "n".into(),
        path: "src/a.rs".into(),
        line: 1,
        end_line: 1,
        is_test: false,
        explicit_is_public: public,
        language: "rust".into(),
        generated: false,
        decorators: vec![],
        receiver_type: None,
        impl_trait: None,
        test_role: role.parse().ok(),
        entrypoint: entry.parse().ok(),
    };
    let zones = BTreeMap::new();
    // (selector yaml, node, expected)
    let rows = [
        (
            "node_kinds: [method, function]",
            node("function", None, "", ""),
            true,
        ),
        (
            "node_kinds: [method]",
            node("function", None, "", ""),
            false,
        ),
        (
            "visibility: [public]",
            node("function", Some(true), "", ""),
            true,
        ),
        (
            "visibility: [public]",
            node("function", None, "", ""),
            false,
        ),
        (
            "visibility: [private]",
            node("function", None, "", ""),
            true,
        ),
        (
            "test_roles: [test_fixture]",
            node("function", None, "test_fixture", ""),
            true,
        ),
        (
            "test_roles: [test_case]",
            node("function", None, "test_helper", ""),
            false,
        ),
        (
            "test_roles: [test_case]",
            node("function", None, "", ""),
            false,
        ),
        (
            "entrypoint_categories: [cli_command, main]",
            node("function", None, "", "main"),
            true,
        ),
        (
            "entrypoint_categories: [http_route]",
            node("function", None, "", "main"),
            false,
        ),
        (
            "entrypoint_categories: [main]",
            node("function", None, "", ""),
            false,
        ),
        (
            "node_kinds: [function]\nvisibility: [public]",
            node("function", Some(false), "", ""),
            false,
        ),
    ];
    for (yaml, node, expected) in rows {
        let selector: ZoneSelector = serde_yaml::from_str(yaml).unwrap();
        assert!(!selector.is_empty(), "{yaml}");
        assert_eq!(
            selector_matches_node(&selector, &node, &zones, Some("rust")),
            expected,
            "{yaml}"
        );
    }
}
