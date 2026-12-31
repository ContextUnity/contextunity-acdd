use super::*;

#[test]
fn acdd_state_cargo_dependencies_and_pure_core_import_fence() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !manifest_dir.join("crates/acdd-spi").exists(),
        "crates/acdd-spi must remain folded into crates/acdd-core"
    );

    let core_src_dir = manifest_dir.join("crates/acdd-core/src");
    for moved in [
        "commitments.rs",
        "interner.rs",
        "models.rs",
        "semantic.rs",
        "typed_facts.rs",
    ] {
        assert!(
            !core_src_dir.join(moved).exists(),
            "crates/acdd-core/src/{moved} must remain moved into crates/acdd-index"
        );
    }

    let core_cargo_path = manifest_dir.join("crates/acdd-core/Cargo.toml");
    let core_cargo = std::fs::read_to_string(&core_cargo_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", core_cargo_path.display()));
    let parsed_core_cargo: toml::Value = toml::from_str(&core_cargo)
        .unwrap_or_else(|e| panic!("parse {}: {e}", core_cargo_path.display()));
    let core_forbidden_crates = [
        "acdd-lint",
        "unsafe-libyaml",
        "acdd-index",
        "acdd-state",
        "rusqlite",
        "tree-sitter",
        "zstd",
        "rayon",
        "hashbrown",
        "clap",
        "rmcp",
        "tokio",
    ];
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(table) = parsed_core_cargo
            .get(section)
            .and_then(toml::Value::as_table)
        {
            for forbidden in core_forbidden_crates {
                assert!(
                    !table.contains_key(forbidden),
                    "crates/acdd-core/Cargo.toml [{section}] must not depend on '{forbidden}'"
                );
            }
        }
    }

    let state_dir = manifest_dir.join("crates/acdd-state");
    let state_cargo_path = state_dir.join("Cargo.toml");
    let state_cargo = std::fs::read_to_string(&state_cargo_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", state_cargo_path.display()));
    let parsed_cargo: toml::Value = toml::from_str(&state_cargo)
        .unwrap_or_else(|e| panic!("parse {}: {e}", state_cargo_path.display()));

    let forbidden_crates = [
        "acdd-index",
        "acdd-lint",
        "tree-sitter",
        "clap",
        "rmcp",
        "tokio",
    ];
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(table) = parsed_cargo.get(section).and_then(toml::Value::as_table) {
            for forbidden in forbidden_crates {
                assert!(
                    !table.contains_key(forbidden),
                    "crates/acdd-state/Cargo.toml [{section}] must not depend on '{forbidden}'"
                );
            }
        }
    }

    // Check Pure Core (`crates/acdd-state/src/machine/**`) and rusqlite isolation across `crates/acdd-state/src/**`.
    let state_src_dir = state_dir.join("src");
    let mut files = Vec::new();
    collect_rs_files(&state_src_dir, &mut files);
    assert!(
        !files.is_empty(),
        "expected Rust source files under {}",
        state_src_dir.display()
    );

    let machine_dir = state_src_dir.join("machine");
    let sqlite_dir = state_src_dir.join("store/sqlite");

    // Table-driven fence rules checked against every file under `crates/acdd-state/src/**`.
    let pure_core_forbidden: &[(&str, &str)] = &[
        ("std::fs", "fs"),
        ("std::process", "process"),
        ("std::net", "net"),
        ("rusqlite", "rusqlite"),
    ];

    for file in &files {
        let raw = std::fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
        let code = strip_rust_comments(&raw);
        let rel = file.strip_prefix(manifest_dir).unwrap_or(file);

        if file.starts_with(&machine_dir) {
            for &(path_pat, mod_name) in pure_core_forbidden {
                assert!(
                    !code.contains(path_pat) && !contains_brace_std_import(&code, mod_name),
                    "Pure Core file {} must not import or reference '{}'",
                    rel.display(),
                    path_pat
                );
            }
        }

        if !file.starts_with(&sqlite_dir) {
            assert!(
                !code.contains("rusqlite"),
                "file {} outside crates/acdd-state/src/store/sqlite/ must not import or reference 'rusqlite'",
                rel.display()
            );
        } else {
            let prod_code = strip_cfg_test_items(&code);
            for forbidden in [
                "acdd_core::git",
                "crate::git_ops",
                "crate::spec",
                "crate::usecases",
            ] {
                assert!(
                    !prod_code.contains(forbidden),
                    "SQLite store file {} must not reference '{forbidden}'",
                    rel.display()
                );
            }
        }
    }
}

#[test]
fn three_crate_wiring_and_state_bridge_providers_seam() {
    // acdd-core: hashing, scanner limits, and path policy predicates
    assert_eq!(
        acdd_core::format::hash::stable_hash64("workspace_boundary"),
        7897085170651836845
    );
    assert_ne!(
        acdd_core::format::hash::stable_hash64("workspace_boundary"),
        acdd_core::format::hash::stable_hash64("other_boundary")
    );
    let limits = acdd_core::config::schema::ScannerLimits::default();
    assert_eq!(limits.max_files, 100_000);
    assert!(limits.max_file_bytes > 0);
    assert!(limits.max_total_bytes > 0);
    let path_policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    assert!(path_policy.is_candidate_included("Cargo.lock"));
    assert!(path_policy.is_candidate_included("src/lib.rs"));
    assert!(!path_policy.is_candidate_included(".git/HEAD"));

    // acdd-state + host state_bridge::build_domain_providers (zero acdd_code/rusqlite in root host)
    let ws = crate::common::Workspace::new();
    let backend =
        acdd_state::store::sqlite::SqliteStateBackend::open(ws.path("test-state-store.sqlite"))
            .unwrap();
    assert_eq!(
        backend.read_meta().unwrap().schema_version,
        acdd_state::store::sqlite::schema::CURRENT_SCHEMA_VERSION
    );
    assert!(ws.path("test-state-store.sqlite").is_file());
    drop(backend);

    let default_adapter = acdd_core::config::Adapter::default();
    assert_eq!(default_adapter.roots.len(), 0);
    assert_eq!(default_adapter.linked_workspaces.len(), 0);
    assert_eq!(default_adapter.index_zones.len(), 0);
    let providers =
        acdd::state_bridge::build_domain_providers(ws.root(), &default_adapter, None, Vec::new())
            .expect("state_bridge domain providers must initialize cleanly");
    assert!(providers.plugin_tools().is_empty());
}
