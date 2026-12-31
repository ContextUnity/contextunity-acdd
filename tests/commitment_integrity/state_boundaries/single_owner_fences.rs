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
        "crates/acdd-code/src",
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
            || rel.starts_with("crates/acdd-code/src/")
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

    // 7. Operational limits SSOT fence (`INV-LIMITS-SINGLE-OWNER`).
    verify_limits_ssot_fence(manifest_dir);
}

fn contains_duration_from_call(text: &str, require_digit_arg: bool) -> bool {
    let mut rest = text;
    while let Some(idx) = rest.find("Duration::from_") {
        let after = &rest[idx + "Duration::from_".len()..];
        let Some(open) = after.find('(') else {
            break;
        };
        let fn_suffix = &after[..open];
        if matches!(fn_suffix, "secs" | "millis" | "micros" | "nanos") {
            if !require_digit_arg {
                return true;
            }
            if after[open + 1..]
                .trim_start()
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_digit())
            {
                return true;
            }
        }
        rest = &after[open + 1..];
    }
    false
}

fn contains_numeric_call_arg(text: &str, needle: &str) -> bool {
    let mut rest = text;
    while let Some(idx) = rest.find(needle) {
        let after = &rest[idx + needle.len()..];
        if after
            .trim_start()
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_digit())
        {
            return true;
        }
        rest = after;
    }
    false
}

fn contains_numeric_busy_timeout_sql(code: &str) -> bool {
    let lower = code.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(idx) = rest.find("busy_timeout") {
        let after = rest[idx + "busy_timeout".len()..].trim_start();
        if let Some(rhs) = after.strip_prefix('=') {
            if rhs
                .trim_start()
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_digit())
            {
                return true;
            }
        }
        rest = after;
    }
    false
}

fn is_deadline_fenced_path(rel: &str) -> bool {
    rel.starts_with("crates/acdd-code/src/ast/")
        || rel == "crates/acdd-code/src/store/ast_search.rs"
        || rel == "crates/acdd-code/src/spectrum/lint/ast_pattern.rs"
        || rel.starts_with("crates/acdd-code/src/reader/edit_pulse/")
        || rel == "crates/acdd-code/src/store/cache.rs"
        || rel == "crates/acdd-state/src/git_ops/ref_cleanup.rs"
}

fn limits_ssot_violations_in_source(rel: &str, raw: &str) -> Vec<String> {
    let code = strip_cfg_test_items(&strip_rust_comments(raw));
    let mut violations = Vec::new();
    for forbidden in [
        "QueryBudget::new",
        "SCORE_QUERY_BUDGET_SECS",
        "SECONDARY_LOCK_TIMEOUT",
        "SECONDARY_LOCK_POLL_INTERVAL",
    ] {
        if code.contains(forbidden) {
            violations.push(format!("{rel}: forbidden legacy limit token '{forbidden}'"));
        }
    }
    let bytes = code.as_bytes();
    for (needle, label) in [
        ("QueryBudget::with_duration(", "QueryBudget::with_duration"),
        (".busy_timeout(", "busy_timeout"),
    ] {
        let mut offset = 0usize;
        while let Some(pos) = code[offset..].find(needle) {
            let open = offset + pos + needle.len() - 1;
            let end = scan_balanced_end(bytes, open, b'(', b')', false);
            let args = &code[open..end];
            let require_digit = label == "busy_timeout";
            if contains_duration_from_call(args, require_digit) {
                violations.push(format!("{rel}: unowned Duration::from_* inside {label}"));
            }
            offset = end.max(open + 1);
        }
    }
    let mut offset = 0usize;
    while let Some(pos) = code[offset..].find("PageRankConfig") {
        let after = &code[offset + pos + "PageRankConfig".len()..];
        let trimmed = after.trim_start();
        if let Some(brace_rel) = trimmed.starts_with('{').then(|| {
            let lead = after.len() - trimmed.len();
            offset + pos + "PageRankConfig".len() + lead
        }) {
            let end = scan_balanced_end(bytes, brace_rel, b'{', b'}', false);
            let body = &code[brace_rel..end];
            if let Some(bpos) = body.find("budget") {
                let b_after = body[bpos + "budget".len()..].trim_start();
                if let Some(val) = b_after.strip_prefix(':') {
                    let val_end = val.find([',', '}']).unwrap_or(val.len());
                    if contains_duration_from_call(&val[..val_end], true) {
                        violations.push(format!("{rel}: raw numeric PageRankConfig.budget"));
                    }
                }
            }
            offset = end.max(brace_rel + 1);
        } else {
            offset += pos + "PageRankConfig".len();
        }
    }
    if contains_numeric_busy_timeout_sql(&code) {
        violations.push(format!("{rel}: raw numeric busy_timeout SQL literal"));
    }
    if is_deadline_fenced_path(rel) {
        if contains_duration_from_call(&code, true) {
            violations.push(format!("{rel}: raw numeric Duration::from_* deadline"));
        }
        if contains_numeric_call_arg(&code, "set_timeout_micros(") {
            violations.push(format!("{rel}: raw numeric set_timeout_micros literal"));
        }
    }
    violations
}

fn verify_limits_ssot_fence(manifest_dir: &Path) {
    let owner_path = manifest_dir.join("crates/acdd-core/src/contracts/limits.rs");
    let owner_src = std::fs::read_to_string(&owner_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", owner_path.display()));
    for required in [
        "enum QueryBudgetClass",
        "pub mod sqlite",
        "pub mod locks",
        "pub mod ast",
    ] {
        assert!(
            owner_src.contains(required),
            "crates/acdd-core/src/contracts/limits.rs must declare '{required}'"
        );
    }

    // Synthetic matrix proving both fail-closed detection and false-positive immunity.
    let cases = [
        ("crates/acdd-code/src/store/x.rs", "let _ = QueryBudget::new(conn);", false),
        ("crates/acdd-code/src/store/x.rs", "const SCORE_QUERY_BUDGET_SECS: u64 = 60;", false),
        ("crates/acdd-code/src/store/x.rs", "let _ = QueryBudget::with_duration(conn, Duration::from_secs(60));", false),
        ("crates/acdd-code/src/store/x.rs", "let _ = QueryBudget::with_duration(\n    conn,\n    std::time::Duration::from_secs(FOO_SECS),\n);", false),
        ("crates/acdd-code/src/store/x.rs", "let cfg = PageRankConfig { budget: Duration::from_secs(2), ..Default::default() };", false),
        ("crates/acdd-code/src/store/x.rs", "conn.execute_batch(\"PRAGMA busy_timeout = 5000;\");", false),
        ("crates/acdd-state/src/store/sqlite/x.rs", "conn.busy_timeout(Duration::from_secs(2));", false),
        ("crates/acdd-code/src/ast/parse.rs", "parser.set_timeout_micros(2_000_000);", false),
        ("crates/acdd-code/src/store/ast_search.rs", "let d = Instant::now() + Duration::from_secs(5);", false),
        ("crates/acdd-code/src/reader/edit_pulse/rules.rs", "let d = Duration::from_millis(500);", false),
        ("crates/acdd-state/src/git_ops/ref_cleanup.rs", "const SECONDARY_LOCK_TIMEOUT: u64 = 500;", false),
        ("crates/acdd-code/src/store/reader/open.rs", "backup.run_to_completion(32, Duration::from_millis(5), None);", true),
        ("crates/acdd-code/src/store/facade/codemap.rs", "conn.busy_timeout(std::time::Duration::from_millis(millis)); conn.query_row(\"PRAGMA busy_timeout\", [], |r| r.get(0));", true),
        ("crates/acdd-state/src/store/sqlite/mod.rs", "//! PRAGMA busy_timeout = 5000\nfn ok() {}", true),
        ("crates/acdd-code/src/ast/mod.rs", "#[cfg(test)]\nfn t() { let _ = Duration::from_secs(30); }", true),
        ("crates/acdd-code/src/spectrum/lint/catalog/test_strength_examples.rs", "let s = \"std::time::Duration::from_millis(10)\";", true),
    ];
    for (path, snippet, should_pass) in cases {
        let got = limits_ssot_violations_in_source(path, snippet);
        assert_eq!(
            got.is_empty(),
            should_pass,
            "limits SSOT synthetic case ({path}): snippet={snippet:?} got={got:?}"
        );
    }

    let mut fenced_files = Vec::new();
    for dir in [
        "crates/acdd-code/src/store",
        "crates/acdd-code/src/ast",
        "crates/acdd-state/src/store/sqlite",
    ] {
        collect_rs_files(&manifest_dir.join(dir), &mut fenced_files);
    }
    fenced_files.push(manifest_dir.join("crates/acdd-state/src/git_ops/ref_cleanup.rs"));

    let mut violations = Vec::new();
    for file in &fenced_files {
        let raw = std::fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
        let rel = file
            .strip_prefix(manifest_dir)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        violations.extend(limits_ssot_violations_in_source(&rel, &raw));
    }
    assert!(
        violations.is_empty(),
        "INV-LIMITS-SINGLE-OWNER violations:\n{}",
        violations.join("\n")
    );
}
