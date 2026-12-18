use super::*;

#[test]
fn inv_single_owner_architectural_fences() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));

    // 1. CLI validation is a thin (< 150-line) adapter delegating to `acdd_state::validate`.
    let cli_validate_path = manifest_dir.join("src/cli/validate.rs");
    let cli_validate_raw = std::fs::read_to_string(&cli_validate_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", cli_validate_path.display()));
    let cli_validate_lines = cli_validate_raw.lines().count();
    assert!(
        cli_validate_lines < 150,
        "src/cli/validate.rs must stay < 150 lines (got {cli_validate_lines})"
    );
    let cli_validate_code = strip_rust_comments(&cli_validate_raw);
    assert!(
        cli_validate_code.contains("acdd_state::validate"),
        "src/cli/validate.rs must delegate to acdd_state::validate"
    );
    for forbidden in ["parse_spec", "VecDeque", "in_degree"] {
        assert!(
            !cli_validate_code.contains(forbidden),
            "src/cli/validate.rs must not duplicate spec parsing or DAG cycle detection ('{forbidden}')"
        );
    }

    // 2. `crates/acdd-state/src/machine/graph.rs` reuses `crate::workflow::when::WhenExpr`.
    let graph_path = manifest_dir.join("crates/acdd-state/src/machine/graph.rs");
    let graph_raw = std::fs::read_to_string(&graph_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", graph_path.display()));
    let graph_code = strip_rust_comments(&graph_raw);
    assert!(
        graph_code.contains("crate::workflow::when"),
        "crates/acdd-state/src/machine/graph.rs must use crate::workflow::when"
    );
    for forbidden in ["enum WhenExpr", "fn tokenize_when", "fn eval_when"] {
        assert!(
            !graph_code.contains(forbidden),
            "crates/acdd-state/src/machine/graph.rs must not duplicate WhenExpr parser/evaluator ('{forbidden}')"
        );
    }

    // 3. Single-owner fences across `crates/{acdd-core,acdd-state,acdd-index}/src` and `src`.
    let mut all_src_rs = Vec::new();
    for root in [
        "crates/acdd-core/src",
        "crates/acdd-state/src",
        "crates/acdd-index/src",
        "src",
    ] {
        collect_rs_files(&manifest_dir.join(root), &mut all_src_rs);
    }
    assert!(
        !all_src_rs.is_empty(),
        "expected .rs files across workspace roots"
    );
    let forbidden_glob_engines = [
        "fn glob_matches",
        "fn glob_match_bytes",
        "fn match_pattern_intersection",
        "fn segment_globs_intersect",
        "fn is_valid_scope_glob",
        "fn has_valid_scope_braces",
        "fn has_balanced_nonempty_braces",
        "fn expand_glob_braces",
    ];
    let banned_duplicate_fns = [
        "fn verify_no_symlink_traversal",
        "fn glob_pattern_matches",
        "fn matches_path_pattern",
        "fn now_utc_iso(",
        "fn collapse_placeholder_spaces",
        "fn crate_name_from_cargo_toml",
    ];
    let mut violations = Vec::new();
    for file in &all_src_rs {
        let raw = std::fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
        let code = strip_rust_comments(&raw);
        let rel = file
            .strip_prefix(manifest_dir)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        if rel != "crates/acdd-core/src/path_policy.rs" {
            for pat in forbidden_glob_engines {
                if code.contains(pat) {
                    violations.push(format!("{rel}: duplicate glob/overlap helper '{pat}' (delegate to acdd_core::path_policy)"));
                }
            }
        }
        if rel != "crates/acdd-core/src/git.rs" && !rel.starts_with("crates/acdd-core/src/git/") {
            if code.contains("Command::new(\"git\")")
                || code
                    .split_whitespace()
                    .collect::<String>()
                    .contains("Command::new(\"git\")")
            {
                violations.push(format!("{rel}: direct `Command::new(\"git\")` forbidden outside crates/acdd-core/src/git/"));
            }
            if code.contains("fn read_git_blob_utf8") {
                violations.push(format!("{rel}: duplicate `fn read_git_blob_utf8` forbidden outside crates/acdd-core/src/git/"));
            }
        }
        for pat in banned_duplicate_fns {
            if code.contains(pat) {
                violations.push(format!("{rel}: banned duplicate helper '{pat}'"));
            }
        }
        let check_prod_temp = rel.starts_with("src/")
            || rel.starts_with("crates/acdd-index/src/")
            || rel.starts_with("crates/acdd-state/src/");
        if check_prod_temp && strip_cfg_test_items(&code).contains("env::temp_dir") {
            violations.push(format!(
                "{rel}: production `env::temp_dir` forbidden (use `acdd_core::fs::temp::ScopedTempDir`)"
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "INV-SINGLE-OWNER architectural fence violations:\n{}",
        violations.join("\n")
    );
    for delegator in [
        "crates/acdd-state/src/workflow/validate/mod.rs",
        "crates/acdd-state/src/machine/schedule.rs",
        "crates/acdd-state/src/validate.rs",
    ] {
        let code =
            strip_rust_comments(&std::fs::read_to_string(manifest_dir.join(delegator)).unwrap());
        assert!(
            code.contains("acdd_core::path_policy"),
            "{delegator} must delegate to acdd_core::path_policy"
        );
    }

    // 4. Embedded `base.yaml` is domain-pure and `code.yaml` inherits `base`.
    let base_profile_raw = std::fs::read_to_string(
        manifest_dir.join("crates/acdd-state/src/workflow/embedded/base.yaml"),
    )
    .unwrap();
    for forbidden in ["101", "134", ".acdd/frameworks", "code.", "docs."] {
        assert!(
            !base_profile_raw.contains(forbidden),
            "embedded base.yaml must stay domain-pure (found '{forbidden}')"
        );
    }
    let code_profile_raw = std::fs::read_to_string(
        manifest_dir.join("crates/acdd-state/src/workflow/embedded/code.yaml"),
    )
    .unwrap();
    let code_profile_yaml: serde_yaml::Value = serde_yaml::from_str(&code_profile_raw).unwrap();
    assert_eq!(
        code_profile_yaml["inherit"].as_str(),
        Some("base"),
        "embedded code.yaml must use `inherit: base`"
    );

    // 5. Embedded directory holds strictly the core triad (`base`, `code`, `documentation`);
    //    `audit.yaml`, `spec_planning.yaml`, and `hotfix.yaml` live in `skills/acdd/references/acdd-workflow-examples/`.
    for removed in ["in_place.yaml", "audit.yaml", "spec_planning.yaml"] {
        assert!(
            !manifest_dir
                .join("crates/acdd-state/src/workflow/embedded")
                .join(removed)
                .exists(),
            "embedded {removed} must be absent from core embedded triad"
        );
    }
    let examples_dir = manifest_dir.join("skills/acdd/references/acdd-workflow-examples");
    let audit_raw = std::fs::read_to_string(examples_dir.join("audit.yaml")).unwrap();
    let audit_yaml: serde_yaml::Value = serde_yaml::from_str(&audit_raw).unwrap();
    assert_eq!(
        audit_yaml["inherit"].as_str(),
        Some("base"),
        "audit.yaml example must use `inherit: base`"
    );
    assert_eq!(
        audit_yaml["git"]["isolation"].as_str(),
        Some("in_place"),
        "audit.yaml must isolate in_place"
    );
    assert_eq!(
        audit_yaml["save"].as_str(),
        Some("none"),
        "audit.yaml must default save: none"
    );
    let triage_gate = audit_yaml["gates"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|g| g["id"].as_str() == Some("triage"))
        .expect("audit.yaml must declare triage gate");
    assert_eq!(
        triage_gate["save"]["readonly"]["report"].as_str(),
        Some(".acdd/reports/{run_name}.md"),
        "audit.yaml triage gate must declare explicit save.readonly.report"
    );

    // 6. `spec_planning.yaml` and `hotfix.yaml` examples match structural invariants without hardcoded runners/models.
    let sp_raw = std::fs::read_to_string(examples_dir.join("spec_planning.yaml")).unwrap();
    let sp_yaml: serde_yaml::Value = serde_yaml::from_str(&sp_raw).unwrap();
    assert_eq!(sp_yaml["inherit"].as_str(), Some("base"));
    assert_eq!(sp_yaml["git"]["isolation"].as_str(), Some("in_place"));
    assert_eq!(sp_yaml["save"].as_str(), Some("none"));
    assert!(sp_yaml["agents"]["architect"]["runner"].is_null());
    assert!(sp_yaml["agents"]["architect"]["models"].is_null());
    let sp_review = sp_yaml["gates"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|g| g["id"].as_str() == Some("review"))
        .expect("spec_planning.yaml must declare review gate");
    assert_eq!(
        sp_review["save"]["readonly"]["report"].as_str(),
        Some(".acdd/reports/{run_name}.md")
    );
    assert!(examples_dir.join("hotfix.yaml").is_file());
}
