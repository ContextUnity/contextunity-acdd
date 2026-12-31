use super::invalidation::{contract_mentions_import, module_exposes_provider_contract};
use crate::semantic::typed_facts::TypedFacts;
use std::collections::BTreeSet;

#[test]
fn import_contract_matching_observes_identifier_boundaries_and_unknowns() {
    let imported = BTreeSet::from(["Api".to_owned()]);
    let aliases = BTreeSet::from(["pkg.service".to_owned()]);

    assert!(contract_mentions_import(
        &serde_json::json!("Api"),
        &imported,
        &aliases
    ));
    assert!(contract_mentions_import(
        &serde_json::json!("pkg.service"),
        &imported,
        &aliases
    ));
    assert!(contract_mentions_import(
        &serde_json::json!("pkg.service.Client"),
        &imported,
        &aliases
    ));
    assert!(!contract_mentions_import(
        &serde_json::json!("ApiKey"),
        &imported,
        &aliases
    ));
    assert!(!contract_mentions_import(
        &serde_json::json!("pkg.service_extra"),
        &imported,
        &aliases
    ));
    assert!(contract_mentions_import(
        &serde_json::json!({ "kind": "unknown" }),
        &imported,
        &aliases
    ));
    assert!(contract_mentions_import(
        &serde_json::json!({
            "kind": "field",
            "receiver": "pkg.service.Client",
            "field": "call"
        }),
        &imported,
        &aliases
    ));
    assert!(!contract_mentions_import(
        &serde_json::json!({
            "kind": "field",
            "receiver": "Api",
            "field": "call"
        }),
        &imported,
        &aliases
    ));
}

#[test]
fn unavailable_or_ambiguous_import_facts_expand_conservatively() {
    use crate::models::{Facts, Node, Reference};

    assert!(module_exposes_provider_contract(None, &[]));

    let module = Node {
        native_semantic: None,
        id: "module:middle.py".to_owned(),
        kind: crate::models::tags::NodeKind::Module,
        name: "middle".to_owned(),
        qualname: "middle".to_owned(),
        path: "middle.py".to_owned(),
        line: 1,
        end_line: 1,
        is_test: false,
        language: crate::models::tags::LanguageId::Python,
        generated: false,
        details: serde_json::json!({"exports": [], "bindings": []}),
    };
    let typed = TypedFacts::from_public(Facts {
        nodes: vec![module.clone()],
        references: vec![Reference {
            source: module.id,
            expression: "provider".to_owned(),
            kind: "imports".to_owned(),
            line: 1,
            column: 0,
            alias: Some("provider".to_owned()),
            module: Some("provider".to_owned()),
            dynamic: false,
            receiver_hint: None,
            in_loop: false,
        }],
        ..Facts::default()
    });
    let ambiguous_edges = [
        (1, "provider".to_owned(), "module".to_owned()),
        (1, "provider".to_owned(), "function".to_owned()),
    ];
    assert!(module_exposes_provider_contract(
        Some(&typed),
        &ambiguous_edges
    ));
}

#[test]
fn return_contract_and_known_private_import_bound_the_python_frontier() {
    use crate::{
        models::{Facts, Node, Reference},
        semantic::types::{model::ValueFlowFacts, primitives::TypeExpr},
    };

    let edges = [(1, "provider".to_owned(), "module".to_owned())];

    let module = Node {
        native_semantic: None,
        id: "module:middle.py".to_owned(),
        kind: crate::models::tags::NodeKind::Module,
        name: "middle".to_owned(),
        qualname: "middle".to_owned(),
        path: "middle.py".to_owned(),
        line: 1,
        end_line: 2,
        is_test: false,
        language: crate::models::tags::LanguageId::Python,
        generated: false,
        details: serde_json::json!({
            "exports": [{"local": "visible", "name": "visible"}],
            "bindings": ["_provider", "visible"]
        }),
    };
    let function = Node {
        native_semantic: None,
        id: "function:middle.py:visible".to_owned(),
        kind: crate::models::tags::NodeKind::Function,
        name: "visible".to_owned(),
        qualname: "visible".to_owned(),
        path: "middle.py".to_owned(),
        line: 2,
        end_line: 2,
        is_test: false,
        language: crate::models::tags::LanguageId::Python,
        generated: false,
        details: serde_json::Value::Null,
    };
    let import = Reference {
        source: module.id.clone(),
        expression: "provider".to_owned(),
        kind: "imports".to_owned(),
        line: 1,
        column: 0,
        alias: Some("_provider".to_owned()),
        module: Some("provider".to_owned()),
        dynamic: false,
        receiver_hint: None,
        in_loop: false,
    };
    let public_facts = || Facts {
        nodes: vec![module.clone(), function.clone()],
        references: vec![import.clone()],
        ..Facts::default()
    };

    let mut exposed_facts = TypedFacts::from_public(public_facts());
    exposed_facts.flows.insert(
        function.id.clone(),
        ValueFlowFacts {
            return_type: Some(TypeExpr::Named {
                name: "_provider.Api".to_owned(),
            }),
            ..ValueFlowFacts::default()
        },
    );
    assert!(module_exposes_provider_contract(
        Some(&exposed_facts),
        &edges
    ));

    let mut known_facts = TypedFacts::from_public(public_facts());
    known_facts.flows.insert(
        function.id.clone(),
        ValueFlowFacts {
            return_type: Some(TypeExpr::Named {
                name: "int".to_owned(),
            }),
            ..ValueFlowFacts::default()
        },
    );
    assert!(!module_exposes_provider_contract(
        Some(&known_facts),
        &edges
    ));

    let unknown_facts = TypedFacts::from_public(public_facts());
    assert!(module_exposes_provider_contract(
        Some(&unknown_facts),
        &edges
    ));
}

#[test]
fn extraction_rejects_a_file_entry_digest_mismatch() {
    let source = "pub fn current() -> u8 { 1 }\n";
    let adapter = acdd_core::config::Adapter::default();
    let entry = crate::models::FileEntry {
        path: "src/lib.rs".to_owned(),
        digest: "deliberately-stale-digest".to_owned(),
        bytes: source.len() as u64,
        mtime_ns: 0,
        identity: [0; 3],
        language: "rust".to_owned(),
        is_doc: false,
        role: Default::default(),
    };
    let actual_digest = acdd_core::format::hash::sha256_hex(source.as_bytes());
    let dependencies = crate::languages::dependency_registry::DependencyRegistry::collect(None);
    let error = super::shared::extract_typed_source_with_digest(
        &entry,
        source,
        &actual_digest,
        &dependencies,
        &adapter.spec_paths(),
        None,
    )
    .expect_err("stale extraction must fail closed");
    assert!(
        error
            .to_string()
            .contains("source changed during extraction"),
        "unexpected error: {error:#}"
    );
}
