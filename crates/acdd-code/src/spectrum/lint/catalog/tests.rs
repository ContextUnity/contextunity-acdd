use super::membership::SelectorPaths;
use super::rules::edge_kind_and_confidence_match_rule;
use crate::lint_contract::{ArchRuleSpec, ZoneSelector};
use crate::spectrum::lint::types::{IndexedNode, NodeLintDetails};
use acdd_core::contracts::facts::{EdgeConfidence, EdgeKind, NodeDetailKey};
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
        kind: crate::models::tags::NodeKind::parse(kind).unwrap(),
        name: "n".into(),
        qualname: "n".into(),
        path: "src/a.rs".into(),
        line: 1,
        end_line: 1,
        is_test: false,
        explicit_is_public: public,
        language: Some(crate::models::tags::LanguageId::Rust),
        generated: false,
        decorators: vec![],
        pass_through_exempt: false,
        receiver_type: None,
        impl_trait: None,
        test_role: role.parse().ok(),
        entrypoint: entry.parse().ok(),
        details_keys: vec![],
        field_type: None,
        params: vec![],
        param_types: vec![],
        return_type: None,
    };
    let keyed = |keys: &[NodeDetailKey]| IndexedNode {
        details_keys: keys.to_vec(),
        ..node("function", None, "", "")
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
        // details_keys: any listed key (OR), ANDed with other fields; a node lacking every listed key never matches.
        (
            "details_keys: [async]",
            keyed(&[NodeDetailKey::Async]),
            true,
        ),
        ("details_keys: [async]", keyed(&[]), false),
        (
            "details_keys: [async, route_path]",
            keyed(&[NodeDetailKey::RoutePath]),
            true,
        ),
        (
            "details_keys: [async]",
            keyed(&[NodeDetailKey::ImplTrait]),
            false,
        ),
        (
            "node_kinds: [method]\ndetails_keys: [async]",
            keyed(&[NodeDetailKey::Async]),
            false,
        ),
        (
            "symbols: ['*foo*']",
            IndexedNode {
                name: "my_foo_fn".into(),
                qualname: "my_foo_fn".into(),
                ..node("function", None, "", "")
            },
            true,
        ),
        (
            "symbols: ['*foo*']",
            IndexedNode {
                name: "bar_fn".into(),
                qualname: "bar_fn".into(),
                ..node("function", None, "", "")
            },
            false,
        ),
    ];
    for (yaml, node, expected) in rows {
        let selector: ZoneSelector = serde_yaml::from_str(yaml).unwrap();
        assert!(!selector.is_empty(), "{yaml}");
        assert_eq!(
            SelectorPaths::new(&selector, &zones).matches_node(&node, Some("rust")),
            expected,
            "{yaml}"
        );
    }
}

/// Persisted details decode every closed key, not a fixed subset; stripped, null, legacy, and unknown keys never count.
#[test]
fn persisted_details_keys_cover_every_closed_key_and_ignore_stripped_values() {
    use NodeDetailKey::{
        Async, Bindings, GenericImpl, IsAbstract, ParamTypes, Rebindings, RoutePath,
    };
    for (raw, expected) in [
        (r#"{"async":true}"#, vec![Async]),
        // Legal JSON whitespace around the object never drops its facts.
        (" \n\t{\"async\":true}\n", vec![Async]),
        // Stored typed semantic keys and retained false flags are real persisted facts.
        (r#"{"bindings":["a"]}"#, vec![Bindings]),
        (r#"{"rebindings":["a"]}"#, vec![Rebindings]),
        (r#"{"param_types":{"x":"u32"}}"#, vec![ParamTypes]),
        (r#"{"generic_impl":false}"#, vec![GenericImpl]),
        (r#"{"route_path":"/items"}"#, vec![RoutePath]),
        (r#"{"is_abstract":true}"#, vec![IsAbstract]),
        (
            r#"{"async":false,"x":null,"signature":"","decorators":[],"column":3,"value_flow":{},"visibility":"public","bogus":1}"#,
            vec![],
        ),
        ("{}", vec![]),
        ("not json", vec![]),
    ] {
        assert_eq!(NodeLintDetails::parse(raw).details_keys, expected, "{raw}");
    }
}

/// Every typed semantic key is absent when stored blank (null, "", [], {}) and present with a value; a raw entry
/// on a live node outranks the native semantic field exactly as the storage encoder serializes it.
#[test]
fn typed_semantic_keys_follow_one_presence_rule_with_stored_over_native_precedence() {
    use crate::models::{details::live_detail_keys, semantic::NodeSemanticEntry};
    use serde_json::json;
    let native = NodeSemanticEntry {
        bindings: vec!["a".into()],
        rebindings: vec!["a".into()],
        param_types: vec![(
            "x".into(),
            crate::languages::types::DOTTED.annotation("u32"),
        )],
        admitted: 7,
    };
    for key in [
        NodeDetailKey::Bindings,
        NodeDetailKey::Rebindings,
        NodeDetailKey::ParamTypes,
    ] {
        let wire = key.as_str();
        for blank in [json!(null), json!(""), json!([]), json!({})] {
            let raw = json!({ wire: blank });
            let parsed = NodeLintDetails::parse(&raw.to_string()).details_keys;
            assert!(parsed.is_empty(), "{raw}");
            // A raw blank entry suppresses the native fallback; the key stays absent.
            assert!(
                !live_detail_keys(&raw, Some(&native)).contains(&key),
                "{raw}"
            );
        }
        let raw = json!({ wire: ["v"] });
        assert_eq!(
            NodeLintDetails::parse(&raw.to_string()).details_keys,
            vec![key]
        );
        let both = live_detail_keys(&raw, Some(&native));
        assert_eq!(both.iter().filter(|k| **k == key).count(), 1, "{raw}");
        // Without a raw entry the native field counts only when admitted and non-empty.
        assert!(live_detail_keys(&json!({}), Some(&native)).contains(&key));
        let empty = NodeSemanticEntry::default();
        assert!(live_detail_keys(&json!({}), Some(&empty)).is_empty());
    }
}

/// The storage encoder keeps an otherwise-admissible empty map in `nodes.details`; selector projection treats it as absent.
#[test]
fn encoded_empty_map_is_stored_but_not_selected() {
    use crate::models::{details::live_detail_keys, types::Node};
    use serde_json::json;
    let node = Node {
        id: "n".into(),
        path: "src/lib.rs".into(),
        language: crate::models::tags::LanguageId::Rust,
        kind: crate::models::tags::NodeKind::Function,
        name: "n".into(),
        qualname: "n".into(),
        line: 1,
        end_line: 1,
        is_test: false,
        generated: false,
        details: json!({ "template_binding": {}, "async": true }),
        native_semantic: None,
    };
    let stored = serde_json::to_value(node.navigation_details_with_doc_fields(None, None)).unwrap();
    assert_eq!(stored, json!({ "template_binding": {}, "async": true }));
    let raw = stored.to_string();
    assert_eq!(
        NodeLintDetails::parse(&raw).details_keys,
        vec![NodeDetailKey::Async]
    );
    assert_eq!(live_detail_keys(&stored, None), vec![NodeDetailKey::Async]);
}

/// Rule loading and the catalog build no example fixtures: embedded rules carry none, the eval seam builds them.
#[test]
fn embedded_rule_pack_carries_no_example_fixtures() {
    let rules = super::rules::embedded_universal_rules(
        &crate::lint_contract::ArchitectureConfig::default(),
    );
    assert!(!rules.is_empty());
    assert_eq!(
        rules.iter().filter(|rule| rule.examples.is_some()).count(),
        0
    );
}

#[test]
fn persisted_report_written_before_skipped_rules_decodes_with_an_empty_list() {
    let older = serde_json::json!({
        "categories": [], "rules_evaluated": 0, "violations": [], "reuse_hints": [], "generation": "g"
    });
    let report: crate::spectrum::lint::LintReport =
        serde_json::from_value(older).expect("a report persisted before skipped_rules decodes");
    let violations = report.violations_json().expect("violations serialize");
    assert!(violations.is_empty());
    assert_eq!(report.generation, "g");
    assert_eq!(report.rules_evaluated, 0);
    assert_eq!(report.skipped_rules.len(), 0);
}
