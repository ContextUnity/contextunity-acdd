//! `acdd_core::config` adapter loading, spec collections, linked workspaces, and persisted policy contracts.

use crate::common::Workspace;
use acdd_code::lint_contract::ArchitectureConfig;
use acdd_core::config::constants::DEFAULT_IGNORED_NAMES;
use acdd_core::config::{
    load_adapter, load_adapter_report, policy, read_policy_from_value, resolve_code_db_path,
    resolve_state_db_path, Adapter, SpecConfig, ACDD_CONFIG_FILE,
};
use acdd_core::errors::ErrorCode;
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
    assert_eq!(defaults.state_store, "sqlite://.acdd/state.sqlite");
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
    let with_lint = acdd_code::scanner::load_adapter_with_lint(&dir, None).unwrap();
    assert_ne!(with_lint.digest, base.digest);
    // Lint rules, settings, and allow entries are read live: only zone definitions enter the identity.
    let rules_path = dir.join(".acdd/lint/rules.yaml");
    for (yaml, same_identity) in [
        ("zones:\n  core: [\"crates/acdd-core/src/**\"]\nrules:\n  - id: r2\n    kind: doc_integrity\n", true),
        ("zones:\n  core: [\"crates/acdd-core/src/**\"]\nsettings:\n  cycles.scc:\n    enabled: false\nrules: []\n", true),
        ("zones:\n  core: [\"crates/acdd-code/src/**\"]\nrules:\n  - id: r1\n    kind: doc_integrity\n", false),
    ] {
        std::fs::write(&rules_path, yaml).unwrap();
        let digest = acdd_code::scanner::load_adapter_with_lint(&dir, None).unwrap().digest;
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
    assert_eq!(derived.specs["a"].patterns(), vec!["docs/specs"]);
    assert_eq!(derived.specs["b"].patterns(), vec!["docs/specs_v2"]);

    std::fs::write(
        dir.join(ACDD_CONFIG_FILE),
        "specs:\n  milestones:\n    path: custom/ms\n  plans:\n    path: custom/pl\n",
    )
    .unwrap();
    let derived_custom = load_adapter(&dir, None).unwrap();
    assert_eq!(
        derived_custom.specs["milestones"].patterns(),
        vec!["custom/ms"]
    );
    assert_eq!(derived_custom.specs["plans"].patterns(), vec!["custom/pl"]);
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
        let err = acdd_code::scanner::load_workspace(&dir, None).unwrap_err();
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

    // 4. resolve_state_db_path / resolve_code_db_path / state_store URI precedence.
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
    for (raw_store, raw_db, env_url, expected) in [
        (
            None,
            None,
            None,
            Ok(("sqlite://.acdd/state.sqlite", ".acdd/state.sqlite")),
        ),
        (
            None,
            Some(".acdd/legacy.sqlite"),
            None,
            Ok(("sqlite://.acdd/legacy.sqlite", ".acdd/legacy.sqlite")),
        ),
        (
            Some("sqlite://alt/state.sqlite"),
            None,
            None,
            Ok(("sqlite://alt/state.sqlite", "alt/state.sqlite")),
        ),
        (
            Some("sqlite://alt/state.sqlite"),
            Some(".acdd/legacy.sqlite"),
            None,
            Ok(("sqlite://alt/state.sqlite", "alt/state.sqlite")),
        ),
        (
            Some("sqlite://alt/state.sqlite"),
            Some(".acdd/legacy.sqlite"),
            Some("sqlite://env/state.sqlite"),
            Ok(("sqlite://env/state.sqlite", "env/state.sqlite")),
        ),
        (
            Some("postgres://user:pass@db/acdd"),
            Some(".acdd/legacy.sqlite"),
            Some("postgres://env:secret@envdb/acdd"),
            Ok(("postgres://env:secret@envdb/acdd", ".acdd/legacy.sqlite")),
        ),
        (Some("not-a-uri"), None, None, Err(())),
        (Some("   "), None, None, Err(())),
        (None, Some("   "), None, Err(())),
        (None, None, Some("bad-env-uri"), Err(())),
    ] {
        let got = acdd_core::config::paths::resolve_state_store_and_db(raw_store, raw_db, env_url);
        match expected {
            Ok((exp_store, exp_db)) => {
                let (store, db) = got.expect("expected valid state_store resolution");
                assert_eq!((store.as_str(), db.as_str()), (exp_store, exp_db));
            }
            Err(()) => assert_eq!(
                got.unwrap_err().code,
                ErrorCode::WorkflowSchemaInvalid,
                "expected invalid state_store error for ({raw_store:?}, {raw_db:?}, {env_url:?})"
            ),
        }
    }
    let remote_store_yaml = "state_store: postgres://user:pass@db/acdd\n";
    std::fs::write(dir.join(ACDD_CONFIG_FILE), remote_store_yaml).unwrap();
    let remote_adapter = load_adapter(&dir, None).unwrap();
    assert_eq!(remote_adapter.state_store, "postgres://user:pass@db/acdd");
    assert_eq!(remote_adapter.state_db, ".acdd/state.sqlite");
    assert!(policy(&dir, &remote_adapter).state_store.is_none());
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
        index_zones: arch_cfg.zones.clone(),
        ..Default::default()
    };
    let external_cfg = outside_dir.join("external-adapter.yaml");
    std::fs::write(&external_cfg, "roots: [.]\n").unwrap();
    base_adapter.adapter_path = Some(external_cfg.clone());
    base_adapter.lint_dirs = vec!["custom-lint".to_owned()];
    base_adapter.frameworks_dirs = vec!["custom-frameworks".to_owned()];
    let valid_policy = serde_json::to_value(policy(&dir, &base_adapter)).unwrap();
    let roundtripped = read_policy_from_value(&dir, &valid_policy).unwrap();
    assert_eq!(
        roundtripped.adapter_path.as_deref(),
        Some(acdd_core::fs::normalize_path(&external_cfg).as_path())
    );
    assert_eq!(roundtripped.index_zones, arch_cfg.zones);
    assert_eq!(roundtripped.lint_dirs, vec!["custom-lint"]);
    assert_eq!(roundtripped.frameworks_dirs, vec!["custom-frameworks"]);

    for (field, bad_value) in [
        ("linked_workspaces", json!("not-an-array")),
        ("owners", json!(42)),
        ("aliases", json!(["bad"])),
        ("specs", json!(["not-a-map"])),
        ("workflows_dirs", json!(true)),
        ("workflows_dirs", json!(["../escape"])),
        ("frameworks_dirs", json!(true)),
        ("frameworks_dirs", json!(["../escape"])),
        ("state_db", json!(99)),
        ("state_db", json!("   ")),
        ("retain_traces", json!("five")),
        ("retain_traces", json!(0)),
        ("sensitive", json!("not-a-list")),
        ("adapter_version", json!(["v1"])),
        ("digest", json!(12345)),
        ("adapter_path", json!("")),
        ("adapter_path", json!("../escape.yaml")),
        ("index_zones", json!("not-an-object")),
        ("index_zones", json!({"core": "not-a-glob-list"})),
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
        let res = acdd_core::fs::atomic::write_new_confined(
            root,
            Path::new("wx-only/review-probe.md"),
            b"probe",
        );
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
    use acdd_code::reader::codemap::search::overview_for_path;
    use acdd_core::response::{QueryOptions, ResponsePolicy};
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
        acdd_code::scanner::load_workspace(ws.root(), None).unwrap()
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
    assert_eq!(second.0.digest, first.0.digest);
    assert!(incremental(ws.delta(&["src/lib.rs"])));
    // The caller's live configuration drives governance; a caller without one gets none.
    let live = governance(Some(&second.1));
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
    assert_ne!(zoned.0.digest, second.0.digest);
    assert!(
        !incremental(ws.delta(&["src/lib.rs"])),
        "zone edit must rebuild"
    );
    assert!(incremental(ws.delta(&["src/lib.rs"])));
}

#[test]
fn linked_workspace_paths_anchor_to_primary_worktree_and_keep_confinement_matrix() {
    let parent = Workspace::new();
    let parent_root = parent.canonical_root();
    let primary = parent_root.join("repo");
    let sibling = parent_root.join("sibling");
    let abs_target = parent_root.join("abs_target");
    let wt_inside = primary.join(".worktrees/feature-a");
    let wt_outside = parent_root.join("wt-outside");
    let non_git = parent_root.join("non-git");
    let damaged = parent_root.join("damaged-git");

    for dir in [
        &primary,
        &primary.join("vendor/lib"),
        &sibling,
        &abs_target,
        &non_git,
        &non_git.join("vendor/lib"),
        &damaged,
        &damaged.join("vendor/lib"),
    ] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(primary.join("primary_file.txt"), "file").unwrap();
    std::fs::write(non_git.join("primary_file.txt"), "file").unwrap();
    std::fs::write(damaged.join("primary_file.txt"), "file").unwrap();
    std::fs::write(damaged.join(".git"), "gitdir: /nonexistent/gitdir\n").unwrap();
    std::fs::write(primary.join("README.md"), "repo\n").unwrap();

    for args in [
        vec!["init", "-q"],
        vec!["add", "-A"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "baseline",
        ],
    ] {
        let out = acdd_core::git::git_command(&primary, &args).unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    for (wt, branch) in [(&wt_inside, "wt-in"), (&wt_outside, "wt-out")] {
        let wt_str = wt.to_string_lossy();
        let out =
            acdd_core::git::git_command(&primary, &["worktree", "add", "-qb", branch, &wt_str])
                .unwrap();
        assert!(
            out.status.success(),
            "git worktree add {branch} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    // Separate-git-dir primary checkout is classified as a primary checkout while its linked worktree is not.
    let sep_primary = parent_root.join("sep-primary");
    let sep_gitdir = parent_root.join("sep-ext.git");
    let sep_wt = sep_primary.join(".worktrees/feat");
    std::fs::create_dir_all(&sep_primary).unwrap();
    std::fs::create_dir_all(sep_primary.join("vendor/lib")).unwrap();
    std::fs::write(sep_primary.join("README.md"), "sep\n").unwrap();
    for args in [
        vec![
            "init",
            "-q",
            "--separate-git-dir",
            sep_gitdir.to_str().unwrap(),
        ],
        vec!["add", "-A"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "baseline",
        ],
    ] {
        let out = acdd_core::git::git_command(&sep_primary, &args).unwrap();
        assert!(
            out.status.success(),
            "git sep {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let sep_wt_str = sep_wt.to_string_lossy();
    let out = acdd_core::git::git_command(
        &sep_primary,
        &["worktree", "add", "-qb", "sep-feat", &sep_wt_str],
    )
    .unwrap();
    assert!(
        out.status.success(),
        "git sep worktree add failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::create_dir_all(sep_wt.join("vendor/lib")).unwrap();
    std::fs::create_dir_all(sep_primary.join(".worktrees/sibling")).unwrap();
    assert_eq!(
        acdd_core::git::primary_worktree_root(&sep_primary),
        Some(sep_primary.canonicalize().unwrap())
    );
    // Git does not record the primary checkout path inside a separate git dir.
    assert_eq!(
        acdd_core::git::primary_worktree_root(&sep_wt),
        Some(sep_gitdir.canonicalize().unwrap())
    );
    assert_eq!(
        acdd_core::git::primary_worktree_root(&wt_inside),
        Some(primary.canonicalize().unwrap())
    );
    assert_eq!(acdd_core::git::primary_worktree_root(&damaged), None);

    // Bare repository with two worktrees in different parent directories: must fall back to checkout root.
    let bare_repo = parent_root.join("bare.git");
    let bare_wt_a = parent_root.join("bare-a/wt");
    let bare_wt_b = parent_root.join("bare-b/wt");
    std::fs::create_dir_all(parent_root.join("bare-a")).unwrap();
    std::fs::create_dir_all(parent_root.join("bare-b/sibling")).unwrap();
    let out = acdd_core::git::git_command(
        &parent_root,
        &[
            "clone",
            "--bare",
            "-q",
            &primary.to_string_lossy(),
            &bare_repo.to_string_lossy(),
        ],
    )
    .unwrap();
    assert!(
        out.status.success(),
        "git clone --bare failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (wt, branch) in [(&bare_wt_a, "bare-a"), (&bare_wt_b, "bare-b")] {
        let wt_str = wt.to_string_lossy();
        let out =
            acdd_core::git::git_command(&bare_repo, &["worktree", "add", "-qb", branch, &wt_str])
                .unwrap();
        assert!(
            out.status.success(),
            "git bare worktree add {branch} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    std::fs::create_dir_all(bare_wt_b.join("vendor/lib")).unwrap();
    // primary_worktree_root must never return the sibling linked worktree bare_wt_a.
    assert_eq!(
        acdd_core::git::primary_worktree_root(&bare_wt_b),
        Some(bare_repo.canonicalize().unwrap())
    );

    // Decoys at worktree-relative locations must be ignored in favor of primary-relative targets.
    std::fs::create_dir_all(primary.join(".worktrees/sibling")).unwrap();
    std::fs::create_dir_all(wt_inside.join("vendor/lib")).unwrap();
    std::fs::create_dir_all(wt_outside.join("vendor/lib")).unwrap();

    let canonical_sibling = sibling.canonicalize().unwrap();
    let canonical_primary_vendor = primary.join("vendor/lib").canonicalize().unwrap();
    let canonical_abs = abs_target.canonicalize().unwrap();
    let abs_str = abs_target.to_string_lossy();

    let positive_yaml = format!(
        "linked_workspaces:\n  - name: sib\n    path: ../sibling\n  - name: vendor\n    path: vendor/lib\n  - name: abs\n    path: {abs_str}\n"
    );
    let expected_primary = vec![
        ("sib", canonical_sibling.clone()),
        ("vendor", canonical_primary_vendor.clone()),
        ("abs", canonical_abs.clone()),
    ];

    for (label, checkout, expected) in [
        ("primary", &primary, expected_primary.clone()),
        ("wt_inside", &wt_inside, expected_primary.clone()),
        ("wt_outside", &wt_outside, expected_primary.clone()),
        (
            "sep_primary",
            &sep_primary,
            vec![
                ("sib", canonical_sibling.clone()),
                (
                    "vendor",
                    sep_primary.join("vendor/lib").canonicalize().unwrap(),
                ),
                ("abs", canonical_abs.clone()),
            ],
        ),
        (
            "sep_wt",
            &sep_wt,
            vec![
                (
                    "sib",
                    sep_primary
                        .join(".worktrees/sibling")
                        .canonicalize()
                        .unwrap(),
                ),
                ("vendor", sep_wt.join("vendor/lib").canonicalize().unwrap()),
                ("abs", canonical_abs.clone()),
            ],
        ),
        (
            "bare_wt_b",
            &bare_wt_b,
            vec![
                (
                    "sib",
                    parent_root.join("bare-b/sibling").canonicalize().unwrap(),
                ),
                (
                    "vendor",
                    bare_wt_b.join("vendor/lib").canonicalize().unwrap(),
                ),
                ("abs", canonical_abs.clone()),
            ],
        ),
        (
            "non_git",
            &non_git,
            vec![
                ("sib", canonical_sibling.clone()),
                ("vendor", non_git.join("vendor/lib").canonicalize().unwrap()),
                ("abs", canonical_abs.clone()),
            ],
        ),
        (
            "damaged_git",
            &damaged,
            vec![
                ("sib", canonical_sibling.clone()),
                ("vendor", damaged.join("vendor/lib").canonicalize().unwrap()),
                ("abs", canonical_abs.clone()),
            ],
        ),
    ] {
        std::fs::write(checkout.join(ACDD_CONFIG_FILE), &positive_yaml).unwrap();
        let report = load_adapter_report(checkout, None).unwrap();
        assert!(
            report.linked_workspace_errors.is_empty(),
            "{label}: unexpected errors: {:?}",
            report.linked_workspace_errors
        );
        let actual: Vec<(&str, std::path::PathBuf)> = report
            .adapter
            .linked_workspaces
            .iter()
            .map(|lw| (lw.name.as_str(), lw.path.clone()))
            .collect();
        assert_eq!(actual, expected, "{label}: resolved linked workspaces");
    }

    // Explicit adapter_path in a linked worktree follows the same primary-anchor rule.
    let explicit_cfg = wt_inside.join("custom-acdd.yaml");
    std::fs::write(&explicit_cfg, &positive_yaml).unwrap();
    let explicit = load_adapter(&wt_inside, Some(&explicit_cfg)).unwrap();
    let explicit_actual: Vec<(&str, std::path::PathBuf)> = explicit
        .linked_workspaces
        .iter()
        .map(|lw| (lw.name.as_str(), lw.path.clone()))
        .collect();
    assert_eq!(explicit_actual, expected_primary, "explicit adapter_path");

    // Fault matrix: confinement & validation errors stay identical in a linked worktree.
    let mut faults = vec![
        ("missing", "missing_dir", "does not exist"),
        ("file_target", "primary_file.txt", "is not a directory"),
    ];
    #[cfg(unix)]
    {
        let outside = Workspace::new();
        std::os::unix::fs::symlink(outside.root(), primary.join("sym_dir")).unwrap();
        std::os::unix::fs::symlink(outside.root(), parent_root.join("sym_sib")).unwrap();
        let sym_parent = parent_root.join("sym_parent");
        std::fs::create_dir_all(outside.root().join("leaf")).unwrap();
        std::os::unix::fs::symlink(outside.root(), &sym_parent).unwrap();
        faults.push(("sym_comp", "sym_dir", "traverses or targets a symlink"));
        faults.push(("sym_leaf", "../sym_sib", "must not be a symlink"));
        faults.push(("sym_anc", "../sym_parent/leaf", "traverses a symlink"));
    }

    let mut fault_yaml = String::from("linked_workspaces:\n");
    for (name, path, _) in &faults {
        fault_yaml.push_str(&format!("  - name: {name}\n    path: {path}\n"));
    }
    std::fs::write(primary.join(ACDD_CONFIG_FILE), &fault_yaml).unwrap();
    std::fs::write(wt_inside.join(ACDD_CONFIG_FILE), &fault_yaml).unwrap();
    let primary_faults = load_adapter_report(&primary, None)
        .unwrap()
        .linked_workspace_errors;
    let wt_faults = load_adapter_report(&wt_inside, None)
        .unwrap()
        .linked_workspace_errors;
    assert_eq!(wt_faults, primary_faults, "fault diagnostics must match");
    assert_eq!(wt_faults.len(), faults.len(), "{wt_faults:?}");
    for ((name, raw_path, expected_substr), msg) in faults.iter().zip(wt_faults.iter()) {
        assert!(
            msg.contains(name) && msg.contains(raw_path) && msg.contains(expected_substr),
            "fault '{name}': expected '{raw_path}' + '{expected_substr}' in '{msg}'"
        );
    }
}

#[test]
fn adapter_frameworks_scalar_version_and_workspaces_contract() {
    let ws = Workspace::new();
    let root = ws.root();
    assert_eq!(Adapter::default().frameworks_dirs, vec![".acdd/frameworks"]);
    for (yaml, expected_ver) in [
        ("adapter_version: 1\n", Some("1")),
        ("adapter_version: 2\n", Some("2")),
        ("adapter_version: \"v3\"\n", Some("v3")),
        ("owners:\n  src: core\naliases:\n  a: b\n", None),
    ] {
        std::fs::write(root.join(ACDD_CONFIG_FILE), yaml).unwrap();
        let adapter = load_adapter(root, None).expect(yaml);
        assert_eq!(adapter.adapter_version.as_deref(), expected_ver, "{yaml}");
        assert_eq!(adapter.frameworks_dirs, vec![".acdd/frameworks"]);
        if yaml.contains("owners:") {
            assert_eq!(adapter.owners.get("src").map(String::as_str), Some("core"));
            assert_eq!(adapter.aliases.get("a").map(String::as_str), Some("b"));
        }
    }
    for bad in [
        "adapter_version: [\"v1\"]\n",
        "frameworks_dirs: [\"../escape\"]\n",
        "workspaces:\n  - name: x\n    path: x\n",
    ] {
        std::fs::write(root.join(ACDD_CONFIG_FILE), bad).unwrap();
        assert!(load_adapter(root, None).is_err(), "must reject: {bad}");
    }
    std::fs::write(
        root.join(ACDD_CONFIG_FILE),
        "roots: [.]\nframeworks_dirs: [fwdir]\n",
    )
    .unwrap();
    ws.write("fwdir/bad.toml", "not = [valid toml\n");
    let custom_adapter = load_adapter(root, None).expect("valid custom frameworks_dirs");
    assert!(
        acdd_code::languages::dependency_registry::DependencyRegistry::try_collect_with_scan_config(
            root,
            Some(&custom_adapter),
        )
        .is_err(),
        "malformed manifest in custom frameworks_dirs must fail collection"
    );
    let _env = acdd_core::config::AcddEnv::from_process();
}
