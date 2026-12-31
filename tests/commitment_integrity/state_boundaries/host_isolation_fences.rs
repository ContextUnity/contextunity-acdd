use super::*;

#[test]
fn inv_host_sqlite_parser_isolation_and_workspace_services_fences() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));

    // 1. Host `src/**` (non-test code) must stay free of `rusqlite`, `tree_sitter`,
    //    `pulldown_cmark`, and `SqliteStateReader`.
    let mut host_rs = Vec::new();
    collect_rs_files(&manifest_dir.join("src"), &mut host_rs);
    assert!(!host_rs.is_empty());

    let mut violations = Vec::new();
    for file in &host_rs {
        let raw = std::fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
        let prod_code = strip_cfg_test_items(&strip_rust_comments(&raw));
        let rel = file
            .strip_prefix(manifest_dir)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        for forbidden in [
            "rusqlite",
            "tree_sitter",
            "pulldown_cmark",
            "SqliteStateReader",
        ] {
            if prod_code.contains(forbidden) {
                violations.push(format!(
                    "{rel}: forbidden host dependency token '{forbidden}' in src/**"
                ));
            }
        }
        if (rel.starts_with("src/cli/") || rel.starts_with("src/mcp/"))
            && prod_code.contains("acdd_state::store::sqlite")
        {
            violations.push(format!(
                "{rel}: transport layer must not import acdd_state::store::sqlite directly"
            ));
        }
    }

    // 2. Neither `acdd-index` nor `acdd-state` lib.rs may publicly re-export `rusqlite` or `Connection`.
    for lib_rel in [
        "crates/acdd-code/src/lib.rs",
        "crates/acdd-state/src/lib.rs",
    ] {
        let raw = std::fs::read_to_string(manifest_dir.join(lib_rel))
            .unwrap_or_else(|e| panic!("read {lib_rel}: {e}"));
        let prod_code = strip_cfg_test_items(&strip_rust_comments(&raw));
        for line in prod_code.lines() {
            if line.trim_start().starts_with("pub use")
                && (line.contains("rusqlite") || line.contains("::Connection"))
            {
                violations.push(format!(
                    "{lib_rel}: must not publicly re-export rusqlite/Connection: {line}"
                ));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Host SQLite/parser isolation violations:\n{}",
        violations.join("\n")
    );

    // 3. `WorkspaceServices` is the canonical host facade wired across CLI, MCP, and state_bridge.
    let services_code = strip_rust_comments(
        &std::fs::read_to_string(manifest_dir.join("src/state_bridge/services.rs")).unwrap(),
    );
    assert!(
        services_code.contains("pub struct WorkspaceServices"),
        "src/state_bridge/services.rs must define pub struct WorkspaceServices"
    );
    for consumer in [
        "src/cli/mod.rs",
        "src/cli/validate.rs",
        "src/cli/ctx.rs",
        "src/cli/dispatch_state/context.rs",
        "src/mcp/tools/state_tools.rs",
    ] {
        let code =
            strip_rust_comments(&std::fs::read_to_string(manifest_dir.join(consumer)).unwrap());
        assert!(
            code.contains("WorkspaceServices"),
            "{consumer} must route host state/index access through WorkspaceServices"
        );
    }

    // 4. `.acdd/lint/rules.yaml` enforces `ARCH-HOST-SQLITE-CONFINED` (including `state_sqlite`
    //    zone) and `ARCH-HOST-PARSER-FREE` at error severity, verified via `load_adapter` + `run_lint_with_diff`.
    let (_, lint) = acdd_code::scanner::load_workspace(manifest_dir, None)
        .expect("load_adapter must parse .acdd/lint/{rules,zones}.yaml");
    let find_rule = |id: &str| {
        lint.rules
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("missing rule {id} in .acdd/lint/rules.yaml"))
    };
    let sqlite_rule = find_rule("ARCH-HOST-SQLITE-CONFINED");
    assert_eq!(
        sqlite_rule.severity(),
        acdd_code::lint_contract::LintSeverity::Error
    );
    assert_eq!(
        sqlite_rule.kind,
        acdd_code::lint_contract::ArchRuleKind::ForbidDependency
    );
    let sqlite_from = sqlite_rule
        .from
        .as_ref()
        .expect("ARCH-HOST-SQLITE-CONFINED.from");
    let sqlite_to = sqlite_rule
        .to
        .as_ref()
        .expect("ARCH-HOST-SQLITE-CONFINED.to");
    assert!(
        sqlite_from.paths.iter().any(|p| p == "src/**"),
        "ARCH-HOST-SQLITE-CONFINED.from.paths must cover src/**"
    );
    assert!(
        sqlite_to.zones.iter().any(|z| z == "state_sqlite"),
        "ARCH-HOST-SQLITE-CONFINED.to.zones must include state_sqlite"
    );
    for sym in ["rusqlite", "SqliteStateReader"] {
        assert!(
            sqlite_to.external_symbols.iter().any(|s| s == sym),
            "ARCH-HOST-SQLITE-CONFINED.to.external_symbols must include {sym}"
        );
    }

    let parser_rule = find_rule("ARCH-HOST-PARSER-FREE");
    assert_eq!(
        parser_rule.severity(),
        acdd_code::lint_contract::LintSeverity::Error
    );
    assert_eq!(
        parser_rule.kind,
        acdd_code::lint_contract::ArchRuleKind::ForbidDependency
    );
    let parser_from = parser_rule
        .from
        .as_ref()
        .expect("ARCH-HOST-PARSER-FREE.from");
    let parser_to = parser_rule.to.as_ref().expect("ARCH-HOST-PARSER-FREE.to");
    assert!(
        parser_from.paths.iter().any(|p| p == "src/**"),
        "ARCH-HOST-PARSER-FREE.from.paths must cover src/**"
    );
    for sym in ["tree_sitter", "pulldown_cmark"] {
        assert!(
            parser_to.external_symbols.iter().any(|s| s == sym),
            "ARCH-HOST-PARSER-FREE.to.external_symbols must include {sym}"
        );
    }

    // Seam proof: `run_lint_with_diff` with the repository `ArchitectureConfig` fails closed on
    // `rusqlite`, `SqliteStateReader` (`state_sqlite`), `tree_sitter`, and `pulldown_cmark` in `src/**`.
    let ws = crate::common::Workspace::new();
    ws.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\".\", \"crates/acdd-state\"]\n[package]\nname = \"host\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nacdd-state = { path = \"crates/acdd-state\" }\n",
    );
    ws.write(
        "crates/acdd-state/Cargo.toml",
        "[package]\nname = \"acdd-state\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    ws.write("crates/acdd-state/src/lib.rs", "pub mod store;\n");
    ws.write("crates/acdd-state/src/store/mod.rs", "pub mod sqlite;\n");
    ws.write(
        "crates/acdd-state/src/store/sqlite/mod.rs",
        "pub struct SqliteStateReader;\n",
    );
    ws.write("src/lib.rs", "pub mod rogue;\n");
    ws.write(
        "src/rogue.rs",
        "use acdd_state::store::sqlite::SqliteStateReader;\nuse pulldown_cmark::Parser as MdParser;\nuse rusqlite::Connection;\nuse tree_sitter::Parser;\npub fn rogue() {\n    let _ = std::mem::size_of::<SqliteStateReader>();\n    let _ = std::mem::size_of::<Connection>();\n    let _ = std::mem::size_of::<Parser>();\n    let _ = std::mem::size_of::<MdParser>();\n}\n",
    );
    ws.build();
    let conn = ws.open();
    let page = acdd_core::response::QueryOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        Some(50),
        0,
        None,
        None,
    )
    .unwrap();
    let rule_ids = vec![
        "ARCH-HOST-SQLITE-CONFINED".to_owned(),
        "ARCH-HOST-PARSER-FREE".to_owned(),
    ];
    let lint_resp = acdd_code::spectrum::lint::run_lint_with_diff(
        &conn,
        &acdd_code::spectrum::lint::LintRequest {
            target: None,
            paths: None,
            categories: Some(&[acdd_code::lint_contract::LintCategory::Arch]),
            rule_ids: Some(&rule_ids),
            minimum_severity: None,
            architecture: Some(&lint),
            workspace_root: Some(ws.root()),
            page: &page,
        },
        None,
    )
    .expect("run_lint_with_diff");
    let items = lint_resp["items"].as_array().unwrap();
    let has_violation = |rule_id: &str, needle: &str| {
        items.iter().any(|it| {
            it["rule_id"] == rule_id
                && it["path"].as_str() == Some("src/rogue.rs")
                && it.to_string().contains(needle)
        })
    };
    assert!(
        has_violation("ARCH-HOST-SQLITE-CONFINED", "rusqlite"),
        "expected ARCH-HOST-SQLITE-CONFINED on rusqlite: {items:?}"
    );
    assert!(
        has_violation("ARCH-HOST-SQLITE-CONFINED", "SqliteStateReader"),
        "expected ARCH-HOST-SQLITE-CONFINED on SqliteStateReader: {items:?}"
    );
    assert!(
        has_violation("ARCH-HOST-PARSER-FREE", "tree_sitter"),
        "expected ARCH-HOST-PARSER-FREE on tree_sitter: {items:?}"
    );
    assert!(
        has_violation("ARCH-HOST-PARSER-FREE", "pulldown_cmark"),
        "expected ARCH-HOST-PARSER-FREE on pulldown_cmark: {items:?}"
    );
}
