//! `acdd_core::config` adapter loading, spec collections, linked workspaces, and persisted policy contracts.

use crate::common::Workspace;
use acdd_core::config::constants::DEFAULT_IGNORED_NAMES;
use acdd_core::config::{
    load_adapter, load_adapter_report, policy, read_policy_from_value, resolve_code_db_path,
    resolve_state_db_path, Adapter, SpecConfig, ACDD_CONFIG_FILE,
};
use acdd_core::errors::ErrorCode;
use acdd_core::lint::ArchitectureConfig;
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;

#[test]
fn specs_collections_and_adapter_digest_isolation_matrix() {
    let _cleanup = Workspace::new();
    let dir = _cleanup.root().to_path_buf();

    let defaults = load_adapter(&dir, None).unwrap();
    assert_eq!(
        DEFAULT_IGNORED_NAMES.len(),
        DEFAULT_IGNORED_NAMES
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .len(),
        "DEFAULT_IGNORED_NAMES must not contain duplicates"
    );
    assert_eq!(
        defaults.specs["milestones"].path.as_deref(),
        Some("docs/milestones")
    );
    assert_eq!(defaults.specs["milestones"].workflow, None);
    assert_eq!(defaults.specs["plans"].path.as_deref(), Some("docs/plans"));
    assert_eq!(defaults.specs["plans"].workflow, None);
    assert!(defaults.specs["plans"].prefixes.is_empty());
    assert_eq!(defaults.workflows_dirs, [".acdd/workflows"]);
    assert_eq!(defaults.state_db, ".acdd/state.sqlite");
    assert_eq!(defaults.retain_traces, 20);
    assert_eq!(defaults.digest, "");

    std::fs::write(dir.join(ACDD_CONFIG_FILE), "# comment only\n").unwrap();
    assert_eq!(load_adapter(&dir, None).unwrap().digest, "");

    let base_yaml = "\
roots: [.]
specs:
  milestones:
    path: docs/milestones
    prefixes: [AC]
    digits: 3
  plans:
    path: docs/plans
    prefixes: [PLAN]
    digits: 3
modules:
  code: true
  docs: true
  state: true
";
    std::fs::write(dir.join(ACDD_CONFIG_FILE), base_yaml).unwrap();
    let base = load_adapter(&dir, None).unwrap();
    assert!(!base.digest.is_empty());

    // Non-index fields must NOT change adapter.digest.
    let invariant_yaml = "\
roots: [.]
state_db: .acdd/custom-state.sqlite
retain_traces: 99
workflows_dirs: [custom/workflows]
response: { page_size: 10 }
debug: true
specs:
  milestones:
    path: docs/milestones
    workflow: custom_workflow
    prefixes: [MS]
    digits: 5
  plans:
    path: docs/plans
    workflow: another_workflow
    prefixes: [PL]
    digits: 4
modules:
  code: true
  docs: true
  state: false
  blackboard: false
  domains:
    http: true
";
    std::fs::write(dir.join(ACDD_CONFIG_FILE), invariant_yaml).unwrap();
    let invariant = load_adapter(&dir, None).unwrap();
    assert_eq!(invariant.digest, base.digest);
    assert!(!invariant.modules.is_enabled("state"));
    assert!(!invariant.modules.is_enabled("blackboard"));
    assert!(invariant.modules.is_domain_enabled("http"));

    // Reordered keys must produce the exact same deterministic canonical digest.
    let reordered_yaml = "\
modules:
  docs: true
  code: true
specs:
  plans:
    path: docs/plans
  milestones:
    path: docs/milestones
roots: [.]
";
    std::fs::write(dir.join(ACDD_CONFIG_FILE), reordered_yaml).unwrap();
    let reordered = load_adapter(&dir, None).unwrap();
    assert_eq!(reordered.digest, base.digest);

    // Index-affecting toggles MUST change adapter.digest.
    for changed_yaml in [
        "roots: [.]\nmodules:\n  code: false\n  docs: true\n",
        "roots: [.]\nmodules:\n  code: true\n  docs: false\n",
        "roots: [.]\nspecs:\n  milestones:\n    path: docs/contracts\n  plans:\n    path: docs/plans\n",
    ] {
        std::fs::write(dir.join(ACDD_CONFIG_FILE), changed_yaml).unwrap();
        let changed = load_adapter(&dir, None).unwrap();
        assert_ne!(changed.digest, base.digest, "{changed_yaml}");
    }
    std::fs::create_dir_all(dir.join(".acdd/lint")).unwrap();
    std::fs::write(
        dir.join(".acdd/lint/rules.yaml"),
        "zones:\n  core: [\"crates/acdd-core/src/**\"]\nrules:\n  - id: r1\n    kind: doc_integrity\n",
    )
    .unwrap();
    std::fs::write(dir.join(ACDD_CONFIG_FILE), base_yaml).unwrap();
    let with_lint = load_adapter(&dir, None).unwrap();
    assert_ne!(with_lint.digest, base.digest);
    // Lint rules, settings, and allow entries are read live: only zone definitions enter the identity.
    let rules_path = dir.join(".acdd/lint/rules.yaml");
    for (yaml, same_identity) in [
        ("zones:\n  core: [\"crates/acdd-core/src/**\"]\nrules:\n  - id: r2\n    kind: doc_integrity\n", true),
        ("zones:\n  core: [\"crates/acdd-core/src/**\"]\nsettings:\n  cycles.scc:\n    enabled: false\nrules: []\n", true),
        ("zones:\n  core: [\"crates/acdd-index/src/**\"]\nrules:\n  - id: r1\n    kind: doc_integrity\n", false),
    ] {
        std::fs::write(&rules_path, yaml).unwrap();
        let digest = load_adapter(&dir, None).unwrap().digest;
        assert_eq!(digest == with_lint.digest, same_identity, "{yaml}");
    }
    std::fs::remove_dir_all(dir.join(".acdd/lint")).unwrap();

    // Overlapping specs paths by components must fail; sibling prefix names pass.
    std::fs::write(
        dir.join(ACDD_CONFIG_FILE),
        "specs:\n  a:\n    path: docs/specs\n  b:\n    path: docs/specs/sub\n",
    )
    .unwrap();
    assert!(load_adapter(&dir, None).is_err());

    std::fs::write(
        dir.join(ACDD_CONFIG_FILE),
        "specs:\n  a:\n    path: docs/specs\n  b:\n    path: docs/specs_v2\n",
    )
    .unwrap();
    let derived = load_adapter(&dir, None).unwrap();
    assert_eq!(derived.milestones, vec!["docs/milestones"]);
    assert_eq!(derived.plans, vec!["docs/plans"]);

    std::fs::write(
        dir.join(ACDD_CONFIG_FILE),
        "specs:\n  milestones:\n    path: custom/ms\n  plans:\n    path: custom/pl\n",
    )
    .unwrap();
    let derived_custom = load_adapter(&dir, None).unwrap();
    assert_eq!(derived_custom.milestones, vec!["custom/ms"]);
    assert_eq!(derived_custom.plans, vec!["custom/pl"]);
}

#[test]
fn strict_adapter_rejects_unknown_fields_and_invalid_linked_workspaces() {
    let _cleanup = Workspace::new();
    let dir = _cleanup.root().to_path_buf();

    // 1. deny_unknown_fields on AdapterFile (including removed inline architecture:), LinkedWorkspaceConfig, ScannerLimits -> WorkflowSchemaInvalid.
    for bad_yaml in [
        "unknown_top_level: true\n",
        "limits:\n  unknown_limit: 5\n",
        "linked_workspaces:\n  - name: dep\n    path: .\n    unknown_lw: 1\n",
        "architecture:\n  zones:\n    core: [\"crates/acdd-core/src/**\"]\n",
        "not: [valid: yaml\n",
    ] {
        std::fs::write(dir.join(ACDD_CONFIG_FILE), bad_yaml).unwrap();
        let err = load_adapter(&dir, None).unwrap_err();
        assert_eq!(
            err.code,
            ErrorCode::WorkflowSchemaInvalid,
            "{bad_yaml}: {err}"
        );
    }
    std::fs::write(dir.join(ACDD_CONFIG_FILE), "roots: [.]\n").unwrap();
    std::fs::create_dir_all(dir.join(".acdd/lint")).unwrap();
    for bad_lint_yaml in [
        "unknown_arch: 1\n",
        "zones:\n  core: [\"crates/acdd-core/**\"]\nrules:\n  - id: r1\n    kind: forbid_dependency\n    from:\n      zones: [\"missing\"]\n    to:\n      zones: [\"core\"]\n",
    ] {
        std::fs::write(dir.join(".acdd/lint/bad.yaml"), bad_lint_yaml).unwrap();
        let err = load_adapter(&dir, None).unwrap_err();
        assert_eq!(
            err.code,
            ErrorCode::WorkflowSchemaInvalid,
            "{bad_lint_yaml}: {err}"
        );
    }
    std::fs::remove_dir_all(dir.join(".acdd/lint")).unwrap();

    // 2. Unknown config keys are rejected via deny_unknown_fields -> WorkflowSchemaInvalid.
    for unknown_key in ["unknown_top_level_key", "bogus_config_key"] {
        let yaml = format!("{unknown_key}: bad_val\n");
        std::fs::write(dir.join(ACDD_CONFIG_FILE), &yaml).unwrap();
        let err = load_adapter(&dir, None).unwrap_err();
        assert_eq!(
            err.code,
            ErrorCode::WorkflowSchemaInvalid,
            "{unknown_key}: {err}"
        );
    }

    // 3. load_adapter_report linked_workspaces validation.
    let valid_ws = dir.join("valid_ws");
    let file_not_dir = dir.join("not_a_dir.txt");
    let _outside_cleanup = Workspace::new();
    let outside_dir = _outside_cleanup.root().to_path_buf();
    std::fs::create_dir_all(&valid_ws).unwrap();
    std::fs::write(&file_not_dir, "plain file").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside_dir, dir.join("symlink_ws")).unwrap();

    let lw_yaml = "\
linked_workspaces:
  - name: \"\"
    path: valid_ws
  - name: dup
    path: valid_ws
  - name: dup
    path: valid_ws
  - name: missing
    path: does_not_exist
  - name: file_target
    path: not_a_dir.txt
  - name: disabled_missing
    path: does_not_exist
    enabled: false
";
    let full_lw_yaml = if cfg!(unix) {
        format!("{lw_yaml}  - name: escaped\n    path: symlink_ws\n")
    } else {
        lw_yaml.to_owned()
    };
    std::fs::write(dir.join(ACDD_CONFIG_FILE), &full_lw_yaml).unwrap();

    // Backwards-compatible load_adapter succeeds with valid entries while skipping invalid ones.
    let non_strict = load_adapter(&dir, None).unwrap();
    assert_eq!(non_strict.linked_workspaces.len(), 1);
    assert_eq!(non_strict.linked_workspaces[0].name, "dup");

    // load_adapter_report surfaces every linked-workspace error directly.
    let report = load_adapter_report(&dir, None).unwrap();
    let expected_err_count = if cfg!(unix) { 5 } else { 4 };
    assert_eq!(
        report.linked_workspace_errors.len(),
        expected_err_count,
        "{:?}",
        report.linked_workspace_errors
    );
    assert!(
        report
            .linked_workspace_errors
            .iter()
            .any(|e| e.contains("duplicate")),
        "{:?}",
        report.linked_workspace_errors
    );

    // 4. resolve_state_db_path / resolve_code_db_path helpers.
    let mut adapter = Adapter::default();
    assert_eq!(
        resolve_state_db_path(&dir, &adapter),
        dir.join(".acdd/state.sqlite")
    );
    adapter.state_db = "custom/state.sqlite".to_owned();
    assert_eq!(
        resolve_state_db_path(&dir, &adapter),
        dir.join("custom/state.sqlite")
    );
    assert_eq!(
        resolve_code_db_path(&dir, None),
        dir.join(".acdd/code-map.sqlite")
    );
    assert_eq!(
        resolve_code_db_path(&dir, Some(Path::new(""))),
        dir.join(".acdd/code-map.sqlite")
    );
    assert_eq!(
        resolve_code_db_path(&dir, Some(Path::new("custom/code.sqlite"))),
        dir.join("custom/code.sqlite")
    );

    // 5. read_policy_from_value fails closed on malformed non-null fields, preserves architecture, & handles external adapter_path.
    let arch_cfg = serde_yaml::from_str::<ArchitectureConfig>(
        "zones:\n  core: [\"crates/acdd-core/src/**\"]\nrules:\n  - id: r1\n    kind: doc_integrity\n",
    )
    .unwrap();
    let mut base_adapter = Adapter {
        roots: vec![dir.clone()],
        architecture: arch_cfg.clone(),
        ..Default::default()
    };
    let external_cfg = outside_dir.join("external-adapter.yaml");
    std::fs::write(&external_cfg, "roots: [.]\n").unwrap();
    base_adapter.adapter_path = Some(external_cfg.clone());
    let valid_policy = policy(&dir, &base_adapter);
    let roundtripped = read_policy_from_value(&dir, &valid_policy).unwrap();
    assert_eq!(
        roundtripped.adapter_path.as_deref(),
        Some(acdd_core::fs::normalize_path(&external_cfg).as_path())
    );
    assert_eq!(roundtripped.architecture, arch_cfg);

    for (field, bad_value) in [
        ("linked_workspaces", json!("not-an-array")),
        ("owners", json!(42)),
        ("aliases", json!(["bad"])),
        ("milestones", json!({"bad": true})),
        ("plans", json!(123)),
        ("specs", json!(["not-a-map"])),
        ("workflows_dirs", json!(true)),
        ("workflows_dirs", json!(["../escape"])),
        ("state_db", json!(99)),
        ("state_db", json!("   ")),
        ("retain_traces", json!("five")),
        ("retain_traces", json!(0)),
        ("sensitive", json!("not-a-list")),
        ("adapter_version", json!(["v1"])),
        ("digest", json!(12345)),
        ("adapter_path", json!("")),
        ("adapter_path", json!("../escape.yaml")),
        ("architecture", json!("not-an-object")),
        ("architecture", json!({"zones": {"bad": ["../escape"]}})),
        (
            "architecture",
            json!({
                "rules": [{
                    "id": "r1",
                    "kind": "forbid_dependency",
                    "from": {"zones": ["missing"]},
                    "to": {"paths": ["src/**"]}
                }]
            }),
        ),
    ] {
        let mut tampered = valid_policy.clone();
        tampered[field] = bad_value;
        assert!(
            read_policy_from_value(&dir, &tampered).is_err(),
            "read_policy_from_value must fail closed on invalid '{field}'"
        );
    }
    #[cfg(unix)]
    {
        let link_cfg = outside_dir.join("link-adapter.yaml");
        std::os::unix::fs::symlink(&external_cfg, &link_cfg).unwrap();
        let mut tampered = valid_policy.clone();
        tampered["adapter_path"] = json!(link_cfg.to_string_lossy().to_string());
        assert!(
            read_policy_from_value(&dir, &tampered).is_err(),
            "persisted symlink external adapter_path must fail closed"
        );
    }
}

#[test]
fn spec_collection_multi_paths_globs_and_confinement() {
    let dir = Workspace::new();
    let root = dir.root();
    std::fs::create_dir_all(root.join("docs/milestones")).unwrap();
    std::fs::create_dir_all(root.join("extensions/beta/docs/milestones")).unwrap();
    std::fs::create_dir_all(root.join("extensions/alpha/docs/milestones")).unwrap();
    std::fs::create_dir_all(root.join("docs/plans")).unwrap();

    std::fs::write(
        root.join(ACDD_CONFIG_FILE),
        "roots: [.]\nspecs:\n  milestones:\n    paths:\n      - docs/milestones\n      - extensions/*/docs/milestones\n    prefixes: [AC]\n    digits: 3\n  plans:\n    path: docs/plans\n    prefixes: []\n    digits: 3\n",
    )
    .unwrap();

    let adapter = load_adapter(root, None).unwrap();
    let ms = &adapter.specs["milestones"];
    assert_eq!(
        ms.patterns(),
        vec!["docs/milestones", "extensions/*/docs/milestones"]
    );
    assert_eq!(ms.default_draft_dir(), Some("docs/milestones"));
    assert!(ms.matches_rel_path("docs/milestones/AC-001.md"));
    assert!(ms.matches_rel_path("extensions/alpha/docs/milestones/AC-002.md"));
    assert!(!ms.matches_rel_path("docs/plans/my-plan.md"));
    assert!(adapter.specs["plans"].prefixes.is_empty());

    let dirs = ms.resolve_dirs(root).unwrap();
    assert_eq!(
        dirs,
        vec![
            root.join("docs/milestones"),
            root.join("extensions/alpha/docs/milestones"),
            root.join("extensions/beta/docs/milestones"),
        ]
    );

    let missing_col = SpecConfig {
        path: Some("docs/nonexistent".to_owned()),
        ..SpecConfig::default()
    };
    assert!(missing_col.resolve_dirs(root).unwrap().is_empty());

    // Recursive `**` glob excludes `archive/` directories and `matched_concrete_root` resolves owning collection root.
    std::fs::create_dir_all(root.join("docs/milestones/archive")).unwrap();
    std::fs::create_dir_all(root.join("docs/milestones/team")).unwrap();
    let rec_col = SpecConfig {
        path: Some("docs/milestones/**".to_owned()),
        prefixes: vec!["AC".to_owned()],
        ..SpecConfig::default()
    };
    let rec_dirs = rec_col.resolve_dirs(root).unwrap();
    assert!(!rec_dirs.contains(&root.join("docs/milestones/archive")));
    assert!(rec_dirs.contains(&root.join("docs/milestones/team")));
    assert_eq!(
        ms.matched_concrete_root("docs/milestones/team/target.md")
            .as_deref(),
        Some("docs/milestones")
    );
    assert_eq!(
        ms.matched_concrete_root("extensions/alpha/docs/milestones/team/target.md")
            .as_deref(),
        Some("extensions/alpha/docs/milestones")
    );
    assert_eq!(
        rec_col
            .matched_concrete_root("docs/milestones/team/target.md")
            .as_deref(),
        Some("docs/milestones")
    );
    let deep_col = SpecConfig {
        path: Some("extensions/**/docs/milestones/**".to_owned()),
        prefixes: vec!["AC".to_owned()],
        ..SpecConfig::default()
    };
    assert_eq!(
        deep_col
            .matched_concrete_root("extensions/pkg/docs/milestones/team/target.md")
            .as_deref(),
        Some("extensions/pkg/docs/milestones")
    );

    // Invalid pattern matrix must fail closed.
    for bad_yaml in [
        "roots: [.]\nspecs:\n  milestones:\n    paths: []\n",
        "roots: [.]\nspecs:\n  milestones:\n    path: ../outside\n",
        "roots: [.]\nspecs:\n  milestones:\n    path: /abs/path\n",
        "roots: [.]\nspecs:\n  milestones:\n    paths: [docs/{unclosed]\n",
        "roots: [.]\nspecs:\n  a:\n    path: docs/specs\n  b:\n    path: docs/specs/sub\n",
        "roots: [.]\nspecs:\n  memories:\n    path: docs/memories\n    ignore: [sub/dir]\n",
        "roots: [.]\nspecs:\n  memories:\n    path: docs/memories\n    ignore: ['..']\n",
    ] {
        std::fs::write(root.join(ACDD_CONFIG_FILE), bad_yaml).unwrap();
        assert!(
            load_adapter(root, None).is_err(),
            "expected error for:\n{bad_yaml}"
        );
    }

    // SpecConfig.ignore defaults (["archive", ".*", "README.md", "AGENTS.md", "CLAUDE.md"]) and disjoint subcollection check.
    let mem_cfg = SpecConfig {
        path: Some("docs/memories".to_owned()),
        base: Some("memory".to_owned()),
        ..SpecConfig::default()
    };
    assert_eq!(
        mem_cfg.effective_ignore_patterns(),
        vec!["archive", ".*", "README.md", "AGENTS.md", "CLAUDE.md"]
    );
    assert!(mem_cfg.is_ignored_dir_name("archive"));
    assert!(mem_cfg.is_ignored_dir_name(".retro"));
    assert!(mem_cfg.is_ignored_dir_name(".processed"));
    assert!(mem_cfg.is_ignored_entry_name("README.md"));
    assert!(mem_cfg.is_ignored_entry_name("AGENTS.md"));
    assert!(mem_cfg.is_ignored_entry_name("CLAUDE.md"));
    assert!(!mem_cfg.is_ignored_dir_name("domains"));
    assert!(mem_cfg.is_ignored_rel_path("docs/memories/.retro/code/AC-006.md"));
    assert!(mem_cfg.is_ignored_rel_path("docs/memories/archive/old.md"));
    assert!(mem_cfg.is_ignored_rel_path("docs/memories/README.md"));
    assert!(!mem_cfg.is_ignored_rel_path("docs/memories/worktree.md"));
    assert!(mem_cfg.ignores_subpattern("docs/memories/.retro"));
    assert!(!mem_cfg.ignores_subpattern("docs/memories/domains"));

    let nested_cfg = SpecConfig {
        path: Some("docs/memories/.notes".to_owned()),
        spec_ref: Some("ext_notes".to_owned()),
        roadmap: Some(false),
        ..SpecConfig::default()
    };
    assert!(!nested_cfg.effective_roadmap(Some("notes")));
    assert!(!nested_cfg.is_ignored_rel_path("docs/memories/.notes/code/AC-006.md"));
    assert!(nested_cfg.is_ignored_rel_path("docs/memories/.notes/code/.processed/AC-005.md"));

    #[cfg(unix)]
    {
        let outside = Workspace::new();
        std::fs::create_dir_all(outside.root().join("docs/milestones")).unwrap();
        std::os::unix::fs::symlink(outside.root(), root.join("extensions/evil")).unwrap();
        let dirs_after_symlink = ms.resolve_dirs(root).unwrap();
        assert_eq!(dirs_after_symlink.len(), 3);

        use std::os::unix::fs::PermissionsExt;
        let wx_dir = root.join("wx-only");
        std::fs::create_dir_all(&wx_dir).unwrap();
        std::fs::set_permissions(&wx_dir, std::fs::Permissions::from_mode(0o300)).unwrap();
        let res =
            acdd_core::fs::write_new_confined(root, Path::new("wx-only/review-probe.md"), b"probe");
        std::fs::set_permissions(&wx_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(res.is_err(), "0o300 dir must fail before publishing target");
        assert!(
            !wx_dir.join("review-probe.md").exists(),
            "failed write_new_confined must not leave stranded target"
        );
    }
}

#[test]
fn linked_workspace_roots_deduplicate_and_confine_roots_and_docs() {
    let dir = Workspace::new();
    let root = dir.root().canonicalize().unwrap();
    let ws = root.join("ws");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::create_dir_all(ws.join("docs")).unwrap();
    std::fs::write(
        root.join(ACDD_CONFIG_FILE),
        "linked_workspaces:\n  - name: ws\n    path: ws\n    roots: [\".\", src, missing, escape]\n    docs: [docs, \"docs/*.md\", src]\n",
    )
    .unwrap();

    #[cfg(unix)]
    let outside = {
        let out = Workspace::new();
        std::os::unix::fs::symlink(out.root(), ws.join("escape")).unwrap();
        out
    };

    let adapter = load_adapter(&root, None).unwrap();
    let ws = ws.canonicalize().unwrap();
    assert_eq!(adapter.linked_workspaces.len(), 1);
    assert_eq!(
        adapter.linked_workspaces[0].roots,
        vec![ws.clone(), ws.join("docs"), ws.join("src")]
    );
    #[cfg(unix)]
    drop(outside);
}

#[test]
fn linked_workspace_lint_defaults_false_and_respects_true() {
    let dir = Workspace::new();
    let root = dir.root().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("ws_default")).unwrap();
    std::fs::create_dir_all(root.join("ws_opt_in")).unwrap();
    std::fs::write(
        root.join(ACDD_CONFIG_FILE),
        "linked_workspaces:\n  - name: default_off\n    path: ws_default\n  - name: opt_in\n    path: ws_opt_in\n    lint: true\n",
    )
    .unwrap();

    let report = load_adapter_report(&root, None).unwrap();
    assert!(
        report.linked_workspace_errors.is_empty(),
        "unexpected errors: {:?}",
        report.linked_workspace_errors
    );
    let resolved = report.adapter.linked_workspaces;
    assert_eq!(resolved.len(), 2);
    assert_eq!(resolved[0].name, "default_off");
    assert!(!resolved[0].lint);
    assert_eq!(resolved[1].name, "opt_in");
    assert!(resolved[1].lint);
}

#[test]
fn lint_only_edit_is_incremental_and_read_live_while_zone_edit_rebuilds_once() {
    use acdd_core::response::{QueryOptions, ResponsePolicy};
    use acdd_index::db::reader::overview_for_path;
    let ws = Workspace::with_files(&[
        ("acdd.yaml", "roots: [src]\n"),
        ("src/lib.rs", "pub fn lib_fn() {}\n"),
        (
            "src/arch.md",
            "---\ndoc_type: architecture\n---\n# Arch\n\n```acdd-rule\nid: DOC-RULE\nkind: forbid_dependency\nfrom: { zones: [core] }\nto: { paths: [\"src/io/**\"] }\n```\n",
        ),
    ]);
    let lint = |zone: &str, rule: &str| {
        let yaml = format!(
            "zones:\n  core: [\"{zone}\"]\nrules:\n  - id: {rule}\n    severity: warn\n    kind: forbid_dependency\n    from:\n      zones: [core]\n    to:\n      paths: [\"src/io/**\"]\n    message: m\n"
        );
        ws.write(".acdd/lint/rules.yaml", &yaml);
        load_adapter(ws.root(), None).unwrap()
    };
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(10), 0, None, None).unwrap();
    let governance = |config: Option<&ArchitectureConfig>| {
        overview_for_path(&ws.open(), "src", &page, config).unwrap()
    };
    let rules = |overview: &serde_json::Value| overview["active_rules"].to_string();
    let incremental = |delta: serde_json::Value| delta.get("changed_files").is_some();

    let first = lint("src/**", "RULE-ONE");
    ws.build();
    let second = lint("src/**", "RULE-TWO");
    assert_eq!(second.digest, first.digest);
    assert!(incremental(ws.delta(&["src/lib.rs"])));
    // The caller's live configuration drives governance; a caller without one gets none.
    let live = governance(Some(&second.architecture));
    assert!(rules(&live).contains("RULE-TWO") && !rules(&live).contains("RULE-ONE"));
    assert!(
        rules(&live).contains("DOC-RULE"),
        "doc rules merge for configured callers"
    );
    assert_eq!(live["lint_zones"], json!(["core"]));
    let bare = governance(None);
    assert_eq!(bare["lint_zones"], json!([]));
    assert_eq!(bare["active_rules"], json!([]));

    let zoned = lint("src/lib.rs", "RULE-TWO");
    assert_ne!(zoned.digest, second.digest);
    assert!(
        !incremental(ws.delta(&["src/lib.rs"])),
        "zone edit must rebuild"
    );
    assert!(incremental(ws.delta(&["src/lib.rs"])));
}
