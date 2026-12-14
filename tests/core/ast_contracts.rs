use acdd_core::config::lint_file::{architecture_from_lint_yaml, validate_lint_file_yaml};
use acdd_core::config::{policy, read_policy_from_value, Adapter};
use acdd_core::errors::ErrorCode;
use acdd_core::lint::{
    ArchRuleKind, ArchitectureConfig, BuiltinRuleId, CommonSettings, LintSeverity, RuleOption,
};
use acdd_index::ast;
use acdd_index::docs::extract_with_details_with_zones;
use acdd_index::models::details::NodeDetailKey;
use acdd_index::typed_facts::{decode_facts, encode_facts, TypedFacts};

#[test]
fn lint_settings_layer_resolves_defaults_and_fails_closed() {
    assert_eq!(ArchRuleKind::ALL.len(), 9);

    let default_cfg = ArchitectureConfig::default();
    assert!(default_cfg.is_empty());
    default_cfg.validate().unwrap();
    let cognitive = default_cfg
        .settings
        .rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
    assert_eq!(cognitive.severity(), LintSeverity::Warn);
    assert_eq!(cognitive.limit(RuleOption::MaxCognitiveComplexity), 20);
    assert_eq!(
        cognitive.count(RuleOption::MaxCognitiveComplexityCeiling),
        None
    );
    for opt_in in [
        "dead_tails.unused_public_api",
        "syntax.file_prod_lines_exceeded",
    ] {
        assert!(
            !default_cfg.settings.rule(opt_in.parse().unwrap()).enabled(),
            "{opt_in}"
        );
    }
    let tangle = default_cfg.settings.rule(BuiltinRuleId::DesignDepthTangle);
    assert_eq!(tangle.invariant(), Some("INV-DESIGN-DEPTH-LINTS"));
    assert_eq!(tangle.limit(RuleOption::MaxMembers), 7);

    let custom = architecture_from_lint_yaml(&[(
        "a.yaml",
        "settings:\n  dead_tails.unused_public_api:\n    enabled: true\n  syntax.file_prod_lines_exceeded:\n    enabled: true\n    severity: error\n    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY\n    max_file_prod_lines: 1200\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity: 42\n  arch.design_depth.field_leak:\n    guarded_types: [Account]\n",
    )])
    .unwrap();
    assert!(!custom.is_empty());
    assert!(custom
        .settings
        .rule(BuiltinRuleId::DeadTailsUnusedPublicApi)
        .enabled());
    let file_lines = custom
        .settings
        .rule(BuiltinRuleId::SyntaxFileProdLinesExceeded);
    assert!(file_lines.enabled());
    assert_eq!(file_lines.severity(), LintSeverity::Error);
    assert_eq!(
        file_lines.invariant(),
        Some("INV-BOUNDED-STRUCTURAL-COMPLEXITY")
    );
    assert_eq!(file_lines.count(RuleOption::MaxFileProdLines), Some(1200));
    assert_eq!(file_lines.count(RuleOption::MaxFileProdLinesError), None);
    let cognitive = custom
        .settings
        .rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
    assert_eq!(cognitive.limit(RuleOption::MaxCognitiveComplexity), 42);
    assert_eq!(
        custom
            .settings
            .rule(BuiltinRuleId::DesignDepthFieldLeak)
            .names(RuleOption::GuardedTypes),
        ["Account"]
    );
    let sources: Vec<_> = cognitive
        .effective()
        .into_iter()
        .map(|s| (s.name, s.source))
        .collect();
    assert!(
        sources.contains(&("severity".to_owned(), None)),
        "{sources:?}"
    );
    assert!(
        sources.contains(&(
            "max_cognitive_complexity".to_owned(),
            Some("a.yaml".to_owned())
        )),
        "{sources:?}"
    );

    let cognitive = "syntax.cognitive_complexity_exceeded";
    let file_lines = "syntax.file_prod_lines_exceeded";
    let invalid: &[(&str, String, &str)] = &[
        ("unknown_rule_id", "settings:\n  syntax.nope:\n    enabled: false\n".into(), "not a built-in rule id"),
        ("repository_rule_id", "rules:\n  - id: ARCH-X\n    kind: forbid_cycles\nsettings:\n  ARCH-X:\n    enabled: false\n".into(), "repository rules"),
        ("unknown_option", format!("settings:\n  {cognitive}:\n    bogus: 1\n"), "unknown option 'bogus'"),
        ("string_count", format!("settings:\n  {cognitive}:\n    max_cognitive_complexity: ten\n"), "an integer in 1..=1000"),
        ("zero_count", format!("settings:\n  {cognitive}:\n    max_cognitive_complexity: 0\n"), "an integer in 1..=1000"),
        ("count_above_bound", format!("settings:\n  {cognitive}:\n    max_cognitive_complexity_ceiling: 18446744073709551615\n"), "an integer in 1..=1000"),
        ("overlap_above_stored_tests", "settings:\n  duplicates.classifier_overlap:\n    min_literal_tests: 33\n".into(), "an integer in 1..=32"),
        ("repository_id_is_builtin","rules:\n  - id: syntax.parse\n    kind: forbid_cycles\n".into(), "built-in rule id"),
        ("names_wrong_type", "settings:\n  arch.design_depth.field_leak:\n    guarded_types: 5\n".into(), "list of non-empty strings"),
        ("ceiling_below_limit", format!("settings:\n  {cognitive}:\n    max_cognitive_complexity: 30\n    max_cognitive_complexity_ceiling: 25\n"), "must be >="),
        ("error_below_warn", format!("settings:\n  {file_lines}:\n    max_file_prod_lines: 800\n    max_file_prod_lines_error: 400\n"), "must be >="),
        ("opt_in_without_limit", format!("settings:\n  {file_lines}:\n    enabled: true\n"), "'max_file_prod_lines' is required"),
        ("empty_invariant", format!("settings:\n  {cognitive}:\n    invariant: \"  \"\n"), "invariant must not be empty"),
        ("legacy_complexity", "complexity:\n  max_cognitive_complexity: 30\n".into(), "'complexity' was removed"),
        ("legacy_design_depth", "design_depth:\n  tangle_max_members: 5\n".into(), "'design_depth' was removed"),
        ("legacy_disabled_rules", "disabled_rules:\n  - syntax.parse\n".into(), "'disabled_rules' was removed"),
        ("legacy_unused_public_api", "unused_public_api: true\n".into(), "'unused_public_api' was removed"),
    ];
    for (label, yaml, needle) in invalid {
        let err = architecture_from_lint_yaml(&[("bad.yaml", yaml)])
            .expect_err(&format!("{label}: expected failure"));
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}: {err}");
        assert!(err.to_string().contains(needle), "{label}: {err}");
        // Per-file `acdd validate` reaches the same validator with the same diagnostic.
        let file_err = validate_lint_file_yaml("bad.yaml", yaml).expect_err(label);
        assert_eq!(file_err.to_string(), err.to_string(), "{label}");
    }
    // One common-settings decoder: a null or wrong-typed common value fails with the decoder's own
    // message for a built-in `settings:` entry, a `.acdd/lint` rule entry, and an `acdd-rule` block.
    for common in [
        "enabled: null",
        "enabled: \"no\"",
        "severity: null",
        "severity: fatal",
        "invariant: null",
        "invariant: [x]",
    ] {
        let decoded = serde_yaml::from_str::<serde_yaml::Value>(common).unwrap();
        let expected = serde_yaml::from_value::<CommonSettings>(decoded)
            .unwrap_err()
            .to_string();
        let builtin = format!("settings:\n  {cognitive}:\n    {common}\n");
        let repository = format!("rules:\n  - id: R1\n    kind: forbid_cycles\n    {common}\n");
        for yaml in [&builtin, &repository] {
            let err = architecture_from_lint_yaml(&[("bad.yaml", yaml)]).unwrap_err();
            assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{yaml}");
            assert!(err.to_string().contains(&expected), "{expected} <- {err}");
            let file_err = validate_lint_file_yaml("bad.yaml", yaml).unwrap_err();
            assert_eq!(file_err.to_string(), err.to_string(), "{yaml}");
        }
        let block = format!("# R\n\n```acdd-rule\nid: R1\nkind: forbid_cycles\n{common}\n```\n");
        let docs = extract_with_details_with_zones("docs/r.md", &block, 0.0, &[], None).unwrap();
        let message = docs[0].1["arch_rule_errors"][0]["message"]
            .as_str()
            .unwrap();
        assert!(message.contains(&expected), "{expected} <- {message}");
    }
    // Repository rules resolve their own defaults and persist the same flat entry shape.
    let rules = architecture_from_lint_yaml(&[(
        "r.yaml",
        "rules:\n  - id: R1\n    kind: forbid_cycles\n  - id: R2\n    kind: forbid_cycles\n    enabled: false\n    severity: warn\n",
    )])
    .unwrap();
    assert!(rules.rules[0].enabled() && rules.rules[0].severity() == LintSeverity::Error);
    assert!(!rules.rules[1].enabled() && rules.rules[1].severity() == LintSeverity::Warn);
    let persisted = serde_json::to_value(&rules).unwrap();
    assert_eq!(persisted["rules"][1]["enabled"], false, "{persisted}");
    assert_eq!(
        serde_json::from_value::<ArchitectureConfig>(persisted).unwrap(),
        rules
    );

    // The persisted adapter path validates through the same owner (no input-sized fixture work).
    let persisted: ArchitectureConfig = serde_json::from_value(serde_json::json!({
        "settings": {cognitive: {"options": {"max_cognitive_complexity_ceiling": 18446744073709551615u64}, "source": "x.yaml"}}
    }))
    .unwrap();
    assert!(persisted
        .validate()
        .unwrap_err()
        .to_string()
        .contains("1..=1000"));

    let both = format!("settings:\n  {cognitive}:\n    max_cognitive_complexity: 30\n");
    let err = architecture_from_lint_yaml(&[("a.yaml", &both), ("b.yaml", &both)]).unwrap_err();
    assert!(
        err.to_string().contains("a.yaml") && err.to_string().contains("b.yaml"),
        "{err}"
    );

    assert_eq!(NodeDetailKey::COGNITIVE_COMPLEXITY, "cognitive_complexity");
    assert_eq!(NodeDetailKey::MAX_NESTING_DEPTH, "max_nesting_depth");
    assert_eq!(NodeDetailKey::FACT_LIMIT_EXCEEDED, "fact_limit_exceeded");
}

#[test]
fn language_hardcode_zone_option_validates_against_declared_zones() {
    let rule = "arch.language_hardcode";
    let zones = "zones:\n  shared:\n    - \"src/**\"\n  other:\n    - \"lib/**\"\n";
    let table: &[(&str, String, Option<&str>)] = &[
        (
            "declared",
            format!("{zones}settings:\n  {rule}:\n    zones: [shared, other]\n"),
            None,
        ),
        (
            "empty_list",
            format!("{zones}settings:\n  {rule}:\n    zones: []\n"),
            None,
        ),
        (
            "undeclared",
            format!("{zones}settings:\n  {rule}:\n    zones: [shared, nope]\n"),
            Some("undeclared zone 'nope'; declared zones: other, shared"),
        ),
        (
            "declared_in_no_file",
            format!("settings:\n  {rule}:\n    zones: [shared]\n"),
            Some("undeclared zone 'shared'; declared zones: (none)"),
        ),
        (
            "wrong_type",
            format!("{zones}settings:\n  {rule}:\n    zones: 3\n"),
            Some("a list of declared zone names"),
        ),
        (
            "blank_name",
            format!("{zones}settings:\n  {rule}:\n    zones: [\" \"]\n"),
            Some("a list of declared zone names"),
        ),
    ];
    for (label, yaml, failure) in table {
        let merged = architecture_from_lint_yaml(&[("z.yaml", yaml)]);
        match failure {
            None => {
                let cfg = merged.expect(label);
                let effective = cfg.settings.rule(rule.parse().unwrap()).effective();
                assert_eq!(effective.last().unwrap().name, "zones", "{label}");
            }
            Some(needle) => {
                let err = merged.expect_err(label);
                assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}: {err}");
                assert!(err.to_string().contains(needle), "{label}: {err}");
            }
        }
    }
    // The persisted adapter policy keeps a declared zone and fails closed on one its architecture no longer declares.
    let root = std::path::Path::new("/ws");
    let adapter = Adapter {
        roots: vec![root.to_path_buf()],
        architecture: architecture_from_lint_yaml(&[("z.yaml", &table[0].1)]).unwrap(),
        ..Default::default()
    };
    let mut persisted = policy(root, &adapter);
    let restored = read_policy_from_value(root, &persisted).unwrap();
    assert_eq!(restored.architecture, adapter.architecture);
    persisted["architecture"]["zones"]
        .as_object_mut()
        .unwrap()
        .remove("other");
    let err = read_policy_from_value(root, &persisted).unwrap_err();
    let code = err
        .downcast_ref::<acdd_core::errors::AcddError>()
        .map(|e| e.code);
    assert_eq!(code, Some(ErrorCode::WorkflowSchemaInvalid), "{err:#}");
    assert!(
        format!("{err:#}").contains("undeclared zone 'other'; declared zones: shared"),
        "{err:#}"
    );
    // A standalone lint file cannot see zones declared elsewhere, so only the merge checks zone names; the zones
    // may be declared by a different file than the one holding the settings.
    validate_lint_file_yaml(
        "s.yaml",
        &format!("settings:\n  {rule}:\n    zones: [shared]\n"),
    )
    .unwrap();
    let split = [
        ("z.yaml", zones.to_owned()),
        (
            "s.yaml",
            format!("settings:\n  {rule}:\n    zones: [other]\n"),
        ),
    ];
    let files: Vec<(&str, &str)> = split.iter().map(|(p, y)| (*p, y.as_str())).collect();
    let cfg = architecture_from_lint_yaml(&files).unwrap();
    assert_eq!(
        cfg.settings
            .rule(rule.parse().unwrap())
            .names(RuleOption::Zones),
        ["other"]
    );
    assert_eq!(
        cfg.settings.zone_refs().collect::<Vec<_>>(),
        [(rule, "zones", "other")]
    );
    assert!(ArchitectureConfig::default()
        .settings
        .rule(rule.parse().unwrap())
        .names(RuleOption::Zones)
        .is_empty());
}

#[cfg(feature = "lang-rust")]
#[test]
fn single_pass_ast_cognitive_metrics_and_statement_fingerprints_contract() {
    let rust_src = r#"
pub enum Code { A, B, C, D, E, F }

pub fn flat_router(c: Code) -> i32 {
    match c {
        Code::A => 1,
        Code::B => 2,
        Code::C => 3,
        Code::D => 4,
        Code::E => 5,
        Code::F => 6,
    }
}

pub fn deeply_nested(items: &[i32]) -> i32 {
    let mut sum = 0;
    for item in items {
        if *item > 0 {
            if *item % 2 == 0 {
                sum += *item;
            }
        }
    }
    sum
}

pub fn single_line_call(a: i32, b: i32) -> i32 {
    let res = helper(a, b);
    res
}

pub fn wrapped_call_with_comments(a: i32, b: i32) -> i32 {
    let res = helper(
        a, // first arg
        b,
    );
    res
}

pub fn renamed_locals_type2(first: i32, second: i32) -> i32 {
    let computed_output = helper(first, second);
    computed_output
}

pub fn different_callee_distinct(a: i32, b: i32) -> i32 {
    let res = other_helper(a, b);
    res
}

pub fn method_a(x: Foo) {
    let v = x.alpha();
    consume(v);
}

pub fn method_b(y: Foo) {
    let w = y.beta();
    consume(w);
}
"#;
    let typed = ast::extract_typed("src/sample.rs", "rust", rust_src).unwrap();

    let flat_node = typed
        .nodes
        .iter()
        .find(|n| n.name == "flat_router")
        .unwrap();
    assert_eq!(
        flat_node.details[NodeDetailKey::COGNITIVE_COMPLEXITY].as_u64(),
        Some(1),
        "flat match table must score +1 regardless of arm count: {}",
        flat_node.details
    );
    assert_eq!(
        flat_node.details[NodeDetailKey::MAX_NESTING_DEPTH].as_u64(),
        Some(1)
    );

    let nested_node = typed
        .nodes
        .iter()
        .find(|n| n.name == "deeply_nested")
        .unwrap();
    assert_eq!(
        nested_node.details[NodeDetailKey::COGNITIVE_COMPLEXITY].as_u64(),
        Some(6),
        "for(+1+0) + if(+1+1) + if(+1+2) = 6: {}",
        nested_node.details
    );
    assert_eq!(
        nested_node.details[NodeDetailKey::MAX_NESTING_DEPTH].as_u64(),
        Some(3)
    );

    let single_node = typed
        .nodes
        .iter()
        .find(|n| n.name == "single_line_call")
        .unwrap();
    let wrapped_node = typed
        .nodes
        .iter()
        .find(|n| n.name == "wrapped_call_with_comments")
        .unwrap();

    let single_fp = typed
        .statement_fingerprints
        .iter()
        .find(|fp| fp.node_id == single_node.id)
        .expect("single_line_call fingerprints");
    let wrapped_fp = typed
        .statement_fingerprints
        .iter()
        .find(|fp| fp.node_id == wrapped_node.id)
        .expect("wrapped_call_with_comments fingerprints");
    assert_eq!(single_fp.statements.len(), 2);
    assert_eq!(wrapped_fp.statements.len(), 2);
    assert_eq!(
        single_fp.statements[0].hash, wrapped_fp.statements[0].hash,
        "multi-line wrapped call with trailing comma and inline comment must normalize to single-line hash"
    );
    assert!(
        wrapped_fp.statements[0].end_line > wrapped_fp.statements[0].line,
        "wrapped call statement must collapse into one span"
    );

    let renamed_node = typed
        .nodes
        .iter()
        .find(|n| n.name == "renamed_locals_type2")
        .unwrap();
    let other_callee_node = typed
        .nodes
        .iter()
        .find(|n| n.name == "different_callee_distinct")
        .unwrap();
    let method_a_node = typed.nodes.iter().find(|n| n.name == "method_a").unwrap();
    let method_b_node = typed.nodes.iter().find(|n| n.name == "method_b").unwrap();

    let fps = &typed.statement_fingerprints;
    let renamed_fp = fps.iter().find(|fp| fp.node_id == renamed_node.id).unwrap();
    let other_callee_fp = fps
        .iter()
        .find(|fp| fp.node_id == other_callee_node.id)
        .unwrap();
    let method_a_fp = fps
        .iter()
        .find(|fp| fp.node_id == method_a_node.id)
        .unwrap();
    let method_b_fp = fps
        .iter()
        .find(|fp| fp.node_id == method_b_node.id)
        .unwrap();

    assert_eq!(
        single_fp.statements[0].hash, renamed_fp.statements[0].hash,
        "Type-2 local identifier alpha-normalization must match renamed locals with same callee"
    );
    assert_eq!(
        single_fp.statements[1].hash, renamed_fp.statements[1].hash,
        "Type-2 return local identifier must alpha-normalize identically"
    );
    assert_ne!(
        single_fp.statements[0].hash, other_callee_fp.statements[0].hash,
        "Type-2 normalization must preserve distinct call targets"
    );
    assert_ne!(
        method_a_fp.statements[0].hash, method_b_fp.statements[0].hash,
        "Type-2 normalization must preserve distinct method/field names"
    );

    let encoded = encode_facts(&typed).unwrap();
    let mut decoded: TypedFacts = decode_facts(&encoded).unwrap();
    if let Some(skel_blob) = acdd_index::typed_facts::encode_statement_skeletons(&typed.facts) {
        let skels = acdd_index::typed_facts::decode_statement_skeletons(&skel_blob).unwrap();
        for (entry, (_, hashes)) in decoded
            .facts
            .statement_fingerprints
            .iter_mut()
            .zip(skels.iter())
        {
            for (stmt, &h) in entry.statements.iter_mut().zip(hashes.iter()) {
                stmt.skeleton_hash = h;
            }
        }
    }
    assert_eq!(
        decoded.facts.statement_fingerprints,
        typed.facts.statement_fingerprints
    );

    let mut m1 = ast::search::PreparedAstMatcher::new("rust", "helper($A, $B)").unwrap();
    let mut m2 = ast::search::PreparedAstMatcher::new("rust", "other_helper($A, $B)").unwrap();
    let sample_src = "fn f() { helper(1, 2); helper(3, 4); other_helper(5, 6); }\n";
    let ok_pages = ast::search::search_matchers_in_source(
        &mut [&mut m1, &mut m2],
        sample_src,
        "src/sample.rs",
        10,
        std::time::Instant::now() + std::time::Duration::from_secs(2),
    )
    .unwrap();
    assert_eq!(ok_pages.len(), 2);
    assert!(ok_pages[0].page.complete && !ok_pages[0].page.work_limited);
    assert_eq!(ok_pages[0].page.items.len(), 2);
    assert_eq!(ok_pages[1].page.items.len(), 1);

    let limited = ast::search::search_matchers_in_source(
        &mut [&mut m1],
        sample_src,
        "src/sample.rs",
        1,
        std::time::Instant::now() + std::time::Duration::from_secs(2),
    )
    .unwrap();
    assert!(
        !limited[0].page.complete,
        "limit=1 with 2 matches must report incomplete"
    );

    let timed_out = ast::search::search_matchers_in_source(
        &mut [&mut m1],
        sample_src,
        "src/sample.rs",
        10,
        std::time::Instant::now() - std::time::Duration::from_secs(1),
    )
    .unwrap();
    assert!(
        timed_out[0].page.work_limited,
        "expired deadline must report work_limited"
    );
}

#[test]
fn rule_and_zone_sources_record_declaring_lines_for_every_layout() {
    let yaml = "# header\nzones:\n  app:\n    - \"src/**\"\n  \"quoted\":\n    - \"q/**\"\nrules:\n  - id: LINT-A\n    kind: forbid_cycles\n  - id: LINT-B\n    message: |\n      rules:\n      - id: fake\n    kind: forbid_cycles\n";
    let cfg = architecture_from_lint_yaml(&[(".acdd/lint/r.yaml", yaml)]).unwrap();
    let at = |line| acdd_core::lint::RuleSource {
        path: ".acdd/lint/r.yaml".to_owned(),
        line,
    };
    let rules: Vec<_> = cfg.rule_sources.iter().collect();
    assert_eq!(
        rules,
        [
            (&"LINT-A".to_owned(), &at(8)),
            (&"LINT-B".to_owned(), &at(10))
        ]
    );
    let zones: Vec<_> = cfg.zone_sources.iter().collect();
    assert_eq!(
        zones,
        [(&"app".to_owned(), &at(3)), (&"quoted".to_owned(), &at(5))]
    );
    let persisted: ArchitectureConfig =
        serde_json::from_value(serde_json::to_value(&cfg).unwrap()).unwrap();
    assert_eq!(persisted, cfg);

    // Every layout reports each rule's and zone's own start line: flow (inline, next-line, root),
    // quoted and escaped keys, and plain scalars holding quotes or dashes before later entries.
    let at = |path: &str, line| acdd_core::lint::RuleSource {
        path: path.to_owned(),
        line,
    };
    let plain = "rules:\n- id: P\n  kind: forbid_cycles\n  message: Example, \"unfinished\n- id: P2\n  kind: forbid_cycles\n  message: Example - 'unfinished\nzones:\n  plain_zone: [\"p/**\"]\n";
    for (path, yaml, want_rules, want_zones) in [
        ("f.yaml", "# c\nzones: { flow_zone: [\"a/**\"] }\nrules: [{id: F, kind: forbid_cycles}]\n", vec![("F", 3)], vec![("flow_zone", 2)]),
        ("q.yaml", "--- # header\n\"zones\":\n  \"api\\u003Aedge\":\n    - \"a/**\"\n\"\\u0072ules\":\n  - id: Q\n    kind: forbid_cycles\n... # end\n", vec![("Q", 6)], vec![("api:edge", 3)]),
        ("n.yaml", "zones:\n  {\n  flow_zone: [\"a/**\"]\n  }\nrules:\n  [\n  {id: N, kind: forbid_cycles},\n  {id: N2, kind: forbid_cycles}\n  ]\n", vec![("N", 7), ("N2", 8)], vec![("flow_zone", 3)]),
        ("r.yaml", "# root flow\n{\nrules: [{id: RF, kind: forbid_cycles}],\nzones: {root_zone: [\"u/**\"]}\n}\n", vec![("RF", 3)], vec![("root_zone", 4)]),
        ("p.yaml", plain, vec![("P", 2), ("P2", 5)], vec![("plain_zone", 9)]),
        // Aliased keys resolve to their anchored scalar and keep their own alias line.
        ("ar.yaml", "zones:\n  &section rules: [\"src/**\"]\n*section:\n  - id: ALIAS-RULE\n    kind: forbid_cycles\n", vec![("ALIAS-RULE", 4)], vec![("rules", 2)]),
        ("as.yaml", "rules:\n  - id: ALIAS-ZONE\n    kind: forbid_cycles\n    message: &key alias_zone\n  - id: ZONE-CONTROL\n    kind: forbid_cycles\n    message: &section zones\n*section:\n  *key : [\"src/**\"]\n  direct: [\"src/**\"]\n", vec![("ALIAS-ZONE", 2), ("ZONE-CONTROL", 5)], vec![("alias_zone", 9), ("direct", 10)]),
        ("ak.yaml", "rules:\n  - id: ALIAS-ZONE\n    kind: forbid_cycles\n    message: &key alias_zone\nzones:\n  *key : [\"src/**\"]\n  direct: [\"src/**\"]\n", vec![("ALIAS-ZONE", 2)], vec![("alias_zone", 6), ("direct", 7)]),
    ] {
        let cfg = architecture_from_lint_yaml(&[(path, yaml)]).unwrap();
        for (id, line) in want_rules {
            assert_eq!(cfg.rule_sources[id], at(path, line), "{path} {id}");
        }
        for (zone, line) in want_zones {
            assert_eq!(cfg.zone_sources[zone], at(path, line), "{path} {zone}");
        }
    }

    // acdd-rule blocks report each entry's own start line; a single mapping reports fence_line + 1.
    let header = "# R\n\n```acdd-rule\n--- # header\n- id: R1\n  kind: forbid_cycles\n- id: R2\n  kind: forbid_cycles\n... # end\n```\n";
    let flow_root =
        "# R\n\n```acdd-rule\n[{id: R1, kind: forbid_cycles}, {id: R2, kind: not_a_kind}]\n```\n";
    let single =
        "# R\n\n```acdd-rule\nid: INVALID-MAP\nkind: no_such_kind\nrules:\n  - unexpected\n```\n";
    let quoted_flow = "# R\n\n```acdd-rule\n[{id: R1, kind: forbid_cycles, message: \"a\n- id: fake\n b\"},\n {id: R2, kind: not_a_kind}]\n```\n";
    let plain_flow = "# R\n\n```acdd-rule\n[{id: R1, kind: forbid_cycles, message: plain\n- continuation}, {id: R2, kind: not_a_kind}]\n```\n";
    let multiline_flow = "# R\n\n```acdd-rule\n[\n  {id: R1, kind: forbid_cycles},\n  {id: R2, kind: not_a_kind}\n]\n```\n";
    let plain_block = "# R\n\n```acdd-rule\n- id: R1\n  kind: forbid_cycles\n  message: Example - 'unfinished\n- id: R2\n  kind: not_a_kind\n- id: R3\n  kind: forbid_cycles\n  message: |\n    - id: fake\n- id: R4\n  kind: not_a_kind\n```\n";
    let dash_alone = "# R\n\n```acdd-rule\n-\n  id: R1\n  kind: forbid_cycles\n-\n  id: R2\n  kind: not_a_kind\n```\n";
    let single_no_id = "# R\n\n```acdd-rule\nkind: forbid_cycles\nrules:\n  - unexpected\n```\n";
    for (doc, want_rules, want_errors) in [
        (quoted_flow, vec![4], vec![7]),
        (plain_flow, vec![4], vec![5]),
        (multiline_flow, vec![5], vec![6]),
        (plain_block, vec![4, 9], vec![7, 13]),
        (dash_alone, vec![5], vec![8]),
        (single, vec![], vec![4]),
        (single_no_id, vec![], vec![4]),
        (header, vec![5, 7], vec![]),
        (flow_root, vec![4], vec![4]),
    ] {
        let docs = extract_with_details_with_zones("docs/r.md", doc, 0.0, &[], None).unwrap();
        let lines = |key: &str| -> Vec<u64> {
            docs[0].1[key].as_array().map_or(vec![], |entries| {
                entries
                    .iter()
                    .map(|e| e["line"].as_u64().unwrap())
                    .collect()
            })
        };
        assert_eq!(lines("arch_rules"), want_rules, "{doc}");
        assert_eq!(lines("arch_rule_errors"), want_errors, "{doc}");
    }

    // A multi-rule acdd-rule block reports each entry's own line (fence on line 3, YAML from line 4).
    let block = "# R\n\n```acdd-rule\n- id: R1\n  kind: forbid_cycles\n- id: R2\n  kind: not_a_kind\n- id: R1\n  kind: forbid_cycles\n- id: R3\n  kind: forbid_cycles\n```\n";
    let docs = extract_with_details_with_zones("docs/r.md", block, 0.0, &[], None).unwrap();
    let details = &docs[0].1;
    let rule_lines: Vec<_> = details["arch_rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["rule"]["id"].as_str().unwrap(),
                r["line"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(rule_lines, [("R1", 4), ("R3", 10)]);
    let error_lines: Vec<_> = details["arch_rule_errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["line"].as_u64().unwrap())
        .collect();
    assert_eq!(error_lines, [6, 8]);
}

#[test]
fn node_id_roundtrips_collision_anonymous_and_colon_names() {
    use acdd_index::models::NodeId;
    for (id, rendered) in [
        (
            NodeId::new("rs", "src/a.rs", 10, "foo"),
            "rs:src/a.rs:10:foo",
        ),
        (
            NodeId::new("rs", "src/a.rs", 10, "foo").with_column(12),
            "rs:src/a.rs:10:12:foo",
        ),
        (
            NodeId::new("rs", "src/a.rs", 10, "foo:col12"),
            "rs:src/a.rs:10:foo:col12",
        ),
        (
            NodeId::new("ts", "src/anonymous.ts", 1, "anonymous@1:16"),
            "ts:src/anonymous.ts:1:anonymous@1:16",
        ),
        (
            NodeId::new("ts", "a.ts", 3, "<anonymous>").with_column(7),
            "ts:a.ts:3:7:<anonymous>",
        ),
        (
            NodeId::new("rs", "name:with-colon.rs", 1, "A::b:c"),
            "rs:name:with-colon.rs:1:A::b:c",
        ),
        (
            NodeId::new("py", "captures/2025-04-30T12:34:56/config.py", 1, "answer")
                .with_column(12),
            "py:captures/2025-04-30T12:34:56/config.py:1:12:answer",
        ),
    ] {
        assert_eq!(id.to_string(), rendered);
        let column = NodeId::stored_column(rendered, id.path, id.line, id.name);
        assert_eq!(column, id.column, "{rendered}");
    }
    assert_eq!(
        NodeId::stored_column("module:src/a.rs", "src/a.rs", 1, "a"),
        None
    );
}

#[cfg(all(
    feature = "lang-go",
    feature = "lang-java",
    feature = "lang-php",
    feature = "lang-cpp",
    feature = "lang-typescript"
))]
#[test]
fn extractors_persist_explicit_language_visibility() {
    let go = "package p\nfunc Foo() {}\nfunc foo() {}\n";
    let java = "public class A {\n    public void run() {}\n    void hidden() {}\n    private void secret() {}\n}\ninterface I { void m(); private void p() {} }\n";
    let php = "<?php\nclass P {\n    public function pub() {}\n    function implicit() {}\n    private function priv() {}\n    protected function prot() {}\n}\n";
    let cpp = "class C {\n    void hidden();\npublic:\n    void open();\n};\nstruct S {\n    void s();\nprivate:\n    void t();\n};\nclass Split {\n    void secret();\n    template <class T> void tsecret(T) {}\npublic:\n    void visible();\n    template <class T> void topen(T) {}\n};\nvoid Split::secret() {}\nvoid Split::visible() {}\n";
    // Namespace-qualified (incl. C++17 nested) definitions; overloads of mixed access, incl. `const` (`name:line`).
    let cpp_qualified = "namespace open_api { struct Widget { void wrun(); }; }\nvoid open_api::Widget::wrun() {}\nnamespace api { void frun(); }\nvoid api::frun() {}\nclass Mixed {\npublic:\n    void go(int value);\nprivate:\n    void go(double value);\n};\nvoid Mixed::go(int value) {}\nvoid Mixed::go(double value) {}\nnamespace project::api { struct Widget { void run(); }; void publish(); }\nvoid project::api::Widget::run() {}\nvoid project::api::publish() {}\nclass Cv {\npublic:\n    void step(int value);\nprivate:\n    void step(int value) const;\n};\nvoid Cv::step(int value) {}\nvoid Cv::step(int value) const {}\n";
    let ts = "export default function () {}\nfunction helper() {}\n";
    for (path, language, source, public, private) in [
        ("p.go", "go", go, &["Foo"][..], &["foo"][..]),
        (
            "A.java",
            "java",
            java,
            &["run", "m"],
            &["hidden", "secret", "p"],
        ),
        ("p.php", "php", php, &["pub", "implicit"], &["priv", "prot"]),
        (
            "c.cpp",
            "cpp",
            cpp,
            &["open", "s", "visible", "topen"],
            &["hidden", "t", "secret", "tsecret"],
        ),
        (
            "n.cpp",
            "cpp",
            cpp_qualified,
            &[
                "wrun", "frun", "go:7", "go:11", "run", "publish", "step:18", "step:22",
            ],
            &["go:9", "go:12", "step:20", "step:23"],
        ),
        ("a.ts", "typescript", ts, &["anonymous@1:16"], &["helper"]),
    ] {
        let facts = ast::extract_typed(path, language, source)
            .unwrap()
            .into_public();
        // The persisted declaration fact and the single accessor give one answer for every
        // node of the name (a C++ declaration and its out-of-line definition alike).
        let visibility = |name: &str| {
            let nodes: Vec<_> = facts
                .nodes
                .iter()
                .filter(|n| n.name == name || format!("{}:{}", n.name, n.line) == name)
                .collect();
            assert!(!nodes.is_empty(), "{path}:{name}");
            nodes
                .iter()
                .map(|node| {
                    let persisted =
                        node.details.get(NodeDetailKey::IS_PUBLIC) == Some(&true.into());
                    let flag =
                        acdd_index::models::NodeDetailFlags::from_value(&node.details).is_public;
                    assert_eq!(persisted, flag, "{path}:{name}");
                    flag
                })
                .collect::<Vec<_>>()
        };
        assert!(
            public.iter().all(|n| visibility(n).iter().all(|&f| f)),
            "{path}"
        );
        assert!(
            private.iter().all(|n| visibility(n).iter().all(|&f| !f)),
            "{path}"
        );
    }
}
