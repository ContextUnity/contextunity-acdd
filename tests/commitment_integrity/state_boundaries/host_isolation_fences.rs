use super::*;

#[test]
fn inv_host_sqlite_parser_isolation_and_workspace_services_fences() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));

    // 1. Host `src/**` (non-test code) must stay free of `acdd_code`, `rusqlite`, `tree_sitter`,
    //    `petgraph`, `pulldown_cmark`, and `SqliteStateReader`.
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
            "acdd_code",
            "rusqlite",
            "tree_sitter",
            "petgraph",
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

    // 1b. Root `Cargo.toml` `[dependencies]` and `[dev-dependencies]` must contain zero
    //     `acdd-code`, `tree-sitter*`, `petgraph`, or `rusqlite` edges (INV-SLIM-ACDD-ZERO-TREESITTER).
    let root_cargo = std::fs::read_to_string(manifest_dir.join("Cargo.toml")).unwrap();
    assert!(
        root_cargo.contains("[dependencies]"),
        "root Cargo.toml must declare [dependencies]"
    );
    let mut section = "";
    for line in root_cargo.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            section = trimmed;
            continue;
        }
        if matches!(section, "[dependencies]" | "[dev-dependencies]") {
            let dep_key = trimmed.split('=').next().unwrap_or("").trim();
            if dep_key == "acdd-code"
                || dep_key.starts_with("tree-sitter")
                || dep_key == "petgraph"
                || dep_key == "rusqlite"
            {
                violations.push(format!(
                    "Cargo.toml {section}: forbidden root dependency '{dep_key}'"
                ));
            }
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
    //    zone) and `ARCH-HOST-PARSER-FREE` at error severity, verified via `acdd-code lint`.
    let rules_yaml = std::fs::read_to_string(manifest_dir.join(".acdd/lint/rules.yaml"))
        .expect("read .acdd/lint/rules.yaml");
    assert!(
        rules_yaml.contains("severity: error"),
        ".acdd/lint/rules.yaml must enforce error severity"
    );
    for rule_id in ["ARCH-HOST-SQLITE-CONFINED", "ARCH-HOST-PARSER-FREE"] {
        assert!(
            rules_yaml.contains(&format!("id: {rule_id}")),
            "missing rule {rule_id} in .acdd/lint/rules.yaml"
        );
    }

    // Seam proof: `acdd-code lint` with the repository `.acdd/lint/` rules fails closed on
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
    for lint_file in ["rules.yaml", "zones.yaml"] {
        let content = std::fs::read_to_string(manifest_dir.join(".acdd/lint").join(lint_file))
            .unwrap_or_else(|e| panic!("read .acdd/lint/{lint_file}: {e}"));
        ws.write(format!(".acdd/lint/{lint_file}"), &content);
    }
    ws.build();
    let out = ws.run_acdd_bin(&["--format", "json", "lint", "--categories", "arch"]);
    assert_ne!(
        out.status.code(),
        Some(0),
        "arch lint must fail closed on rogue host imports"
    );
    let lint_resp: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "acdd-code lint should emit valid JSON: {e}\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let items = lint_resp["items"].as_array().unwrap();
    let find_violation = |rule_id: &str, needle: &str| {
        items.iter().find(|it| {
            it["rule_id"] == rule_id
                && it["path"].as_str() == Some("src/rogue.rs")
                && it.to_string().contains(needle)
        })
    };
    let rusqlite_v = find_violation("ARCH-HOST-SQLITE-CONFINED", "rusqlite");
    assert!(
        rusqlite_v.is_some(),
        "expected ARCH-HOST-SQLITE-CONFINED on rusqlite: {items:?}"
    );
    assert_eq!(rusqlite_v.unwrap()["severity"], "error");
    let state_reader_v = find_violation("ARCH-HOST-SQLITE-CONFINED", "SqliteStateReader");
    assert!(
        state_reader_v.is_some(),
        "expected ARCH-HOST-SQLITE-CONFINED on SqliteStateReader: {items:?}"
    );
    assert_eq!(state_reader_v.unwrap()["severity"], "error");
    let ts_v = find_violation("ARCH-HOST-PARSER-FREE", "tree_sitter");
    assert!(
        ts_v.is_some(),
        "expected ARCH-HOST-PARSER-FREE on tree_sitter: {items:?}"
    );
    assert_eq!(ts_v.unwrap()["severity"], "error");
    let md_v = find_violation("ARCH-HOST-PARSER-FREE", "pulldown_cmark");
    assert!(
        md_v.is_some(),
        "expected ARCH-HOST-PARSER-FREE on pulldown_cmark: {items:?}"
    );
    assert_eq!(md_v.unwrap()["severity"], "error");
}
