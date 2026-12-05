use super::*;
use crate::semantic::ValueFlowFacts;
use crate::typed_facts::LOCAL_FACTS_BINARY_MAGIC as LOCAL_MAGIC;
use serde_json::json;

#[test]
fn binary_bool_decoder_rejects_noncanonical_values() {
    for (encoded, expected) in [
        (0, Some(false)),
        (1, Some(true)),
        (2, None),
        (u8::MAX, None),
    ] {
        let mut cursor = 0;
        assert_eq!(bool::decode(&[encoded], &mut cursor), expected);
    }
}

#[test]
fn invalid_cache_magic_and_collection_lengths_are_misses() {
    assert!(decode_entry(b"invalid cache header", "key", 1024).is_none());
    assert!(decode_entry(b"ACDD-EXTRACTION-FACTS\0\x06", "key", 1024).is_none());
    let encoded = crate::typed_facts::encode_facts(&TypedFacts::default()).unwrap();
    let raw_len = zstd::zstd_safe::get_frame_content_size(&encoded[LOCAL_MAGIC.len()..])
        .unwrap()
        .unwrap();
    let directory = acdd_core::fs::ScopedTempDir::create("acdd_cache_v5").unwrap();
    let cache = ExtractionCache::new(Some(directory.path().to_path_buf()));
    let key = "ab".repeat(32);
    assert!(cache.store(&key, &TypedFacts::default()));
    assert!(cache.load_with_encoded(&key, 4096).unwrap().1.is_none());
    assert!(cache.store_encoded_with_skeletons(&key, &encoded, raw_len, None));
    assert_eq!(
        cache.load_with_encoded(&key, 4096).unwrap().1,
        Some(encoded.clone())
    );
    let mut assigned = TypedFacts::default();
    assigned.facts.edges.push(crate::models::Edge {
        src: "component:src".into(),
        dst: "module:src/main.py".into(),
        kind: "contains".into(),
        path: "src/main.py".into(),
        line: 1,
        evidence: "component ownership".into(),
        confidence: "exact".into(),
    });
    let component_blob = crate::typed_facts::encode_facts(&assigned).unwrap();
    let length = zstd::zstd_safe::get_frame_content_size(&component_blob[LOCAL_MAGIC.len()..])
        .unwrap()
        .unwrap();
    assert!(cache.store_encoded_with_skeletons(&key, &component_blob, length, None));
    let (clean, cached, components, cached_skeletons) = cache.load_for_build(&key, 4096).unwrap();
    assert!(clean.edges.is_empty());
    assert_eq!(cached, Some(component_blob));
    assert_eq!(components.unwrap()[0].dst, "module:src/main.py");
    assert!(cached_skeletons.is_none());

    let mut with_fp = TypedFacts::default();
    with_fp.facts.nodes.push(Node {
        id: "fn:cached".into(),
        kind: crate::models::tags::NodeKind::Function,
        name: "cached".into(),
        qualname: "cached".into(),
        path: "src/main.rs".into(),
        line: 1,
        end_line: 3,
        is_test: false,
        language: crate::models::tags::LanguageId::Rust,
        generated: false,
        details: Default::default(),
        native_semantic: None,
    });
    with_fp
        .facts
        .statement_fingerprints
        .push(crate::models::CallableFingerprints {
            node_id: "fn:cached".into(),
            statements: vec![crate::models::StatementFingerprint {
                hash: 11,
                skeleton_hash: 0x1234_5678_9abc_def0,
                line: 1,
                end_line: 1,
                token_count: 3,
            }],
        });
    let (fp_encoded, fp_raw_len) = crate::typed_facts::encode_facts_with_len(&with_fp).unwrap();
    assert!(
        crate::typed_facts::encode_statement_skeletons(&crate::models::Facts::default()).is_none()
    );
    assert!(crate::typed_facts::decode_statement_skeletons(b"bad-magic").is_none());
    let fp_skel = crate::typed_facts::encode_statement_skeletons(&with_fp.facts).unwrap();
    assert_eq!(
        crate::typed_facts::decode_statement_skeletons(&fp_skel),
        Some(vec![("fn:cached".to_owned(), vec![0x1234_5678_9abc_def0])])
    );
    assert_eq!(
        crate::typed_facts::decode_statement_skeleton_tuples(&fp_skel),
        Some(vec![(
            "fn:cached".to_owned(),
            vec![crate::models::StatementFingerprint {
                hash: 11,
                skeleton_hash: 0x1234_5678_9abc_def0,
                line: 1,
                end_line: 1,
                token_count: 3,
            }]
        )])
    );
    assert!(cache.store_encoded_with_skeletons(&key, &fp_encoded, fp_raw_len, Some(&fp_skel)));
    let (loaded_fp, loaded_encoded, _, loaded_skel) = cache.load_for_build(&key, 4096).unwrap();
    assert_eq!(loaded_encoded.as_deref(), Some(fp_encoded.as_slice()));
    assert_eq!(loaded_skel.as_deref(), Some(fp_skel.as_slice()));
    assert_eq!(
        loaded_fp.facts.statement_fingerprints[0].statements[0].skeleton_hash,
        0x1234_5678_9abc_def0
    );
    for (blob, length, limit, expected) in [
        (encoded.clone(), raw_len, 4096, true),
        (encoded.clone(), 4097, 4096, false),
        (
            {
                let mut blob = LOCAL_MAGIC.to_vec();
                blob.extend(zstd::stream::encode_all(&vec![0u8; 8192][..], 1).unwrap());
                blob
            },
            1,
            4096,
            false,
        ),
    ] {
        let mut bytes = MAGIC_V5.to_vec();
        "key".encode(&mut bytes);
        (blob.len() as u64).encode(&mut bytes);
        length.encode(&mut bytes);
        bytes.extend_from_slice(&sha256_bytes(&blob));
        bytes.extend_from_slice(&blob);
        assert_eq!(
            decode_entry_with_encoded(&bytes, "key", limit).is_some(),
            expected
        );
    }
    let mut prefixes = Vec::new();
    for preceding_collections in 0..5 {
        prefixes.push(vec![0; preceding_collections * 4]);
    }
    let mut doc_prefix = vec![0; 3 * 4];
    1u32.encode(&mut doc_prefix);
    for _ in 0..5 {
        "".encode(&mut doc_prefix);
    }
    prefixes.push(doc_prefix.clone());
    0u32.encode(&mut doc_prefix);
    prefixes.push(doc_prefix);
    for tag in [6, 7] {
        let mut node_prefix = Vec::new();
        1u32.encode(&mut node_prefix);
        for _ in 0..5 {
            "".encode(&mut node_prefix);
        }
        0u64.encode(&mut node_prefix);
        0u64.encode(&mut node_prefix);
        0u8.encode(&mut node_prefix);
        "".encode(&mut node_prefix);
        0u8.encode(&mut node_prefix);
        (tag as u8).encode(&mut node_prefix);
        prefixes.push(node_prefix);
    }
    for mut payload in prefixes {
        u32::MAX.encode(&mut payload);
        let mut bytes = MAGIC_V4.to_vec();
        "key".encode(&mut bytes);
        (payload.len() as u64).encode(&mut bytes);
        bytes.extend_from_slice(&sha256_bytes(&payload));
        bytes.extend_from_slice(&payload);
        assert!(decode_entry(&bytes, "key", 1024).is_none());
    }
}

#[test]
fn cache_round_trip_preserves_flow_without_details_placeholder() {
    let mut facts = TypedFacts::default();
    let node = Node {
        native_semantic: None,
        id: "scope:src/main.js:1:1".into(),
        kind: crate::models::tags::NodeKind::TemplateScope,
        name: "main".into(),
        qualname: "main".into(),
        path: "src/main.js".into(),
        line: 1,
        end_line: 1,
        is_test: false,
        language: crate::models::tags::LanguageId::Javascript,
        generated: false,
        details: json!({"scope": "module"}),
    };
    let node_id = node.id.clone();

    let fields_first = FlowState::Valid {
        facts: Box::new(ValueFlowFacts {
            fields: vec![crate::semantic::FieldFact {
                name: "field".into(),
                position: crate::semantic::SourcePosition { line: 1, column: 1 },
                value: crate::semantic::ValueExpr::Unknown,
                conditional: false,
            }],
            ..ValueFlowFacts::default()
        }),
    };
    let fields_wire = serde_json::to_value(fields_first.view()).unwrap();
    assert_eq!(fields_wire["fields"].as_array().unwrap().len(), 1);

    let original = json!({"preserved": true});
    let invalid_flow = FlowState::Invalid(original.clone());
    assert_eq!(serde_json::to_value(invalid_flow.view()).unwrap(), original);
    let original_semantic = crate::typed_facts::SemanticState::Valid {
        facts: Vec::new(),
        original: Some(original.clone()),
    };
    assert_eq!(
        serde_json::to_value(original_semantic.view()).unwrap(),
        original
    );
    let invalid_semantic = crate::typed_facts::SemanticState::Invalid {
        original: original.clone(),
        error: "invalid original metadata".into(),
    };
    assert_eq!(
        serde_json::to_value(invalid_semantic.view()).unwrap(),
        original
    );

    for (details, native) in [
        (r#"{"bindings":[],"rebindings":[],"param_types":{}}"#, false),
        (
            r#"{"signature":"f(z,a)","param_types":{"z":"Z","a":"A"},"bindings":["z","a"],"visibility":"public","rebindings":[],"column":2}"#,
            true,
        ),
        (
            r#"{"bindings":["valid",7],"param_types":{"z":"Z","a":null},"rebindings":["changed"],"signature":"raw"}"#,
            true,
        ),
        (
            r#"{"bindings":null,"rebindings":false,"param_types":["raw"]}"#,
            false,
        ),
        (r#"{"signature":"absent metadata"}"#, false),
    ] {
        let mut public_node = node.clone();
        public_node.details = serde_json::from_str(details).unwrap();
        let public = TypedFacts {
            facts: crate::models::Facts {
                nodes: vec![public_node],
                ..Default::default()
            },
            flows: Default::default(),
        };
        let typed = TypedFacts::from_public(public.facts.clone());
        assert_eq!(
            typed.nodes[0].native_semantic.is_some(),
            native,
            "{details}"
        );
        assert_eq!(
            serde_json::to_value(&typed).unwrap(),
            serde_json::to_value(&public).unwrap(),
            "public metadata projection: {details}"
        );
        let key = "cd".repeat(32);
        let bytes = encode_entry(&key, &typed).unwrap();
        assert!(bytes.starts_with(MAGIC_V4));
        let public_bytes = encode_entry(&key, &public).unwrap();
        let mut corrupt = bytes.clone();
        *corrupt.last_mut().expect("encoded payload is present") ^= 1;
        assert!(decode_entry(&corrupt, &key, 1024 * 1024).is_none());
        let reopened = decode_entry(&bytes, &key, 1024 * 1024).unwrap();
        assert_eq!(
            serde_json::to_value(&reopened).unwrap(),
            serde_json::to_value(&public).unwrap(),
            "metadata cache round trip: {details}"
        );
        let public_reopened = decode_entry(&public_bytes, &key, 1024 * 1024).unwrap();
        assert_eq!(
            serde_json::to_value(&public_reopened).unwrap(),
            serde_json::to_value(&public).unwrap(),
            "public metadata cache round trip: {details}"
        );
    }
    facts.facts.nodes.push(node);
    let flow = ValueFlowFacts {
        framework: Some(Box::new(crate::semantic::FrameworkScopeFacts {
            fact_limit_exceeded: true,
            ..Default::default()
        })),
        ..Default::default()
    };
    facts.flows.insert(node_id.clone(), flow);

    let key = "ab".repeat(32);
    let encoded = encode_entry(&key, &facts).expect("cache entry encodes");
    let decoded = decode_entry(&encoded, &key, 1024 * 1024).expect("cache entry decodes");
    let decoded_node = decoded
        .facts
        .nodes
        .iter()
        .find(|node| node.id == node_id)
        .expect("node round-trips");

    assert!(matches!(
        decoded.flows.state(decoded_node),
        Some(FlowState::Invalid(value)) if value["fact_limit_exceeded"] == true
    ));

    use crate::semantic::{
        ExtractionRuleOrigin, FrameworkFact, NamedBindingFact, NamedBindingRole, NamedTargetKind,
        SourcePosition, StaticString, SymbolOperand,
    };
    let definition = NamedBindingFact {
        origin: ExtractionRuleOrigin {
            pack: "codec".into(),
            rule: "definitions".into(),
        },
        position: SourcePosition { line: 1, column: 0 },
        domain: "renderer".into(),
        key: StaticString::Literal {
            value: "over_limit".into(),
        },
        role: NamedBindingRole::Definition {
            target: SymbolOperand::Unknown,
            target_kind: NamedTargetKind::Callable,
        },
    };
    facts.flows.insert(
        node_id.clone(),
        ValueFlowFacts {
            framework: Some(Box::new(crate::semantic::FrameworkScopeFacts {
                facts: vec![FrameworkFact::NamedBinding(definition.clone()); 130],
                ..Default::default()
            })),
            ..Default::default()
        },
    );
    let original = match facts.flows.state(&facts.nodes[0]).unwrap() {
        FlowState::Invalid(raw) => raw.clone(),
        _ => panic!("scope must overflow"),
    };
    assert_eq!(
        facts.flows.named_uncertainties(&node_id).len(),
        1,
        "dedup before carrier bound"
    );
    let encoded = encode_entry(&key, &facts).unwrap();
    let decoded = decode_entry(&encoded, &key, 1024 * 1024).unwrap();
    assert!(
        matches!(decoded.flows.state(&decoded.nodes[0]),Some(FlowState::Invalid(raw)) if raw==&original)
    );
    assert_eq!(
        decoded.flows.named_uncertainties(&node_id),
        facts.flows.named_uncertainties(&node_id)
    );

    let valid_flow = ValueFlowFacts {
        bindings: vec![crate::semantic::BindingFact {
            name: "client".into(),
            position: crate::semantic::SourcePosition { line: 2, column: 3 },
            value: crate::semantic::ValueExpr::Construct {
                callee: "Client".into(),
            },
            conditional: false,
        }],
        return_type: Some(crate::semantic::TypeExpr::Named {
            name: "Client".into(),
        }),
        framework: Some(Box::new(crate::semantic::FrameworkScopeFacts {
            facts: vec![FrameworkFact::RuleOrigin(
                crate::semantic::ExtractionRuleOrigin {
                    pack: "codec".into(),
                    rule: "flow".into(),
                },
            )],
            ..Default::default()
        })),
        ..Default::default()
    };
    let mut flow_node = facts.nodes[0].clone();
    flow_node.set_detail(
        crate::models::details::NodeDetailKey::VALUE_FLOW,
        serde_json::to_value(valid_flow).unwrap(),
    );
    let flow_input = TypedFacts::from_public(crate::models::Facts {
        nodes: vec![flow_node],
        ..Default::default()
    });
    assert!(matches!(
        flow_input.flows.state(&flow_input.nodes[0]),
        Some(FlowState::Valid { .. })
    ));
    let expected_flow = serde_json::to_value(&flow_input).unwrap();
    let flow_cache = encode_entry(&key, &flow_input).unwrap();
    let flow_reopened = decode_entry(&flow_cache, &key, 1024 * 1024).unwrap();
    assert!(matches!(
        flow_reopened.flows.state(&flow_reopened.nodes[0]),
        Some(FlowState::Valid { .. })
    ));
    assert_eq!(serde_json::to_value(flow_reopened).unwrap(), expected_flow);
    let local_flow_blob = crate::typed_facts::encode_facts(&flow_input).unwrap();
    let local_flow_reopened = crate::typed_facts::decode_facts(&local_flow_blob).unwrap();
    assert!(matches!(
        local_flow_reopened
            .flows
            .state(&local_flow_reopened.nodes[0]),
        Some(FlowState::Valid { .. })
    ));
    assert_eq!(
        serde_json::to_value(local_flow_reopened).unwrap(),
        expected_flow
    );
    let blob = crate::typed_facts::encode_facts(&facts).unwrap();
    assert!(blob.starts_with(b"ACDD-LOCAL-FACTS\0\x06"));
    assert!(crate::typed_facts::decode_facts(b"ACDD-LOCAL-FACTS\0\x01").is_err());
    assert!(crate::typed_facts::decode_facts(b"ACDD-LOCAL-FACTS\0\x02").is_err());
    assert!(crate::typed_facts::decode_facts(b"ACDD-LOCAL-FACTS\0\x03").is_err());
    assert!(crate::typed_facts::decode_facts(b"ACDD-LOCAL-FACTS\0\x04").is_err());
    let reopened = crate::typed_facts::decode_facts(&blob).unwrap();
    assert_eq!(
        reopened.flows.named_uncertainties(&node_id),
        facts.flows.named_uncertainties(&node_id)
    );
    assert!(serde_json::to_value(
        reopened.nodes[0].navigation_details_with_documentation(&serde_json::Value::Null)
    )
    .unwrap()
    .get("named_definition_uncertainties")
    .is_none());

    let semantic = crate::semantic::SemanticFact {
        pack: "codec".into(),
        rule: "file".into(),
        identity: crate::semantic::SemanticIdentity {
            scope: ".".into(),
            namespace: "templates".into(),
            target: crate::semantic::SemanticTarget::ProjectPathSuffix {
                prefix: "templates/".into(),
                language: "html".into(),
            },
            path: "main.html".into(),
        },
        occurrence: crate::semantic::SemanticOccurrence {
            owner_id: node_id.clone(),
            line: 1,
            column: 0,
        },
        expression: "main.html".into(),
        role: crate::semantic::SemanticFactRole::FileProvider {
            target: node_id.clone(),
        },
    };
    assert!(facts
        .facts
        .semantic
        .push(&mut facts.facts.nodes, semantic.clone()));
    facts.facts.semantic.mark_complete();
    let public: crate::models::Facts =
        serde_json::from_value(serde_json::to_value(&facts).unwrap()).unwrap();
    let semantic_input = TypedFacts::from_public(public);
    assert!(matches!(
        semantic_input.facts.semantic.state(0),
        Some(crate::typed_facts::SemanticState::Valid {
            original: Some(_),
            ..
        })
    ));
    let native_public = serde_json::to_value(&semantic_input).unwrap();
    assert_eq!(
        native_public["nodes"][0]["details"]["semantic_facts"][0],
        serde_json::to_value(&semantic).unwrap()
    );
    let cached = encode_entry(&key, &semantic_input).expect("typed semantic cache encodes");
    let cached = decode_entry(&cached, &key, 1024 * 1024).expect("typed semantic cache decodes");
    assert_eq!(serde_json::to_value(&cached).unwrap(), native_public);
    assert!(matches!(
        cached.facts.semantic.state(0),
        Some(crate::typed_facts::SemanticState::Valid {
            facts, original: None
        })
            if facts.as_slice() == std::slice::from_ref(&semantic)
    ));
    let packed = crate::typed_facts::encode_facts(&semantic_input).unwrap();
    let native_reopened = crate::typed_facts::decode_facts(&packed).unwrap();
    assert!(native_reopened.facts.semantic.is_complete());
    assert!(matches!(
        native_reopened.facts.semantic.state(0),
        Some(crate::typed_facts::SemanticState::Valid { original: None, .. })
    ));
    assert_eq!(
        serde_json::to_value(&native_reopened).unwrap(),
        native_public
    );

    let mut bad_markers = vec![
        json!(true),
        json!([{"domain":"renderer","key":{"kind":"unknown"},"origin":{"pack":"codec","rule":"definitions"},"unknown_field":true}]),
    ];
    bad_markers.push(serde_json::Value::Array((0..129).map(|i|json!({"domain":format!("domain_{i}"),"key":{"kind":"unknown"},"origin":{"pack":"codec","rule":"definitions"}})).collect()));
    for bad in bad_markers {
        let mut public: crate::models::Facts =
            serde_json::from_value(serde_json::to_value(&decoded).unwrap()).unwrap();
        public.nodes[0].set_detail(
            crate::models::details::NodeDetailKey::NAMED_DEFINITION_UNCERTAINTIES,
            bad,
        );
        assert!(crate::typed_facts::FlowStore::read_named_uncertainties(&public.nodes[0]).is_err());
        let invalid = TypedFacts::from_public(public);
        assert!(invalid.flows.has_invalid_named_uncertainty_carriers());
        assert!(invalid
            .flows
            .named_uncertainty_faults()
            .any(|owner| owner == node_id));
        assert!(encode_entry(&key, &invalid).is_err());
        assert!(crate::typed_facts::encode_facts(&invalid).is_err());
        assert!(
            matches!(invalid.flows.state(&invalid.nodes[0]),Some(FlowState::Invalid(raw)) if raw==&original)
        );
    }
    let mut different_keys: Vec<_> = (0..129)
        .map(|i| {
            let mut fact = definition.clone();
            fact.key = StaticString::Literal {
                value: format!("key_{i}"),
            };
            fact
        })
        .collect();
    let mut other_domain = definition.clone();
    other_domain.domain = "action".into();
    different_keys.push(other_domain.clone());
    facts.flows.insert(
        node_id.clone(),
        ValueFlowFacts {
            framework: Some(Box::new(crate::semantic::FrameworkScopeFacts {
                facts: different_keys
                    .into_iter()
                    .map(FrameworkFact::NamedBinding)
                    .collect(),
                ..Default::default()
            })),
            ..Default::default()
        },
    );
    assert_eq!(facts.flows.named_uncertainties(&node_id).len(), 2);
    assert!(facts
        .flows
        .named_uncertainties(&node_id)
        .iter()
        .any(|marker| marker.domain == "renderer" && marker.key == StaticString::Unknown));
    assert!(facts
        .flows
        .named_uncertainties(&node_id)
        .iter()
        .any(|marker| marker.domain == other_domain.domain && marker.key == other_domain.key));
    for distinct_origins in [false, true] {
        let different_groups = (0..129)
            .map(|i| {
                let mut fact = definition.clone();
                if distinct_origins {
                    fact.origin.rule = format!("definitions_{i}");
                } else {
                    fact.domain = format!("domain_{i}");
                }
                FrameworkFact::NamedBinding(fact)
            })
            .collect();
        facts.flows.insert(
            node_id.clone(),
            ValueFlowFacts {
                framework: Some(Box::new(crate::semantic::FrameworkScopeFacts {
                    facts: different_groups,
                    ..Default::default()
                })),
                ..Default::default()
            },
        );
        assert!(facts
            .flows
            .named_uncertainty_faults()
            .any(|owner| owner == node_id));
        let exhausted_raw = match facts.flows.state(&facts.nodes[0]).unwrap() {
            FlowState::Invalid(raw) => raw.clone(),
            _ => panic!("exhausted scope remains invalid"),
        };
        let cache_reopened =
            decode_entry(&encode_entry(&key, &facts).unwrap(), &key, 1024 * 1024).unwrap();
        let full_reopened =
            crate::typed_facts::decode_facts(&crate::typed_facts::encode_facts(&facts).unwrap())
                .unwrap();
        for reopened in [&cache_reopened, &full_reopened] {
            assert!(reopened.flows.named_uncertainty_fault(&node_id));
            assert!(!reopened.flows.has_invalid_named_uncertainty_carriers());
            assert!(reopened.flows.named_uncertainties(&node_id).is_empty());
            assert!(
                matches!(reopened.flows.state(&reopened.nodes[0]), Some(FlowState::Invalid(raw)) if raw == &exhausted_raw)
            );
            let public: crate::models::Facts =
                serde_json::from_value(serde_json::to_value(reopened).unwrap()).unwrap();
            assert!(
                crate::typed_facts::FlowStore::read_named_uncertainties(&public.nodes[0]).is_err(),
                "infallible configured named authority remains unavailable"
            );
        }
    }
    let mut malformed: crate::models::Facts =
        serde_json::from_value(serde_json::to_value(&native_reopened).unwrap()).unwrap();
    let raw = json!([{"future_semantic_field":true}]);
    malformed.nodes[0].set_detail(
        crate::models::details::NodeDetailKey::SEMANTIC_FACTS,
        raw.clone(),
    );
    let malformed = TypedFacts::from_public(malformed);
    let malformed =
        decode_entry(&encode_entry(&key, &malformed).unwrap(), &key, 1024 * 1024).unwrap();
    assert!(
        matches!(malformed.facts.semantic.state(0),Some(crate::typed_facts::SemanticState::Invalid{original,..}) if original==&raw)
    );
    assert_eq!(
        serde_json::to_value(&malformed).unwrap()["nodes"][0]["details"]["semantic_facts"],
        raw
    );
    let mut selected = decoded.clone();
    selected.project_named_selectors();
    assert!(selected
        .references
        .iter()
        .any(|reference| reference.kind == "semantic_named_definition"
            && reference.module.as_deref() == Some("renderer")
            && reference.expression == "over_limit"));
}

#[test]
fn test_classic_global_cache_roundtrip() {
    use crate::semantic::{BindingFact, SourcePosition, ValueExpr};
    use crate::typed_facts::encode_facts;

    let mut facts = TypedFacts::default();
    let node = Node {
        native_semantic: None,
        id: "html-js:change_form.html:classic".into(),
        kind: crate::models::tags::NodeKind::TemplateScope,
        name: "classic scripts".into(),
        qualname: "module.script".into(),
        path: "change_form.html".into(),
        line: 1,
        end_line: 10,
        is_test: false,
        language: crate::models::tags::LanguageId::Javascript,
        generated: false,
        details: json!({
            "column": 43,
            "embedded_language": "javascript",
            "classic_global": true,
            "lexical_boundary": true,
            "html_import_owner": "module:change_form.html",
            "bindings": ["PRODUCT_PK"],
            "rebindings": ["PRODUCT_PK"],
            "value_flow": serde_json::Value::Null,
        }),
    };
    facts.facts.nodes.push(node);
    facts.flows.insert_classic(
        "html-js:change_form.html:classic".into(),
        ValueFlowFacts {
            bindings: vec![BindingFact {
                name: "PRODUCT_PK".into(),
                position: SourcePosition {
                    line: 244,
                    column: 6,
                },
                value: ValueExpr::Unknown,
                conditional: false,
            }],
            immutable_initializers: vec![SourcePosition {
                line: 256,
                column: 2,
            }],
            ..ValueFlowFacts::default()
        },
    );

    let key = "cc".repeat(32);
    let encoded_cache = encode_entry(&key, &facts).expect("cache entry encodes");
    let decoded = decode_entry(&encoded_cache, &key, 1024 * 1024).expect("cache entry decodes");

    let cold_encoded = encode_facts(&facts).expect("cold encode");
    let warm_encoded = encode_facts(&decoded).expect("warm encode");

    assert_eq!(
        cold_encoded, warm_encoded,
        "cold and warm facts must encode identically"
    );
}

#[test]
fn test_catalog_reference_and_prepared_storage_decoding() {
    let mut facts = TypedFacts::default();
    facts.facts.references.push(Reference {
        source: "owner".into(),
        expression: "callee".into(),
        kind: "calls".into(),
        line: 1,
        column: 0,
        alias: None,
        module: None,
        dynamic: false,
        receiver_hint: None,
    });
    let node = Node {
        native_semantic: None,
        id: "fn:src/lib.rs:hello".into(),
        kind: crate::models::tags::NodeKind::Function,
        name: "hello".into(),
        qualname: "crate::hello".into(),
        path: "src/lib.rs".into(),
        line: 10,
        end_line: 20,
        is_test: false,
        language: crate::models::tags::LanguageId::Rust,
        generated: false,
        details: json!({"async": true}),
    };
    facts.facts.nodes.push(node);

    let mut raw = Vec::new();
    encode_references(&facts.references, &mut raw);
    let encoded = zstd::stream::encode_all(raw.as_slice(), 1).unwrap();
    assert!(
        std::panic::catch_unwind(|| crate::typed_facts::decode_catalog_references(
            &encoded[..encoded.len() - 1],
            &[]
        ))
        .is_err()
    );
    for encoded in [
        encoded,
        zstd::stream::encode_all(serde_json::to_vec(&facts.references).unwrap().as_slice(), 1)
            .unwrap(),
        [
            zstd::stream::encode_all(&raw[..2], 1).unwrap(),
            zstd::stream::encode_all(&raw[2..], 1).unwrap(),
        ]
        .concat(),
    ] {
        assert_eq!(
            serde_json::to_value(crate::typed_facts::decode_catalog_references(&encoded, &[]))
                .unwrap(),
            serde_json::to_value(&facts.references).unwrap()
        );
    }

    let mut search_texts = PackedStrings::default();
    search_texts
        .append_with(|buf| buf.push_str("hello"))
        .unwrap();
    search_texts
        .append_with(|buf| buf.push_str("world"))
        .unwrap();
    let prepared = super::super::PreparedCatalogStorage {
        node_docs: vec![super::NodeDocumentation {
            index: 0,
            doc: Some(json!("hello doc")),
            docstring: Some(json!("hello docstring")),
        }],
        doc_bodies: vec![("section body".into(), vec!["INV-1".into()])],
        search_texts,
        reference_keys: vec!["callee".into()],
        leaves: Default::default(),
    };
    let encoded = prepared.encode_spill();
    assert!(super::decode_prepared_catalog_storage_payload(&encoded[..encoded.len() - 1]).is_err());
    let reopened = super::decode_prepared_catalog_storage_payload(&encoded).unwrap();
    assert_eq!(reopened.node_docs, prepared.node_docs);
    assert_eq!(reopened.doc_bodies, prepared.doc_bodies);
    assert_eq!(reopened.search_texts, prepared.search_texts);
    assert_eq!(reopened.search_texts.get(0), Some("hello"));
    assert_eq!(reopened.search_texts.get(1), Some("world"));
    assert_eq!(reopened.reference_keys, prepared.reference_keys);

    let invalid_packed = super::super::PreparedCatalogStorage {
        node_docs: vec![
            super::NodeDocumentation {
                index: 1,
                doc: Some(json!("a")),
                docstring: None,
            },
            super::NodeDocumentation {
                index: 1,
                doc: Some(json!("b")),
                docstring: None,
            },
        ],
        doc_bodies: Vec::new(),
        search_texts: PackedStrings {
            data: "ab".into(),
            ends: vec![2, 1],
        },
        reference_keys: Vec::new(),
        leaves: Default::default(),
    };
    assert!(
        super::decode_prepared_catalog_storage_payload(&invalid_packed.encode_spill()).is_err()
    );
}
