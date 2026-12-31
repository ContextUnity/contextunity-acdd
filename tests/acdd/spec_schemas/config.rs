//! `acdd.yaml` `specs:` registry, confined ref resolution, `.acdd/lint/` merge, and workflow schema seam tests (AC-03).

use super::super::support::init_git_repo_on_branch;
use crate::common::cli::run_acdd_with_root;
use acdd::state_bridge::build_domain_providers;
use acdd_core::config::schema::{RoadmapColorMode, RoadmapDisplayConfig, RoadmapGroupBy};
use acdd_core::config::specs::RoadmapBadgeKey;
use acdd_core::config::{
    default_specs, load_adapter, load_adapter_report, policy, read_policy_from_value, SpecConfig,
};
use acdd_core::errors::ErrorCode;
use acdd_core::format::hash::sha256_hex;
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::spec::effective_spec_collections;
use acdd_state::validate::{validate_document, validate_workspace};
use acdd_state::workflow::schema::parse_workflow;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[test]
fn effective_spec_collections_falls_back_to_default_specs() {
    assert_eq!(
        effective_spec_collections(&BTreeMap::new()),
        default_specs()
    );
}

#[test]
fn acdd_yaml_specs_ref_base_roadmap_and_lint_dirs_matrix() {
    let dir = ScopedTempDir::create("acdd_cfg_pos").unwrap();
    let root = dir.path();

    fs::create_dir_all(root.join(".acdd/specs")).unwrap();
    fs::create_dir_all(root.join(".acdd/lint")).unwrap();
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::create_dir_all(root.join("docs/architecture")).unwrap();
    fs::write(
        root.join(".acdd/workflows/default.yaml"),
        "version: 2\ninherit: base\n",
    )
    .unwrap();

    let research_yaml = "\
workflow: code
roadmap: false
prefixes: [RES]
fields:
  type: object
  required: [question]
  properties:
    question: { type: string }
items:
  probes:
    item: probe
    fields:
      type: object
      required: [method]
      properties:
        method: { type: string }
  findings:
    fields:
      evidence: { type: array, items: { type: string } }
";
    fs::write(root.join(".acdd/specs/research.yaml"), research_yaml).unwrap();
    let pin = &sha256_hex(research_yaml.as_bytes())[..12];

    fs::write(
        root.join(".acdd/lint/01-zones.yaml"),
        "\
settings:
  dead_tails.unused_public_api:
    enabled: true
  syntax.cognitive_complexity_exceeded:
    severity: warn
    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY
zones:
  core: [\"crates/core/**\"]
  app: [\"src/app/**\"]
",
    )
    .unwrap();
    fs::write(
        root.join(".acdd/lint/02-rules.yaml"),
        "\
rules:
  - id: INV-APP-NO-CORE
    severity: error
    kind: forbid_dependency
    from: { zones: [app] }
    to: { zones: [core] }
",
    )
    .unwrap();

    fs::write(
        root.join("acdd.yaml"),
        format!(
            "\
roots: [.]
specs_dirs: [.acdd/specs]
lint_dirs: [.acdd/lint]
specs:
  milestones:
    base: contract
    path: docs/milestones
    prefixes: [AC]
    digits: 3
    roadmap: true
    fields:
      services: {{ type: array, items: {{ type: string }} }}
      priority: {{ type: string, enum: [high, medium, low] }}
  memories:
    base: memory
    path: docs/memories
  research:
    ref: research
    path: docs/research
    fields:
      owner: {{ type: string }}
  pinned:
    ref: .acdd/specs/research.yaml:{pin}
    path: extensions/*/docs/research
    prefixes: [PIN]
roadmap:
  badges: [services, priority, readiness]
  group_by: wave
  color: always
"
        ),
    )
    .unwrap();

    let adapter = load_adapter(root, None).expect("valid acdd.yaml + specs_dirs + lint_dirs");
    assert_eq!(adapter.specs.len(), 4);
    assert_eq!(adapter.specs_dirs, vec![".acdd/specs"]);
    assert_eq!(adapter.lint_dirs, vec![".acdd/lint"]);
    assert_eq!(
        adapter.roadmap,
        RoadmapDisplayConfig {
            badges: vec![
                RoadmapBadgeKey::Field("services".to_owned()),
                RoadmapBadgeKey::Field("priority".to_owned()),
                RoadmapBadgeKey::Readiness,
            ],
            group_by: Some(RoadmapGroupBy::Wave),
            color: RoadmapColorMode::Always,
        }
    );

    let milestones = &adapter.specs["milestones"];
    assert_eq!(
        milestones.effective_builtin_base(Some("milestones")),
        Some("contract")
    );
    assert_eq!(milestones.prefixes, vec!["AC"]);
    assert_eq!(milestones.digits, 3);
    assert!(milestones.effective_roadmap(Some("milestones")));
    assert!(milestones.fields.as_ref().is_some_and(
        |s| s.properties.contains_key("services") && s.properties.contains_key("priority")
    ));

    let memories = &adapter.specs["memories"];
    assert_eq!(
        memories.effective_builtin_base(Some("memories")),
        Some("memory")
    );
    assert!(!memories.effective_roadmap(Some("memories")));

    let research = &adapter.specs["research"];
    assert_eq!(research.workflow.as_deref(), Some("code"));
    assert!(!research.effective_roadmap(Some("research")));
    assert_eq!(research.prefixes, vec!["RES"]);
    let r_fields = research.fields.as_ref().expect("merged fields");
    assert!(r_fields.properties.contains_key("question"));
    assert!(r_fields.properties.contains_key("owner"));
    assert_eq!(r_fields.required, vec!["question"]);
    assert_eq!(
        research.items["probes"].effective_item_token("probes"),
        "probe"
    );
    assert_eq!(
        research.items["findings"].effective_item_token("findings"),
        "findings"
    );

    let pinned = &adapter.specs["pinned"];
    assert_eq!(pinned.prefixes, vec!["PIN"]);
    assert!(!adapter.digest.is_empty());

    // Persisted policy roundtrip preserves specs, specs_dirs, lint_dirs, roadmap, and architecture.
    let persisted = serde_json::to_value(policy(root, &adapter)).expect("serialize policy");
    let restored = read_policy_from_value(root, &persisted).expect("roundtrip adapter policy");
    assert_eq!(restored.specs, adapter.specs);
    assert_eq!(restored.specs_dirs, adapter.specs_dirs);
    assert_eq!(restored.lint_dirs, adapter.lint_dirs);
    assert_eq!(restored.roadmap, adapter.roadmap);
    assert_eq!(restored.index_zones, adapter.index_zones);

    // acdd validate validates workspace + individual lint_dirs and specs_dirs YAML files cleanly.
    let providers = build_domain_providers(root, &adapter, None, Vec::new()).unwrap();
    let ws_val = validate_workspace(root, None, None, &providers).unwrap();
    assert!(ws_val.valid, "{ws_val:?}");
    let lint_val = validate_document(
        root,
        Path::new(".acdd/lint/02-rules.yaml"),
        None,
        None,
        &providers,
    )
    .unwrap();
    assert!(lint_val.valid, "{lint_val:?}");
    let spec_val = validate_document(
        root,
        Path::new(".acdd/specs/research.yaml"),
        None,
        None,
        &providers,
    )
    .unwrap();
    assert!(spec_val.valid, "{spec_val:?}");

    // Broken lint_dirs fails validate_workspace closed.
    fs::write(
        root.join(".acdd/lint/03-dup.yaml"),
        "zones:\n  core: [\"x/**\"]\n",
    )
    .unwrap();
    let bad_val = validate_workspace(root, None, None, &providers).unwrap();
    assert!(!bad_val.valid, "{bad_val:?}");
    fs::remove_file(root.join(".acdd/lint/03-dup.yaml")).unwrap();

    // Bad built-in settings and removed legacy keys fail validate_workspace closed through the core loader.
    for bad in [
        "settings:\n  syntax.cognitive_complexity_exceeded:\n    bogus: 1\n",
        "settings:\n  ARCH-CORE-LEAF:\n    enabled: false\n",
        "complexity:\n  max_cognitive_complexity: 30\n",
    ] {
        fs::write(root.join(".acdd/lint/03-bad.yaml"), bad).unwrap();
        let bad_settings = validate_workspace(root, None, None, &providers).unwrap();
        assert!(!bad_settings.valid, "{bad}: {bad_settings:?}");
    }
    fs::remove_file(root.join(".acdd/lint/03-bad.yaml")).unwrap();

    // acdd-code docs extractor handles glob spec_paths without acdd-state coupling.
    fs::create_dir_all(root.join("extensions/pkg/docs/research")).unwrap();
    fs::write(
        root.join("extensions/pkg/docs/research/PIN-001.md"),
        "---\ntitle: Probe\n---\n# Probe\n",
    )
    .unwrap();
    crate::acdd::support::build_code_map(root, &root.join(".acdd/code-map.sqlite"), None);
    let doc_sql = run_acdd_with_root(
        "--root",
        root,
        &[
            "--format",
            "json",
            "query",
            "sql",
            "SELECT doc_type FROM doc_sections WHERE path = 'extensions/pkg/docs/research/PIN-001.md'",
        ],
    );
    crate::common::assertions::assert_command_succeeded(&doc_sql);
    let doc_rows: serde_json::Value = serde_json::from_slice(&doc_sql.stdout).unwrap();
    assert_eq!(doc_rows["rows"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(doc_rows["rows"]["items"][0]["doc_type"], "contract");

    // Live repository acdd.yaml + .acdd/lint/ loads and passes strict validation.
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_report =
        load_adapter_report(repo_root, None).expect("live repo acdd.yaml + .acdd/lint");
    assert!(repo_report.linked_workspace_errors.is_empty());
    assert!(!repo_report.adapter.lint_dirs.is_empty());
}

#[test]
fn acdd_yaml_specs_lint_and_workflow_fail_closed_matrix() {
    let dir = ScopedTempDir::create("acdd_cfg_neg").unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".acdd/specs")).unwrap();
    fs::create_dir_all(root.join(".acdd/lint")).unwrap();

    // 1. Inline architecture: in acdd.yaml is rejected (no legacy shim).
    fs::write(
        root.join("acdd.yaml"),
        "roots: [.]\narchitecture:\n  zones:\n    core: [\"src/**\"]\n",
    )
    .unwrap();
    let err = load_adapter(root, None).unwrap_err();
    assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);

    // 2. Spec config validation failures (multi-hop base, base+ref, non-object schema, bad pin, traversal).
    let spec_cases: &[(&str, &str)] = &[
        (
            "multi_hop_base_value",
            "specs:\n  a:\n    base: custom\n    path: docs/a\n",
        ),
        (
            "base_and_ref_together",
            "specs:\n  a:\n    base: contract\n    ref: ok\n    path: docs/a\n",
        ),
        (
            "non_object_fields_schema",
            "specs:\n  a:\n    path: docs/a\n    fields:\n      type: string\n",
        ),
        (
            "ref_path_traversal",
            "specs:\n  a:\n    ref: ../escape.yaml\n    path: docs/a\n",
        ),
        (
            "ref_pin_mismatch",
            "specs:\n  a:\n    ref: .acdd/specs/ok.yaml:0000000\n    path: docs/a\n",
        ),
        (
            "external_spec_multi_hop_base",
            "specs:\n  a:\n    ref: bad_base\n    path: docs/a\n",
        ),
        (
            "external_spec_multi_hop_ref",
            "specs:\n  a:\n    ref: bad_ref\n    path: docs/a\n",
        ),
    ];
    fs::write(root.join(".acdd/specs/ok.yaml"), "roadmap: false\n").unwrap();
    fs::write(
        root.join(".acdd/specs/bad_base.yaml"),
        "base: contract\nroadmap: false\n",
    )
    .unwrap();
    fs::write(
        root.join(".acdd/specs/bad_ref.yaml"),
        "ref: ok\nroadmap: false\n",
    )
    .unwrap();

    for &(label, yaml) in spec_cases {
        fs::write(root.join("acdd.yaml"), yaml).unwrap();
        let err = load_adapter(root, None).unwrap_err();
        assert_eq!(err.code, ErrorCode::SpecSchemaInvalid, "{label}: {err}");
    }

    // 2b. Legacy `specs.<name>.profile` drift: state loads fail with a rename hint, index loads ignore it,
    // and index-owned keys stay strictly validated.
    let drifted = "specs:\n  a:\n    path: docs/a\n    profile: code\n";
    fs::write(root.join("acdd.yaml"), drifted).unwrap();
    let hint = load_adapter(root, None).unwrap_err().to_string();
    assert!(hint.contains("profile -> workflow"), "{hint}");
    init_git_repo_on_branch(root, "main");
    fs::write(root.join("src/lib.rs"), "pub fn base() -> i32 { 2 }\n").unwrap();
    for args in [
        &["build"][..],
        &["query", "analyze", "--mode", "cochange"],
        &["query", "impact", "--changes", "unstaged"],
        &["read", "--selector", "base", "src/lib.rs"],
    ] {
        let out = run_acdd_with_root("--root", root, args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {stderr}");
        assert!(out.status.success(), "{args:?}: {stderr}");
    }
    fs::write(root.join("acdd.yaml"), format!("roots: 5\n{drifted}")).unwrap();
    assert!(!run_acdd_with_root("--root", root, &["build"])
        .status
        .success());

    // 3. .acdd/lint/*.yaml collision matrix (duplicate zone, duplicate rule.id, conflicting scalar, traversal).
    fs::write(root.join("acdd.yaml"), "roots: [.]\n").unwrap();
    let lint_collision_cases: &[(&str, &str, &str)] = &[
        (
            "duplicate_zone",
            "zones:\n  core: [\"src/a/**\"]\n",
            "zones:\n  core: [\"src/b/**\"]\n",
        ),
        (
            "duplicate_rule_id",
            "zones:\n  core: [\"src/a/**\"]\nrules:\n  - id: R1\n    kind: doc_integrity\n",
            "rules:\n  - id: R1\n    kind: doc_integrity\n",
        ),
        (
            "conflicting_settings_for_one_rule",
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    severity: warn\n",
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    severity: error\n",
        ),
        (
            "conflicting_unused_public_api_enablement",
            "settings:\n  dead_tails.unused_public_api:\n    enabled: true\n",
            "settings:\n  dead_tails.unused_public_api:\n    enabled: false\n",
        ),
    ];
    for &(label, a_yaml, b_yaml) in lint_collision_cases {
        fs::write(root.join(".acdd/lint/a.yaml"), a_yaml).unwrap();
        fs::write(root.join(".acdd/lint/b.yaml"), b_yaml).unwrap();
        let out = run_acdd_with_root("--root", root, &["--format", "json", "lint"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_ne!(out.status.code(), Some(0), "{label}: {stderr}");
        assert!(
            !out.status.success() && stderr.contains("WORKFLOW_SCHEMA_INVALID"),
            "{label}: {stderr}"
        );
    }
    fs::remove_file(root.join(".acdd/lint/a.yaml")).unwrap();
    fs::remove_file(root.join(".acdd/lint/b.yaml")).unwrap();

    fs::write(
        root.join("acdd.yaml"),
        "roots: [.]\nlint_dirs: [../outside]\n",
    )
    .unwrap();
    assert_eq!(
        load_adapter(root, None).unwrap_err().code,
        ErrorCode::WorkflowSchemaInvalid
    );

    // 4. Symlinked spec ref and lint file fail closed.
    #[cfg(unix)]
    {
        let outside = ScopedTempDir::create("acdd_cfg_out").unwrap();
        fs::write(outside.path().join("ext.yaml"), "roadmap: false\n").unwrap();
        fs::write(
            outside.path().join("lint.yaml"),
            "zones:\n  x: [\"src/**\"]\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("ext.yaml"),
            root.join(".acdd/specs/sym.yaml"),
        )
        .unwrap();
        fs::write(
            root.join("acdd.yaml"),
            "specs:\n  a:\n    ref: sym\n    path: docs/a\n",
        )
        .unwrap();
        assert_eq!(
            load_adapter(root, None).unwrap_err().code,
            ErrorCode::SpecSchemaInvalid
        );

        std::os::unix::fs::symlink(
            outside.path().join("lint.yaml"),
            root.join(".acdd/lint/sym.yaml"),
        )
        .unwrap();
        fs::write(root.join("acdd.yaml"), "roots: [.]\n").unwrap();
        let sym_out = run_acdd_with_root("--root", root, &["--format", "json", "lint"]);
        let sym_err = String::from_utf8_lossy(&sym_out.stderr);
        assert_ne!(
            sym_out.status.code(),
            Some(0),
            "symlink lint file must fail closed: {sym_err}"
        );
        assert!(
            !sym_out.status.success() && sym_err.contains("WORKFLOW_SCHEMA_INVALID"),
            "symlink lint file must fail closed: {sym_err}"
        );
        fs::remove_file(root.join(".acdd/lint/sym.yaml")).unwrap();
    }

    // 5. Workflow YAML rejects duplicate specs: or roadmap: keys with ACDD_WORKFLOW_SCHEMA_INVALID.
    for bad_wf in [
        "version: 2\ninherit: base\nspecs:\n  milestones:\n    path: docs/milestones\n",
        "version: 2\ninherit: base\nroadmap:\n  color: always\n",
    ] {
        let err = parse_workflow(bad_wf).unwrap_err();
        assert_eq!(
            err.code,
            ErrorCode::WorkflowSchemaInvalid,
            "{bad_wf}: {err}"
        );
    }

    // Verify SpecConfig::default() preserves standard defaults.
    let def = SpecConfig::default();
    assert_eq!(def.digits, 3);
    assert!(def.effective_roadmap(None));
}

#[test]
fn explicit_adapter_state_db_collision_is_refused_even_when_root_config_is_clean() {
    let dir = ScopedTempDir::create("acdd_cfg_collision").unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/a.rs"), "fn a() {}\n").unwrap();
    fs::write(root.join("acdd.yaml"), "state_db: .acdd/state.sqlite\n").unwrap();
    fs::write(root.join("alt.yaml"), "state_db: out/index.sqlite\n").unwrap();
    let target = root.join("out/index.sqlite");
    let target_str = target.to_string_lossy().into_owned();
    let alt = root.join("alt.yaml");
    let alt_str = alt.to_string_lossy().into_owned();
    let collided = run_acdd_with_root(
        "--root",
        root,
        &["--db", &target_str, "--config", &alt_str, "build"],
    );
    let stderr = String::from_utf8_lossy(&collided.stderr);
    assert!(
        !collided.status.success() && stderr.contains("TASK_DATABASE_COLLISION"),
        "{stderr}"
    );
    assert!(!target.exists());
    let clean = run_acdd_with_root("--root", root, &["--db", &target_str, "build"]);
    crate::common::assertions::assert_command_succeeded(&clean);
}
