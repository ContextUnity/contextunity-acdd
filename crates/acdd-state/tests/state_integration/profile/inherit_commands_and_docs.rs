use super::*;

#[test]
fn inherit_pin_cycle_and_patch_matrix() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();

    let base_bytes = br#"version: 2
inherit: code
tags: [default, code, docs]
agents:
  extra_role:
    mode: inline
    reuse: always
commands:
  test: "cargo test {test_filter}"
  build_check: "cargo clippy -- -D warnings && cargo test"
  verify_all: "cargo test --workspace"
  extra_cmd: "echo hi"
guidance:
  extra.slot: "Extra guidance"
gates:
  - id: blueprint_synthesis
    gates:
      - id: synthesize
        agent: architect
        proof: blueprint
        guidance: [milestone.synthesis]
        pass: review
      - id: review
        agent: independent_reviewer
        proof: review
        contours: [claims]
        independent_from: [synthesize]
        guidance: [milestone.blueprint_review]
        save: { readonly: { immutable: true } }
        fail: synthesize
  - id: tasks
    when: "code & !docs"
    swarm:
      over: spec.tasks
      gates:
        - id: build
          agent: builder
          command: build_check
          proof: command
          tools_add: [acdd_search]
          tools_remove: [acdd_blackboard]
          save: { commit: { immutable: true } }
          pass: review
        - id: review
          agent: independent_reviewer
          proof: review
          contours: [claims]
          independent_from: [build]
          pass: deliver
          fail: build
        - id: deliver
          agent: independent_reviewer
          need: [build, review]
          independent_from: [build]
          save: { commit: { immutable: true } }
  - id: verify
    command: verify_all
    proof: command
    pass: handoff
  - id: handoff
    need: [verify]
    save: { handoff: { commit_scope: true, archive: true, prune: true } }
"#;
    let base_rel = ".acdd/workflows/base.yaml";
    fs::write(root.join(base_rel), base_bytes).unwrap();
    let base_sha = acdd_core::format::hash::sha256_hex(base_bytes);
    let short_pin = &base_sha[..12];

    // Cycle fixture: a.yaml -> b.yaml -> a.yaml
    fs::write(
        root.join(".acdd/workflows/cyc_a.yaml"),
        "version: 2\ninherit: .acdd/workflows/cyc_b.yaml\n",
    )
    .unwrap();
    fs::write(
        root.join(".acdd/workflows/cyc_b.yaml"),
        "version: 2\ninherit: .acdd/workflows/cyc_a.yaml\n",
    )
    .unwrap();
    // Self-inheritance on .acdd/workflows/default.yaml
    fs::write(
        root.join(".acdd/workflows/default.yaml"),
        "version: 2\ninherit: .acdd/workflows/default.yaml\n",
    )
    .unwrap();

    // Template fixture
    let template_yaml = r#"version: 2
inherit: code
gate_templates:
  pair:
    guidance: [task.code]
    max_attempts: 2
    gates:
      - id: step1
        agent: builder
        command: build_check
        proof: command
        pass: step2
      - id: step2
        agent: independent_reviewer
        proof: review
        contours: [paths]
        independent_from: [step1]
commands:
  build_check: "cargo test"
gates:
  - id: container
    use: pair
  - id: finish
    need: [container]
    save: commit
"#;

    let providers = code_and_docs_providers();
    let opts = WorkflowValidationOptions {
        domain_providers: Some(&providers),
        acdd_modules: None,
        require_bound_commands: true,
        spec_collections: None,
    };

    // Valid pinned inherit + null deletion + field-wise patch + cursor + structural when + after/before + delete
    let valid_patch = format!(
        r#"version: 2
inherit: "{base_rel}:{short_pin}"
agents:
  extra_role: null
commands:
  extra_cmd: null
guidance:
  extra.slot: null
gates_patch:
  - id: "blueprint_synthesis.review"
    guidance:
      - inline: "Custom inline review guidance"
  - id: "tasks.build"
    save:
      readonly:
        immutable: true
  - id: tasks
    when: "code+!docs"
    swarm:
      over: spec.tasks
      gates:
        - id: build_audit
          after: build
          agent: independent_reviewer
          proof: review
          contours: [paths]
          independent_from: [build]
          pass: review
          fail: build
  - id: lint_gate
    before: handoff
    command: build_check
    proof: command
    pass: handoff
  - id: handoff
    need: [verify, lint_gate]
"#
    );

    let patched =
        resolve_workflow_from_str_with_dirs(&valid_patch, "patched", None, Some(root), None, None)
            .unwrap();
    validate_workflow(&patched, &opts).unwrap();
    assert!(!patched.agents.contains_key("extra_role"));
    assert!(!patched.commands.contains_key("extra_cmd"));
    assert!(!patched.guidance.contains_key("extra.slot"));

    let tasks_block = patched.gates.iter().find_map(|g| g.swarm.as_ref()).unwrap();
    assert_eq!(tasks_block.gates.len(), 4);
    assert_eq!(tasks_block.gates[1].id, "build_audit");
    assert!(patched
        .effective_tools(&tasks_block.gates[0])
        .contains(&"acdd_search".to_owned()));
    assert!(!patched
        .effective_tools(&tasks_block.gates[0])
        .contains(&"acdd_blackboard".to_owned()));
    // Save policy override:
    assert_eq!(tasks_block.gates[0].save.post_action(), SaveAction::None);
    assert!(tasks_block.gates[0].save.immutable());

    let lint_pos = patched
        .gates
        .iter()
        .position(|g| g.id == "lint_gate")
        .unwrap();
    let handoff_pos = patched
        .gates
        .iter()
        .position(|g| g.id == "handoff")
        .unwrap();
    assert_eq!(lint_pos + 1, handoff_pos);

    // Template expansion check
    let tpl_prof =
        resolve_workflow_from_str_with_dirs(template_yaml, "tpl", None, None, None, None).unwrap();
    validate_workflow(&tpl_prof, &opts).unwrap();
    assert_eq!(tpl_prof.gates[0].gates.len(), 2);
    assert_eq!(tpl_prof.gates[0].gates[0].max_attempts, 2);

    // Failure cases table
    let bad_cases: &[(&str, &str, Option<&str>)] = &[
        (
            "pin_mismatch",
            "version: 2\ninherit: \".acdd/workflows/base.yaml:deadbeef0000\"\n",
            None,
        ),
        (
            "pin_too_short",
            "version: 2\ninherit: \".acdd/workflows/base.yaml:dead\"\n",
            None,
        ),
        (
            "cycle_detection",
            "version: 2\ninherit: .acdd/workflows/cyc_a.yaml\n",
            None,
        ),
        (
            "path_traversal",
            "version: 2\ninherit: ../outside.yaml\n",
            None,
        ),
        (
            "workspace_self_inherit",
            "version: 2\ninherit: .acdd/workflows/default.yaml\n",
            Some(".acdd/workflows/default.yaml"),
        ),
        (
            "patch_missing_target",
            "version: 2\ninherit: code\ngates_patch:\n  - id: nonexistent\n    max_attempts: 2\n",
            None,
        ),
        (
            "patch_missing_after_anchor",
            "version: 2\ninherit: code\ngates_patch:\n  - id: extra\n    after: missing_anchor\n",
            None,
        ),
        (
            "patch_missing_delete_target",
            "version: 2\ninherit: code\ngates_patch:\n  - missing_gate: null\n",
            None,
        ),
        (
            "patch_unmatched_tasks_when",
            "version: 2\ninherit: code\ngates_patch:\n  - tasks:\n      when: code\n      gates: []\n",
            None,
        ),
    ];

    for &(label, yaml, rel_path) in bad_cases {
        let err =
            resolve_workflow_from_str_with_dirs(yaml, label, rel_path, Some(root), None, None)
                .expect_err("expected failure");
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}: {err}");
    }
}

#[test]
fn command_pattern_test_filter_and_budget_matrix() {
    // Pattern specificity & YAML order tie-breaking
    let cmd = CommandDef::Pattern(vec![
        PatternCommandEntry {
            pattern: "**/*.rs".to_owned(),
            command: "cargo test --workspace".to_owned(),
            description: None,
            timeout_seconds: None,
            test_filter: None,
            scope_args_by_pattern: BTreeMap::new(),
            post_always: false,
        },
        PatternCommandEntry {
            pattern: "crates/acdd-state/**/*.rs".to_owned(),
            command: "cargo test -p acdd-state".to_owned(),
            description: None,
            timeout_seconds: None,
            test_filter: Some(TestFilterConfig::Template("-- {test}".to_owned())),
            scope_args_by_pattern: BTreeMap::new(),
            post_always: false,
        },
        PatternCommandEntry {
            pattern: "crates/*/*.rs".to_owned(),
            command: "cargo test --first".to_owned(),
            description: None,
            timeout_seconds: None,
            test_filter: None,
            scope_args_by_pattern: BTreeMap::new(),
            post_always: false,
        },
        PatternCommandEntry {
            pattern: "crates/*/*.rs".to_owned(),
            command: "cargo test --second".to_owned(),
            description: None,
            timeout_seconds: None,
            test_filter: None,
            scope_args_by_pattern: BTreeMap::new(),
            post_always: false,
        },
    ]);

    let resolved = resolve_command_for_scope(
        &cmd,
        &[
            "src/lib.rs".to_owned(),
            "crates/acdd-state/src/spec.rs".to_owned(),
            "crates/acdd-state/src/profile/mod.rs".to_owned(),
            "crates/foo/bar.rs".to_owned(),
        ],
    )
    .unwrap();
    // Lexicographically: crates/acdd-state/src/profile/mod.rs, crates/acdd-state/src/spec.rs -> acdd-state
    // crates/foo/bar.rs -> tie between two `crates/*/*.rs` patterns -> first in YAML wins
    // src/lib.rs -> **/*.rs
    assert_eq!(resolved.len(), 3);
    assert_eq!(resolved[0].command, "cargo test -p acdd-state");
    assert_eq!(resolved[1].command, "cargo test --first");
    assert_eq!(resolved[2].command, "cargo test --workspace");

    // Test filter rendering & POSIX single-quote escaping
    type FilterCase<'a> = (
        &'a str,
        Option<TestFilterConfig>,
        Option<&'a str>,
        Result<&'a str, ErrorCode>,
    );
    let filter_cases: &[FilterCase<'_>] = &[
        (
            "cargo clippy && cargo test {test_filter}",
            None,
            None,
            Ok("cargo clippy && cargo test"),
        ),
        (
            "cargo clippy && cargo test {test_filter}",
            Some(TestFilterConfig::Template("-- {test}".to_owned())),
            Some("it's::test"),
            Ok("cargo clippy && cargo test -- 'it'\\''s::test'"),
        ),
        (
            "cargo test",
            None,
            Some("my_test"),
            Ok("cargo test 'my_test'"),
        ),
        (
            "cargo clippy && cargo test",
            None,
            Some("my_test"),
            Err(ErrorCode::CommandTestFilterPlaceholderRequired),
        ),
        (
            "cargo test {test_filter} && echo {test_filter}",
            None,
            Some("my_test"),
            Err(ErrorCode::CommandTestFilterUnsupported),
        ),
        (
            "cargo test",
            Some(TestFilterConfig::Enabled(false)),
            Some("my_test"),
            Err(ErrorCode::CommandTestFilterUnsupported),
        ),
        (
            "cargo test '{test_filter}'",
            None,
            Some("my_test"),
            Err(ErrorCode::WorkflowSchemaInvalid),
        ),
        (
            "cargo test \"{scope_target}\" {test_filter}",
            None,
            Some("my_test"),
            Err(ErrorCode::WorkflowSchemaInvalid),
        ),
        (
            "cargo test \\{test_filter}",
            None,
            Some("my_test"),
            Err(ErrorCode::WorkflowSchemaInvalid),
        ),
        (
            "cargo test 'unclosed {test_filter}",
            None,
            Some("my_test"),
            Err(ErrorCode::WorkflowSchemaInvalid),
        ),
        (
            "cargo test {test_filter}",
            Some(TestFilterConfig::Template("--filter '{test}'".to_owned())),
            Some("my_test"),
            Err(ErrorCode::WorkflowSchemaInvalid),
        ),
        ("true # don't change", None, None, Ok("true # don't change")),
        (
            "cargo test # don't append",
            None,
            Some("my_test"),
            Err(ErrorCode::CommandTestFilterPlaceholderRequired),
        ),
        (
            "cargo test # trailing newline comment\n",
            None,
            Some("my_test"),
            Err(ErrorCode::CommandTestFilterPlaceholderRequired),
        ),
        (
            "cargo test {test_filter} # safe comment with '",
            Some(TestFilterConfig::Template("--filter {test}".to_owned())),
            Some("my_test"),
            Ok("cargo test --filter 'my_test' # safe comment with '"),
        ),
    ];

    assert!(
        render_command_with_test_filter("true # a && b; |", None, Some("my_test"))
            .unwrap_err()
            .message
            .contains("commented command")
    );
    assert!(
        render_command_with_test_filter("true; # comment", None, Some("my_test"))
            .unwrap_err()
            .message
            .contains("chained command")
    );

    for (tpl, cfg, target, expected) in filter_cases {
        let res = render_command_with_test_filter(tpl, cfg.as_ref(), *target);
        match expected {
            Ok(exp) => assert_eq!(res.unwrap(), *exp),
            Err(code) => assert_eq!(res.unwrap_err().code, *code),
        }
    }

    // Guidance budget enforcement
    let limits = ResourceLimits {
        max_guidance_bytes: 100,
        ..ResourceLimits::default()
    };
    assert_eq!(check_guidance_budget(40, 50, &limits, 200).unwrap(), 10);
    assert_eq!(
        check_guidance_budget(40, 50, &limits, 80).unwrap_err().code,
        ErrorCode::GuidanceBudgetExceeded
    );
    assert_eq!(
        check_guidance_budget(60, 50, &limits, 200)
            .unwrap_err()
            .code,
        ErrorCode::GuidanceBudgetExceeded
    );
}

#[test]
fn domain_provider_capability_matrix() {
    let full_providers = code_and_docs_providers();
    let disabled_http = SubsystemRegistry {
        domains: BTreeMap::from([("http".to_owned(), false)]),
        ..SubsystemRegistry::default()
    };

    let cases: &[(&str, Option<&SubsystemRegistry>, Result<(), ErrorCode>)] = &[
        (
            r#"version: 2
agents:
  worker:
    mode: subagent
proofs:
  deploy_proof:
    schema:
      type: object
      required: [status]
      properties:
        status: { type: string }
gates:
  - id: deploy
    agent: worker
    call: http.deploy
    with: { url: "https://example.test" }
    checks: [http.health]
    context: [http.endpoints]
    tools: [acdd_read, http_probe]
    proof: deploy_proof
"#,
            None,
            Ok(()),
        ),
        (
            r#"version: 2
gates:
  - id: deploy
    call: http.deploy
    with: { wrong: 1 }
    proof: call
"#,
            None,
            Err(ErrorCode::WorkflowSchemaInvalid),
        ),
        (
            r#"version: 2
gates:
  - id: deploy
    call: http.deploy
    with: { url: "https://example.test" }
    proof: call
"#,
            Some(&disabled_http),
            Err(ErrorCode::DomainCapabilityUnavailable),
        ),
        (
            r#"version: 2
gates:
  - id: deploy
    tools: [http_probe]
"#,
            Some(&disabled_http),
            Err(ErrorCode::DomainCapabilityUnavailable),
        ),
        (
            r#"version: 2
gates:
  - id: deploy
    checks: [unknown.check]
"#,
            None,
            Err(ErrorCode::DomainCapabilityUnavailable),
        ),
    ];

    for &(yaml, mods, expected) in cases {
        let resolved =
            resolve_workflow_from_str_with_dirs(yaml, "dom", None, None, mods, None).unwrap();
        let opts = WorkflowValidationOptions {
            domain_providers: Some(&full_providers),
            acdd_modules: mods,
            require_bound_commands: false,
            spec_collections: None,
        };
        let res = validate_workflow(&resolved, &opts);
        match expected {
            Ok(()) => assert!(res.is_ok(), "{res:?}"),
            Err(code) => assert_eq!(res.unwrap_err().code, code),
        }
    }
}

#[test]
fn v061_profile_purity_docs_strip_patches_and_scope_args_matrix() {
    let providers = code_and_docs_providers();

    // 1. code workflow with docs: false strips get_doc, search_docs, docs.* context/checks and validates.
    let docs_disabled = SubsystemRegistry {
        disabled: BTreeSet::from(["docs".to_owned()]),
        ..SubsystemRegistry::default()
    };
    let code_no_docs =
        resolve_workflow_ref_with_dirs("code", None, Some(&docs_disabled), None).unwrap();
    assert!(!code_no_docs
        .default_tools
        .iter()
        .any(|t| t == "get_doc" || t == "search_docs"));
    assert!(code_no_docs.tags.contains("docs"));
    validate_workflow(
        &code_no_docs,
        &WorkflowValidationOptions {
            domain_providers: Some(&providers),
            acdd_modules: Some(&docs_disabled),
            require_bound_commands: false,
            spec_collections: None,
        },
    )
    .unwrap();

    // 3. Default resolution via resolve_optional_workflow_ref_with_dirs (`.acdd/workflows/default.yaml` -> embedded `code` fallback with disabled hooks stripped).
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let default_no_ws = resolve_optional_workflow_ref_with_dirs(
        None,
        Some(root),
        Some(&SubsystemRegistry::default()),
        None,
    )
    .unwrap();
    assert_eq!(default_no_ws.workflow_id.as_str(), "code");
    assert_eq!(default_no_ws.git.isolation, IsolationMode::Worktree);
    assert_eq!(default_no_ws.default_tools.len(), 17);

    let default_no_domains = resolve_optional_workflow_ref_with_dirs(
        None,
        Some(root),
        Some(&disabled_code_and_docs_modules()),
        None,
    )
    .unwrap();
    validate_workflow(
        &default_no_domains,
        &WorkflowValidationOptions {
            domain_providers: Some(&providers),
            acdd_modules: Some(&disabled_code_and_docs_modules()),
            require_bound_commands: false,
            spec_collections: None,
        },
    )
    .unwrap();

    fs::create_dir_all(root.join(".acdd/workflows")).unwrap();
    fs::write(
        root.join(".acdd/workflows/default.yaml"),
        "version: 2\ninherit: code\ncommands:\n  test: \"pytest {test_filter}\"\n  build_check: \"pytest\"\n  verify_all: \"pytest\"\n",
    )
    .unwrap();
    let ws_default = resolve_optional_workflow_ref_with_dirs(None, Some(root), None, None).unwrap();
    assert!(
        matches!(ws_default.commands.get("test"), Some(CommandDef::Script(s)) if s == "pytest {test_filter}")
    );

    // Audit overlay with gates_patch + valid save.report templates.
    fs::write(
        root.join(".acdd/workflows/audit.yaml"),
        "version: 2\ninherit: base\ngit: { isolation: in_place, worktrees: manual }\nsave: none\ngates:\n  - id: recon\n    save: none\n    pass: analyze\n  - id: analyze\n    need: [recon]\n    save: none\n    pass: triage\n  - id: triage\n    need: [recon, analyze]\n    save: { commit: { report: \".acdd/reports/{run_name}.md\" } }\n",
    )
    .unwrap();
    let audit_overlay = resolve_workflow_from_str_with_dirs(
        "version: 2\ninherit: .acdd/workflows/audit.yaml\ngates_patch:\n  - id: analyze\n    save:\n      readonly:\n        report: \".acdd/reports/{spec_id}-{run_id}.json\"\n  - id: triage\n    save:\n      commit:\n        report: \".acdd/reports/{run_name}-{gate_id}.md\"\n",
        "audit-overlay",
        None,
        Some(root),
        None,
        None,
    )
    .unwrap();
    validate_workflow(
        &audit_overlay,
        &WorkflowValidationOptions {
            domain_providers: Some(&providers),
            acdd_modules: None,
            require_bound_commands: true,
            spec_collections: None,
        },
    )
    .unwrap();
    assert_eq!(
        audit_overlay
            .gates
            .iter()
            .find(|g| g.id == "analyze")
            .unwrap()
            .save
            .report(),
        Some(".acdd/reports/{spec_id}-{run_id}.json")
    );
    assert_eq!(
        audit_overlay
            .gates
            .iter()
            .find(|g| g.id == "triage")
            .unwrap()
            .save
            .report(),
        Some(".acdd/reports/{run_name}-{gate_id}.md")
    );

    // 4. workflows_dirs custom lookup in resolve_workflow_ref_with_dirs + nested inherit + cycle + broken config propagation.
    fs::write(
        root.join("acdd.yaml"),
        "workflows_dirs:\n  - custom/workflows\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("custom/workflows")).unwrap();
    fs::write(
        root.join("custom/workflows/team.yaml"),
        "version: 2\ninherit: code\ncommands:\n  test: \"go test ./...\"\n",
    )
    .unwrap();
    fs::write(
        root.join("custom/workflows/nested.yaml"),
        "version: 2\ninherit: team\n",
    )
    .unwrap();
    let custom_p = resolve_workflow_ref_with_dirs("team", Some(root), None, None).unwrap();
    assert!(
        matches!(custom_p.commands.get("test"), Some(CommandDef::Script(s)) if s == "go test ./...")
    );
    let nested_p = resolve_workflow_ref_with_dirs("nested", Some(root), None, None).unwrap();
    assert!(
        matches!(nested_p.commands.get("test"), Some(CommandDef::Script(s)) if s == "go test ./...")
    );

    fs::write(
        root.join("custom/workflows/cyc-a.yaml"),
        "version: 2\ninherit: cyc-b\n",
    )
    .unwrap();
    fs::write(
        root.join("custom/workflows/cyc-b.yaml"),
        "version: 2\ninherit: cyc-a\n",
    )
    .unwrap();
    let nested_cyc_err =
        resolve_workflow_ref_with_dirs("cyc-a", Some(root), None, None).unwrap_err();
    assert_eq!(nested_cyc_err.code, ErrorCode::WorkflowSchemaInvalid);

    // Broken acdd.yaml propagates error instead of silently falling back when resolving workflows_dirs.
    let broken_dir = tempfile::tempdir().unwrap();
    fs::write(broken_dir.path().join("acdd.yaml"), "bogus_unknown: true\n").unwrap();
    let broken_cfg_err =
        resolve_workflow_ref_with_dirs("team", Some(broken_dir.path()), None, None).unwrap_err();
    assert_eq!(broken_cfg_err.code, ErrorCode::WorkflowSchemaInvalid);

    // 4b. protected_paths malformed glob rejection + inherited when-tags preservation on tags: override.
    for bad_prot in [
        "src/{a",
        "../escape",
        "{a,b}/{c,d}/{e,f}/{g,h}/{i,j}/{k,l}/{m,n}.rs",
    ] {
        let p_bad_prot = resolve_workflow_from_str_with_dirs(
            &format!("version: 2\nprotected_paths: [\"{bad_prot}\"]\n"),
            "bad-prot",
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let err =
            validate_workflow(&p_bad_prot, &WorkflowValidationOptions::default()).unwrap_err();
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{bad_prot}");
    }

    fs::write(
        root.join("custom/workflows/parent-when.yaml"),
        "version: 2\ninherit: code\ntags: [default, docs]\ngates_patch:\n  - id: tasks.build\n    when: \"!docs\"\n",
    )
    .unwrap();
    let child_override_tags = resolve_workflow_from_str_with_dirs(
        "version: 2\ninherit: parent-when\ntags: [frontend]\n",
        "child-tags",
        None,
        Some(root),
        None,
        None,
    )
    .unwrap();
    assert!(child_override_tags.tags.contains("docs"));
    assert!(child_override_tags.tags.contains("frontend"));
    validate_workflow(
        &child_override_tags,
        &WorkflowValidationOptions {
            domain_providers: Some(&providers),
            acdd_modules: None,
            require_bound_commands: false,
            spec_collections: None,
        },
    )
    .unwrap();

    let child_typo_tag = resolve_workflow_from_str_with_dirs(
        "version: 2\ninherit: code\ntags: [frontend]\ngates_patch:\n  - id: tasks.build\n    when: typo_tag\n",
        "child-typo",
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let typo_err = validate_workflow(
        &child_typo_tag,
        &WorkflowValidationOptions {
            domain_providers: Some(&providers),
            acdd_modules: None,
            require_bound_commands: false,
            spec_collections: None,
        },
    )
    .unwrap_err();
    assert_eq!(typo_err.code, ErrorCode::WorkflowSchemaInvalid);

    // Undeclared parent `when:` tag typo must NOT be promoted into child `tags:` when child overrides `tags:`.
    fs::write(
        root.join("custom/workflows/parent-typo.yaml"),
        "version: 2\ninherit: code\ntags: [default]\ngates_patch:\n  - id: tasks.build\n    when: parent_undeclared_typo\n",
    )
    .unwrap();
    let child_of_typo = resolve_workflow_from_str_with_dirs(
        "version: 2\ninherit: parent-typo\ntags: [frontend]\n",
        "child-of-typo",
        None,
        Some(root),
        None,
        None,
    )
    .unwrap();
    assert!(!child_of_typo.tags.contains("parent_undeclared_typo"));
    let parent_typo_err = validate_workflow(
        &child_of_typo,
        &WorkflowValidationOptions {
            domain_providers: Some(&providers),
            acdd_modules: None,
            require_bound_commands: false,
            spec_collections: None,
        },
    )
    .unwrap_err();
    assert_eq!(parent_typo_err.code, ErrorCode::WorkflowSchemaInvalid);

    // 5. inherit.rs patch bugs: tools: null, tools + tools_add, use_template + inline overrides, scope_args_by_pattern.
    let patch_yaml = r#"version: 2
inherit: code
scope_args_by_pattern:
  "crates/a/**": "-p crate-a"
  "crates/b/**": "-p crate-b"
commands:
  test: "cargo test {scope_target} {test_filter}"
  build_check:
    command: "cargo check {scope_target}"
    scope_args_by_pattern:
      "crates/a/**": "--package override-a"
  plain_cmd: "echo ok"
gate_templates:
  pair:
    command: build_check
    guidance: [task.code]
    max_attempts: 4
    gates:
      - id: s1
        agent: builder
        proof: command
        pass: s2
      - id: s2
        agent: independent_reviewer
        proof: review
        contours: [paths]
        independent_from: [s1]
gates_patch:
  - id: tasks.impl_review
    tools: null
  - id: tasks.build
    tools: [acdd_read]
    tools_add: [acdd_verify]
  - id: pair_container
    before: run_tests
    use: pair
    max_attempts: 2
    gates:
      - id: s1
        max_attempts: 5
"#;
    let patched =
        resolve_workflow_from_str_with_dirs(patch_yaml, "patched", None, None, None, None).unwrap();
    let tb = patched.gates.iter().find_map(|g| g.swarm.as_ref()).unwrap();
    let review_g = tb.gates.iter().find(|g| g.id == "impl_review").unwrap();
    assert_eq!(
        review_g.tools.as_deref(),
        Some(&[][..]),
        "tools: null must clear to Some([])"
    );
    assert!(patched.effective_tools(review_g).is_empty());
    let build_g = tb.gates.iter().find(|g| g.id == "build").unwrap();
    assert_eq!(
        patched.effective_tools(build_g),
        &["acdd_read".to_owned(), "acdd_verify".to_owned()]
    );

    let pair_g = patched
        .gates
        .iter()
        .find(|g| g.id == "pair_container")
        .unwrap();
    assert_eq!(pair_g.max_attempts, 2);
    assert_eq!(pair_g.gates.len(), 2);
    assert_eq!(pair_g.gates[0].id, "s1");
    assert_eq!(pair_g.gates[0].max_attempts, 5);
    assert_eq!(pair_g.gates[0].command.as_deref(), Some("build_check"));
    assert_eq!(pair_g.gates[1].id, "s2");

    // Top-level scope_args_by_pattern stays deduplicated on profile; per-command overrides stay sparse.
    assert_eq!(
        patched
            .scope_args_by_pattern
            .get("crates/a/**")
            .map(String::as_str),
        Some("-p crate-a")
    );
    assert_eq!(
        patched
            .scope_args_by_pattern
            .get("crates/b/**")
            .map(String::as_str),
        Some("-p crate-b")
    );
    assert!(matches!(
        patched.commands.get("test"),
        Some(CommandDef::Script(s)) if s == "cargo test {scope_target} {test_filter}"
    ));
    match patched.commands.get("build_check").unwrap() {
        CommandDef::Detailed(d) => {
            assert_eq!(
                d.scope_args_by_pattern
                    .get("crates/a/**")
                    .map(String::as_str),
                Some("--package override-a")
            );
            assert!(!d.scope_args_by_pattern.contains_key("crates/b/**"));
        }
        other => panic!("expected Detailed, got {other:?}"),
    }
    assert!(
        matches!(patched.commands.get("plain_cmd"), Some(CommandDef::Script(s)) if s == "echo ok")
    );
}

#[test]
fn resolve_builtin_prefers_workspace_overlay_only_when_inheriting_same_builtin() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let wf_dir = root.join(".acdd/workflows");
    fs::create_dir_all(&wf_dir).unwrap();

    // Overlay inherits `debloat` -> must be selected when resolving `"debloat"`.
    fs::write(
        wf_dir.join("debloat.yaml"),
        "version: 2\ninherit: debloat\ncommands:\n  verify_all: \"echo bound\"\n",
    )
    .unwrap();
    let resolved = resolve_workflow_ref_with_dirs("debloat", Some(root), None, None).unwrap();
    assert_eq!(
        resolved.workflow_id.as_str(),
        ".acdd/workflows/debloat.yaml"
    );
    assert!(matches!(
        resolved.commands.get("verify_all"),
        Some(CommandDef::Script(s)) if s == "echo bound"
    ));

    // Same filename inheriting a different base -> must NOT shadow built-in `debloat`.
    fs::write(
        wf_dir.join("debloat.yaml"),
        "version: 2\ninherit: base\ncommands:\n  verify_all: \"echo unrelated\"\ngates:\n  - id: g\n    proof: none\n",
    )
    .unwrap();
    let builtin = resolve_workflow_ref_with_dirs("debloat", Some(root), None, None).unwrap();
    assert_eq!(builtin.workflow_id.as_str(), "debloat");
    assert!(matches!(
        builtin.commands.get("verify_all"),
        Some(CommandDef::Unbound { .. })
    ));
}
