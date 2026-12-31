use super::*;

#[test]
fn docs_acdd_rule_extraction_and_cold_cache_delta_merkle_parity() {
    let zones = BTreeSet::from(["core".to_owned(), "app".to_owned()]);
    let doc_src = r#"---
title: Architecture Rules
doc_type: architecture
---
# Layering

> [!IMPORTANT]
> Invariant: `core` must not depend on `app`.
> INV-CORE-LEAF: [`leaf`](../src/core/leaf.rs)

```acdd-rule
id: INV-CORE-LEAF
invariant: INV-CORE-LEAF
severity: error
kind: forbid_dependency
from: { zones: ["core"] }
to: { zones: ["app"], external_symbols: ["rusqlite"] }
```

```markdown
- INV-FENCED-EXAMPLE: fenced examples must never become declared invariants.
```

```acdd-rule
id: BAD-YAML
kind: [unclosed
```

```acdd-rule
id: BAD-ZONE
kind: forbid_dependency
from: { zones: ["missing_zone"] }
to: { zones: ["core"] }
```

```acdd-rule
id: INV-CORE-LEAF
kind: doc_integrity
```
"#;
    let extracted =
        docs::extract_with_details_with_zones("docs/arch.md", doc_src, 0.0, &[], Some(&zones))
            .unwrap();
    assert_eq!(extracted.len(), 1);
    let (doc, details) = &extracted[0];
    assert_eq!(
        details["declared_invariants"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["INV-CORE-LEAF"],
        "fenced CodeBlock INV-* example must be skipped: {details}"
    );
    assert!(doc.is_invariant);
    let rules = details[NodeDetailKey::ARCH_RULES].as_array().unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0]["rule"]["id"], "INV-CORE-LEAF");
    assert!(rules[0]["line"].as_u64().unwrap() > 1);
    let rule_errors = details["arch_rule_errors"].as_array().unwrap();
    assert_eq!(rule_errors.len(), 3, "{rule_errors:?}");

    // Untouched docs omit arch_rules completely.
    let plain =
        docs::extract_with_details_with_zones("docs/plain.md", "# Plain\nText.\n", 0.0, &[], None)
            .unwrap();
    assert!(plain[0].1.get(NodeDetailKey::ARCH_RULES).is_none());

    // Cold, warm-cached, and delta builds preserve identical output_root across Nodes and Errors.
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        ".acdd/lint/zones.yaml",
        "zones:\n  core: [\"src/core/**\"]\n  app: [\"src/app/**\"]\n",
    );
    ws.write("src/core/leaf.rs", "pub fn leaf() {}\n");
    ws.write("src/app/main.rs", "pub fn main() {}\n");
    ws.write("docs/arch.md", doc_src);

    let _cache_dir = ws.path(".acdd/cache");
    let cold_db = ws.path(".acdd/cold.sqlite");
    let cached_db = ws.path(".acdd/cached.sqlite");
    let delta_db = ws.path(".acdd/delta.sqlite");
    let cold_after_db = ws.path(".acdd/cold_after.sqlite");

    let cold_report = pipeline::build(ws.root(), &cold_db, None).unwrap();
    let cached_report = pipeline::build(ws.root(), &cached_db, None).unwrap();
    assert_eq!(
        cold_report["output_root"], cached_report["output_root"],
        "cold vs warm-cache Merkle parity"
    );

    std::fs::copy(&cold_db, &delta_db).unwrap();
    ws.write("docs/arch.md", doc_src);
    let delta_report = pipeline::delta_with_selection(
        ws.root(),
        &delta_db,
        &[PathBuf::from("docs/arch.md")],
        None,
    )
    .unwrap();
    let cold_after_report = pipeline::build(ws.root(), &cold_after_db, None).unwrap();
    assert_eq!(
        cold_after_report["output_root"], delta_report["output_root"],
        "cold vs delta Merkle parity"
    );

    let conn = reader::open(&delta_db, ws.root()).unwrap();
    acdd_code::store::commitments::verify(&conn).unwrap();
    let inv_count: i64 = conn
        .query_row(
            "SELECT count(*) FROM nodes WHERE kind='invariant' AND name='INV-FENCED-EXAMPLE'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(inv_count, 0);
    let stored_errors: Vec<String> = conn
        .prepare("SELECT message FROM errors WHERE path='docs/arch.md' ORDER BY line, message")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(stored_errors.len(), 3, "{stored_errors:?}");
}

/// Read-surface rows at the production owner paths of `.acdd/lint/rules.yaml`:
/// read/query/guide/CLI-dispatch owners fire; init and index-build writers stay silent.
const READ_SURFACE_ROWS: [(&str, bool); 8] = [
    ("src/cli/dispatch_code.rs", true),
    ("src/engine/guide.rs", true),
    ("crates/acdd-code/src/reader/mod.rs", true),
    ("src/state_bridge/overview.rs", true),
    ("src/state_bridge/mod.rs", true),
    ("crates/acdd-code/src/spectrum/lint/rogue.rs", true),
    ("src/engine/init.rs", false),
    ("crates/acdd-code/src/pipeline/publish.rs", false),
];

/// Workspace with all eight arch primitives across Rust, Python, TypeScript, and docs; indexed.
fn eight_primitive_fixture() -> Workspace {
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        ".acdd/lint/arch.yaml",
        r#"zones:
  core: ["src/core/**"]
  app: ["src/app/**"]
  providers: ["src/providers/**"]
  py_domain: ["py/domain/**"]
  py_infra: ["py/infra/**"]
  ts_domain: ["ts/domain/**"]
  ts_infra: ["ts/infra/**"]
rules:
  - id: INV-ALLOW-APP
    invariant: INV-ALLOW-APP
    severity: error
    kind: allow_only_dependencies
    from: { zones: ["app"] }
    to: { zones: ["core"], external_symbols: ["serde"] }
  - id: INV-NO-APP-CORE-CYCLE
    invariant: INV-NO-APP-CORE-CYCLE
    severity: warn
    kind: forbid_cycles
    zones: ["core", "app"]
  - id: INV-OFF-CFG
    invariant: INV-OFF-CFG
    enabled: false
    kind: forbid_cycles
    zones: ["core"]
"#,
    );

    // Rust files
    ws.write(
        "src/core/mod.rs",
        "pub mod internal;\npub mod leaf;\npub fn core_api() { leaf::leaf_ok(); }\n",
    );
    ws.write(
        "src/core/internal.rs",
        "pub fn hidden_internal() -> i32 { 1 }\n",
    );
    ws.write(
        "src/core/leaf.rs",
        "use rusqlite::Connection;\npub fn leaf_ok() {}\npub fn leaf_bad() { crate::app::entry::app_fn(); let _ = Connection::open_in_memory(); }\n",
    );
    ws.write(
        "src/core/clean_with_test.rs",
        "pub fn clean_prod() -> i32 { 7 }\n#[cfg(test)]\nmod tests {\n    use rusqlite::Connection;\n    #[test]\n    fn test_only_db() { let _ = Connection::open_in_memory(); }\n}\n",
    );
    ws.write(
        "src/core/git_owner.rs",
        "use std::process::Command;\npub fn run_git() { let _ = Command::new(\"git\"); }\n",
    );
    ws.write(
        "src/app/entry.rs",
        "use std::process::Command;\npub fn app_fn() { crate::core::internal::hidden_internal(); crate::core::mod_fn(); crate::providers::impls::prov_helper(); let _ = Command::new(\"git\"); }\n",
    );
    ws.write(
        "src/providers/impls.rs",
        "pub trait DomainTrait { fn id(&self) -> i32; }\npub struct GoodProvider;\nimpl DomainTrait for GoodProvider { fn id(&self) -> i32 { 1 } }\npub struct BadProvider;\npub fn prov_helper() {}\n",
    );

    // Canonical-owner rows: walk owner, path normalization owner, temp-dir owner (tests included).
    ws.write(
        "src/owners/walk.rs",
        "use ignore::WalkBuilder;\npub fn owned_walk() { let _ = WalkBuilder::new(\".\"); }\n",
    );
    ws.write(
        "src/owners/path_policy.rs",
        "pub fn owned_trim(p: &str) -> &str { p.trim_start_matches(\"./\") }\n",
    );
    ws.write(
        "src/owners/fs.rs",
        "pub fn owned_temp() -> std::path::PathBuf { std::env::temp_dir() }\n",
    );
    ws.write(
        "src/owners/harness.rs",
        "use tempfile::TempDir;\npub fn owned_tempfile() -> TempDir { TempDir::new().unwrap() }\n",
    );
    ws.write(
        "src/owners/rogue.rs",
        "use ignore::WalkBuilder;\npub fn rogue_walk() { let _ = WalkBuilder::new(\".\"); }\npub fn rogue_trim(p: &str) -> &str { p.trim_start_matches(\"./\") }\n#[cfg(test)]\nmod tests {\n    use tempfile::TempDir;\n    #[test]\n    fn rogue_temp() { let _ = std::env::temp_dir(); }\n    #[test]\n    fn rogue_tempfile() { let _ = TempDir::new(); }\n}\n",
    );
    for (path, _) in READ_SURFACE_ROWS {
        ws.write(
            path,
            "pub fn export(p: &std::path::Path, o: &mut std::fs::OpenOptions) { let _ = std::fs::write(p, b\"x\"); let _ = std::fs::File::create(p); o.append(true); }\n",
        );
    }

    // Python files
    ws.write(
        "py/domain/service.py",
        "import pandas.DataFrame\nfrom py.infra.repo import load_row\ndef run_service():\n    return load_row()\n",
    );
    ws.write("py/infra/repo.py", "def load_row():\n    return 1\n");
    ws.write(
        "py/providers/all.py",
        "class BaseProvider:\n    pass\nclass GoodPy(BaseProvider):\n    pass\nclass BadPy:\n    pass\n",
    );

    // TypeScript files + package.json so external imports classify as external
    ws.write(
        "package.json",
        "{\"name\":\"fixture\",\"dependencies\":{\"axios\":\"^1.0.0\"}}\n",
    );
    ws.write(
        "ts/domain/handler.ts",
        "import axios from 'axios/core';\nimport { fetchData } from '../infra/client';\nexport function handle() { return fetchData(); }\n",
    );
    ws.write(
        "ts/infra/client.ts",
        "export function fetchData() { return 1; }\n",
    );
    ws.write(
        "ts/providers/all.ts",
        "export interface ProviderContract { run(): void; }\nexport class GoodTs implements ProviderContract { run() {} }\nexport class BadTs {}\n",
    );

    // Documentation files with executable acdd-rule blocks + doc integrity cases
    ws.write(
        "docs/arch.md",
        r#"---
title: Architecture
doc_type: architecture
---
# Rules

- INV-CORE-LEAF: [`leaf_ok`](../src/core/leaf.rs#L2)
- INV-SINGLE-GIT: [`run_git`](../src/core/git_owner.rs#L2)
- INV-BOUNDARY-CORE: [`core_api`](../src/core/mod.rs#L3)
- INV-MUST-IMPL-RS: [`DomainTrait`](../src/providers/impls.rs#L1)
- INV-IMPL-FILTER: [`GoodProvider`](../src/providers/impls.rs)
- INV-MUST-IMPL-PY: [`BaseProvider`](../py/providers/all.py#L1)
- INV-MUST-IMPL-TS: [`ProviderContract`](../ts/providers/all.ts#L1)
- INV-PY-EXT: `py_domain` forbids `pandas` and `py_infra`.
- INV-TS-EXT: `ts_domain` forbids `axios`.
- INV-AST-GIT: forbid `Command::new("git")` outside `git_owner.rs`.
- INV-ORPHAN-UNLINKED: declared without governs link or acdd-rule.

```acdd-rule
- id: INV-CORE-LEAF
  invariant: INV-CORE-LEAF
  severity: error
  kind: forbid_dependency
  from: { zones: ["core"] }
  to: { zones: ["app"], external_symbols: ["rusqlite"] }
- id: INV-SINGLE-GIT
  invariant: INV-SINGLE-GIT
  severity: error
  kind: single_owner
  owner_paths: ["src/core/git_owner.rs"]
  to: { external_symbols: ["std::process::Command"] }
- id: INV-BOUNDARY-CORE
  invariant: INV-BOUNDARY-CORE
  severity: error
  kind: boundary_entry
  to: { zones: ["core"] }
  entrypoints: ["src/core/mod.rs"]
- id: INV-MUST-IMPL-RS
  invariant: INV-MUST-IMPL-RS
  severity: error
  kind: must_implement
  from: { paths: ["src/providers/**"] }
  to: { symbols: ["DomainTrait"] }
- id: INV-MUST-IMPL-PY
  invariant: INV-MUST-IMPL-PY
  severity: error
  kind: must_implement
  from: { paths: ["py/providers/**"] }
  to: { symbols: ["BaseProvider"] }
- id: INV-MUST-IMPL-TS
  invariant: INV-MUST-IMPL-TS
  severity: error
  kind: must_implement
  from: { paths: ["ts/providers/**"] }
  to: { symbols: ["ProviderContract"] }
- id: INV-PY-EXT
  invariant: INV-PY-EXT
  severity: error
  kind: forbid_dependency
  from: { zones: ["py_domain"] }
  to: { zones: ["py_infra"], external_symbols: ["pandas"] }
- id: INV-TS-EXT
  invariant: INV-TS-EXT
  severity: error
  kind: forbid_dependency
  from: { zones: ["ts_domain"] }
  to: { external_symbols: ["axios"] }
- id: INV-AST-GIT
  invariant: INV-AST-GIT
  severity: error
  kind: ast_pattern
  from: { paths: ["src/**"], exclude_paths: ["src/core/git_owner.rs"], languages: ["rust"] }
  ast_pattern: 'Command::new("git")'
- id: INV-WALK-OWNER
  severity: error
  kind: single_owner
  owner_paths: ["src/owners/walk.rs"]
  to: { external_symbols: ["ignore"] }
- id: INV-PATH-NORMALIZE
  severity: error
  kind: ast_pattern
  from: { paths: ["src/**"], exclude_paths: ["src/owners/path_policy.rs"], languages: ["rust"] }
  ast_pattern: '$S.trim_start_matches("./")'
- id: INV-TEMPDIR-OWNER
  severity: error
  kind: ast_pattern
  include_tests: true
  from: { paths: ["src/**"], exclude_paths: ["src/owners/fs.rs"], languages: ["rust"] }
  ast_pattern: 'std::env::temp_dir()'
- id: INV-TEMPFILE-OWNER
  severity: error
  kind: ast_pattern
  include_tests: true
  from: { paths: ["src/**"], exclude_paths: ["src/owners/harness.rs"], languages: ["rust"] }
  ast_pattern: 'tempfile::$A'
- id: INV-DOC-CHECK
  severity: error
  kind: doc_integrity
  from: { paths: ["docs/broken_claim.md"] }
  message: "doc gate"
- id: INV-OFF-DOC
  invariant: INV-OFF-DOC
  enabled: false
  kind: forbid_cycles
  zones: ["core"]
```
"#,
    );
    ws.write(
        "docs/broken_claim.md",
        "# Broken\n- INV-DOC-ORPHAN: strict error via doc_integrity.\nSee [`NoSuchSymbol`](../src/core/leaf.rs).\n",
    );
    ws.write("docs/dup_a.md", "# Dup A\n- INV-DUP: first.\n");
    ws.write("docs/dup_b.md", "# Dup B\n- INV-DUP: second.\n");
    ws.write(
        "docs/milestones/M-1.md",
        "---\ndoc_type: contract\n---\n# Milestone\n- INV-CORE-LEAF: repeated in contract spec.\n- INV-DUP: repeated in contract spec.\n",
    );
    ws.write(
        "docs/archive/old.md",
        "# Archived\n- INV-DUP: archived duplicate ignored.\nSee [`MissingArchived`](../src/core/leaf.rs).\n",
    );

    ws.build();
    ws
}

fn default_lint(conn: &rusqlite::Connection, ws: &Workspace) -> Value {
    // The caller supplies the live lint configuration; nothing is read from persisted metadata.
    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();
    let full_default = crate::LintQuery::new(conn, Some(ws.root()), &page(100, 0, None))
        .arch(&lint)
        .run()
        .unwrap();
    assert_eq!(
        full_default["categories"],
        json!(["arch", "syntax", "docs"])
    );
    full_default
}

fn default_lint_fixture() -> (Workspace, rusqlite::Connection, Value) {
    let ws = eight_primitive_fixture();
    let conn = ws.open();
    let full_default = default_lint(&conn, &ws);
    (ws, conn, full_default)
}

fn rule_fired(items: &[Value], rule_id: &str, path_substr: &str) -> bool {
    items.iter().any(|item| {
        item["rule_id"] == rule_id
            && item["path"]
                .as_str()
                .is_some_and(|p| p.contains(path_substr))
    })
}

#[test]
fn unified_lint_fails_closed_without_workspace_root_and_fires_each_primitive_per_language() {
    let ws = eight_primitive_fixture();
    let conn = ws.open();
    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();

    // 1. Fail-closed when ast_pattern is evaluated with workspace_root: None
    let no_root_err = crate::LintQuery::new(&conn, None, &page(50, 0, None))
        .categories(&[LintCategory::Arch])
        .rule_ids(&["INV-AST-GIT".to_owned()])
        .arch(&lint)
        .run()
        .unwrap_err()
        .to_string();
    assert!(no_root_err.contains("workspace_root"), "{no_root_err}");

    let full_default = default_lint(&conn, &ws);
    let items = full_default["items"].as_array().unwrap();
    let has_rule_at = |rule_id: &str, path_substr: &str| rule_fired(items, rule_id, path_substr);

    // Assert every primitive and language fired where expected (and stayed silent on clean cases)
    assert!(
        has_rule_at("INV-CORE-LEAF", "src/core/leaf.rs"),
        "{items:?}"
    );
    assert!(
        !has_rule_at("INV-CORE-LEAF", "src/core/clean_with_test.rs"),
        "#[cfg(test)] span must be excluded by default: {items:?}"
    );
    assert!(
        has_rule_at("INV-ALLOW-APP", "src/app/entry.rs"),
        "{items:?}"
    );
    assert!(
        has_rule_at("INV-SINGLE-GIT", "src/app/entry.rs"),
        "{items:?}"
    );
    assert!(!has_rule_at("INV-SINGLE-GIT", "src/core/git_owner.rs"));
    assert!(
        has_rule_at("INV-BOUNDARY-CORE", "src/app/entry.rs"),
        "{items:?}"
    );
    assert!(
        has_rule_at("INV-MUST-IMPL-RS", "src/providers/impls.rs"),
        "{items:?}"
    );
    assert!(
        has_rule_at("INV-MUST-IMPL-PY", "py/providers/all.py"),
        "{items:?}"
    );
    assert!(
        has_rule_at("INV-MUST-IMPL-TS", "ts/providers/all.ts"),
        "{items:?}"
    );
    assert!(
        has_rule_at("INV-PY-EXT", "py/domain/service.py"),
        "{items:?}"
    );
    assert!(
        has_rule_at("INV-TS-EXT", "ts/domain/handler.ts"),
        "{items:?}"
    );
    assert!(has_rule_at("INV-AST-GIT", "src/app/entry.rs"), "{items:?}");
    assert!(!has_rule_at("INV-AST-GIT", "src/core/git_owner.rs"));
    // Arch violations carry a recorded rule_source { path, line } unless the rule is lint configuration.
    for item in items.iter().filter(|it| it["category"] == "arch") {
        let src = &item["rule_source"];
        let recorded =
            src["path"].as_str().is_some_and(|p| p != "acdd.yaml") && src["line"].is_u64();
        assert!(src.is_null() || recorded, "{item}");
    }
}

#[test]
fn unified_lint_read_surface_and_canonical_owner_rules_fire_only_outside_owners() {
    let workspace_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("workspace root");
    let repo_arch = acdd_code::scanner::load_workspace(workspace_root, None)
        .unwrap()
        .1;
    let (ws, conn, full_default) = default_lint_fixture();
    let items = full_default["items"].as_array().unwrap();
    let has_rule_at = |rule_id: &str, path_substr: &str| rule_fired(items, rule_id, path_substr);
    let read_rule_ids: Vec<String> = repo_arch
        .rules
        .iter()
        .map(|rule| rule.id.clone())
        .filter(|id| id.starts_with("ARCH-READ-SURFACE-"))
        .collect();
    let read_lint = crate::LintQuery::new(&conn, Some(ws.root()), &page(100, 0, None))
        .categories(&[LintCategory::Arch])
        .rule_ids(&read_rule_ids)
        .arch(&repo_arch)
        .run()
        .unwrap();
    let read_items = read_lint["items"].as_array().unwrap();
    for (path, owned) in READ_SURFACE_ROWS {
        let fired = read_items
            .iter()
            .any(|it| it["rule_id"] == "ARCH-READ-SURFACE-NO-WRITE" && it["path"] == path);
        assert_eq!(fired, owned, "{path}: {read_items:?}");
    }
    for (rule_id, owner) in [
        ("INV-WALK-OWNER", "src/owners/walk.rs"),
        ("INV-PATH-NORMALIZE", "src/owners/path_policy.rs"),
        ("INV-TEMPDIR-OWNER", "src/owners/fs.rs"),
        ("INV-TEMPFILE-OWNER", "src/owners/harness.rs"),
    ] {
        assert!(
            has_rule_at(rule_id, "src/owners/rogue.rs"),
            "{rule_id}: {items:?}"
        );
        assert!(!has_rule_at(rule_id, owner), "{rule_id}: {items:?}");
    }
}

#[test]
fn unified_lint_doc_integrity_duplicate_orphan_and_governs_invariants() {
    let (_ws, conn, full_default) = default_lint_fixture();
    let items = full_default["items"].as_array().unwrap();
    let has_rule_at = |rule_id: &str, path_substr: &str| rule_fired(items, rule_id, path_substr);
    assert!(
        has_rule_at("INV-DOC-CHECK", "docs/broken_claim.md"),
        "{items:?}"
    );
    assert!(
        items.iter().any(|it| {
            it["rule_id"] == "INV-DOC-CHECK"
                && it["message"]
                    .as_str()
                    .is_some_and(|m| m.starts_with("doc gate: ") && m.contains("NoSuchSymbol"))
        }),
        "doc_integrity custom message must retain diagnostic details: {items:?}"
    );
    assert!(
        has_rule_at("docs.duplicate_invariant", "docs/dup_a.md"),
        "{items:?}"
    );
    assert!(
        has_rule_at("docs.duplicate_invariant", "docs/dup_b.md"),
        "{items:?}"
    );
    assert!(!has_rule_at(
        "docs.duplicate_invariant",
        "docs/milestones/M-1.md"
    ));
    assert!(!has_rule_at(
        "docs.duplicate_invariant",
        "docs/archive/old.md"
    ));
    assert!(
        has_rule_at("docs.orphan_invariant", "docs/arch.md"),
        "{items:?}"
    );
    // INV-CORE-LEAF is backed by an acdd-rule -> NOT flagged as orphan.
    assert!(!items.iter().any(|it| {
        it["rule_id"] == "docs.orphan_invariant" && it["invariant"] == "INV-CORE-LEAF"
    }));
    // INV-IMPL-FILTER links [GoodProvider](src/providers/impls.rs) without line range; impl exclusion resolves uniquely to struct GoodProvider.
    assert!(
        !items.iter().any(|it| {
            (it["invariant"].as_str() == Some("INV-IMPL-FILTER")
                || it["symbol"]
                    .as_str()
                    .is_some_and(|s| s.contains("GoodProvider")))
                && matches!(
                    it["rule_id"].as_str(),
                    Some(
                        "docs.orphan_invariant"
                            | "docs.ambiguous_symbol_link"
                            | "docs.broken_symbol_link"
                    )
                )
        }),
        "INV-IMPL-FILTER should resolve cleanly without impl ambiguity: {items:?}"
    );
    // GoodProvider has no test reaching it in this fixture, so docs.invariant_without_test_reach fires.
    assert!(
        items.iter().any(|it| {
            it["rule_id"] == "docs.invariant_without_test_reach"
                && it["invariant"] == "INV-IMPL-FILTER"
        }),
        "expected docs.invariant_without_test_reach for untested INV-IMPL-FILTER: {items:?}"
    );
    let governs_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM edges e JOIN coverage_evidence v ON v.evidence_id = e.evidence_id WHERE e.kind = 'governs' AND v.evidence = 'GoodProvider'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        governs_count, 1,
        "expected unique governs edge for GoodProvider"
    );
}

#[test]
fn enforced_invariant_ids_include_config_and_doc_rules_and_skip_disabled() {
    let ws = eight_primitive_fixture();
    let conn = ws.open();
    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();

    // 3. enforced_invariant_ids returns both config and doc rule invariants
    let enforced = enforced_invariant_ids(&conn, &lint).unwrap();
    for expected in [
        "INV-ALLOW-APP",
        "INV-CORE-LEAF",
        "INV-AST-GIT",
        "INV-PY-EXT",
        "INV-TS-EXT",
    ] {
        assert!(
            enforced.contains(expected),
            "missing {expected} in {enforced:?}"
        );
    }
    // Disabled config and block rules enforce nothing (same rule set as live lint).
    for disabled in ["INV-OFF-CFG", "INV-OFF-DOC"] {
        assert!(!enforced.contains(disabled), "{disabled}: {enforced:?}");
    }
}

#[test]
fn unified_lint_scope_category_and_rule_filters_keep_doc_integrity_and_fail_closed_paths() {
    let ws = eight_primitive_fixture();
    let conn = ws.open();
    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();

    // 4. Scope filtering, category non-leak, --rule doc_integrity filtering, [linked] validation & pagination
    let scoped = crate::LintQuery::new(&conn, Some(ws.root()), &page(2, 0, None))
        .target(Some("py/"))
        .categories(&[LintCategory::Arch])
        .min_severity(LintSeverity::Error)
        .arch(&lint)
        .run()
        .unwrap();
    assert!(scoped["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|it| { it["path"].as_str().unwrap().starts_with("py/") && it["category"] == "arch" }));
    assert!(
        scoped["summary"]["by_category"].get("docs").is_none(),
        "categories=[Arch] must not leak docs summary key: {scoped}"
    );
    assert_eq!(scoped["summary"]["warnings"], 0);

    // Filtered doc_integrity must still know all loaded acdd-rule invariants (no false orphan_invariant).
    let doc_rule_only = crate::LintQuery::new(&conn, Some(ws.root()), &page(50, 0, None))
        .target(Some("docs/"))
        .categories(&[LintCategory::Arch])
        .rule_ids(&["INV-DOC-CHECK".to_owned()])
        .arch(&lint)
        .run()
        .unwrap();
    let doc_rule_items = doc_rule_only["items"].as_array().unwrap();
    assert!(
        !doc_rule_items.iter().any(|it| {
            it["message"]
                .as_str()
                .is_some_and(|m| m.contains("INV-CORE-LEAF") || m.contains("INV-AST-GIT"))
        }),
        "filtered doc_integrity must not false-positive enforced invariants as orphans: {doc_rule_only}"
    );
    assert!(doc_rule_only["summary"]["by_category"]
        .get("docs")
        .is_none());

    // [linked]/... paths are non-glob targets and enforce PATH_NOT_INDEXED fail-closed.
    let linked_missing = crate::LintQuery::new(&conn, Some(ws.root()), &page(10, 0, None))
        .target(Some("[repo]/missing.rs"))
        .run()
        .unwrap_err()
        .to_string();
    assert!(
        linked_missing.contains("PATH_NOT_INDEXED"),
        "{linked_missing}"
    );
    let missing_err = crate::LintQuery::new(&conn, Some(ws.root()), &page(10, 0, None))
        .target(Some("does/not/exist.rs"))
        .run()
        .unwrap_err()
        .to_string();
    assert!(missing_err.contains("PATH_NOT_INDEXED"), "{missing_err}");
}

#[test]
fn must_implement_enforces_to_zones_even_when_symbols_match_in_another_zone() {
    let ws = eight_primitive_fixture();
    let conn = ws.open();
    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();

    // must_implement must still enforce `to.zones` even when `to.symbols` matches in another zone.
    let mut strict_zone_arch = lint.clone();
    strict_zone_arch
        .rules
        .push(acdd_code::lint_contract::ArchRuleSpec {
            id: "INV-MUST-IMPL-ZONE".to_owned(),
            common: acdd_code::lint_contract::CommonSettings {
                invariant: Some("INV-MUST-IMPL-ZONE".to_owned()),
                severity: Some(LintSeverity::Error),
                ..Default::default()
            },
            kind: acdd_code::lint_contract::ArchRuleKind::MustImplement,
            from: Some(acdd_code::lint_contract::ZoneSelector {
                paths: vec!["src/providers/**".to_owned()],
                ..Default::default()
            }),
            to: Some(acdd_code::lint_contract::ZoneSelector {
                zones: vec!["core".to_owned()],
                symbols: vec!["DomainTrait".to_owned()],
                ..Default::default()
            }),
            owner_paths: Vec::new(),
            entrypoints: Vec::new(),
            edge_kinds: Vec::new(),
            confidences: Vec::new(),
            in_loop: None,
            consistent_param_types: false,
            forbid_external_symbols: Vec::new(),
            ast_pattern: None,
            zones: Vec::new(),
            depth: None,
            include_tests: false,
            message: None,
            fix: None,
            examples: None,
        });
    let zone_res = crate::LintQuery::new(&conn, Some(ws.root()), &page(50, 0, None))
        .target(Some("src/providers/impls.rs"))
        .categories(&[LintCategory::Arch])
        .rule_ids(&["INV-MUST-IMPL-ZONE".to_owned()])
        .arch(&strict_zone_arch)
        .run()
        .unwrap();
    assert!(
        zone_res["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|it| it["symbol"]
                .as_str()
                .is_some_and(|s| s.ends_with("GoodProvider"))),
        "to.zones must not be bypassed by to.symbols match: {zone_res}"
    );
}

#[test]
fn unified_lint_paginates_all_categories_with_stable_generation() {
    let ws = eight_primitive_fixture();
    let conn = ws.open();
    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();

    let p1 = crate::LintQuery::new(&conn, Some(ws.root()), &page(2, 0, None))
        .categories(LintCategory::ALL)
        .arch(&lint)
        .run()
        .unwrap();
    assert_eq!(p1["has_more"], true);
    let p2 = crate::LintQuery::new(
        &conn,
        Some(ws.root()),
        &page(2, 2, p1["generation"].as_str()),
    )
    .categories(LintCategory::ALL)
    .arch(&lint)
    .run()
    .unwrap();
    assert_ne!(p1["items"], p2["items"]);
}

#[test]
fn delegated_hygiene_syntax_and_cycles_match_unified_lint() {
    let ws = Workspace::new();
    ws.write(
        "src/lib.rs",
        r#"pub mod a;
pub mod b;
pub fn dup_alpha() -> i32 {
    let x = 1;
    let y = 2;
    let z = 3;
    let w = 4;
    x + y + z + w
}
pub fn dup_beta() -> i32 {
    let x = 1;
    let y = 2;
    let z = 3;
    let w = 4;
    x + y + z + w
}
fn dead_helper() -> i32 {
    crate::missing::ghost_call();
    99
}
"#,
    );
    ws.write("src/a.rs", "use crate::b;\npub fn fa() { b::fb(); }\n");
    ws.write("src/b.rs", "use crate::a;\npub fn fb() { a::fa(); }\n");
    ws.write("src/broken.rs", "pub fn broken_syntax( {\n");
    ws.write(
        "docs/notes.md",
        "# Notes\nSee [`lib.rs`](../src/lib.rs), [`notes.md`](notes.md), and [`MissingSym`](../src/lib.rs#L1-L2).\n",
    );

    ws.build();
    let conn = ws.open();
    let opts = page(50, 0, None);

    let all = crate::LintQuery::new(&conn, Some(ws.root()), &opts)
        .categories(LintCategory::ALL)
        .run()
        .unwrap();
    let items: &[Value] = all["items"].as_array().unwrap();
    assert!(items
        .iter()
        .any(|v| v["category"] == "syntax" && v["path"] == "src/broken.rs"));
    assert!(items
        .iter()
        .any(|v| v["category"] == "duplicates" && v["severity"] == "warn"));
    assert!(items
        .iter()
        .any(|v| v["category"] == "dead_tails" && v["rule_id"] == "dead_tails.unreachable"));
    assert!(items.iter().any(|v| v["category"] == "dead_tails"
        && v["rule_id"] == "dead_tails.dangling_call"
        && v["severity"] == "error"));
    assert!(items
        .iter()
        .any(|v| v["category"] == "cycles" && v["severity"] == "warn"));
    assert!(items
        .iter()
        .any(|v| v["category"] == "docs" && v["rule_id"] == "docs.broken_symbol_claim"));

    // Backward-compatible delegated entrypoints remain consistent.
    let syn = syntax_paged(&conn, "", &opts).unwrap();
    assert_eq!(syn["diagnostics"]["total"], 1);
    let dups = duplicates_paged(&conn, None, None, None, Some(5), &opts).unwrap();
    assert!(dups["total"].as_u64().unwrap() >= 1);
    let dt = query_with_path_options(
        &conn,
        "dead_tails",
        None,
        None,
        &GraphQueryOptions {
            lint: None,
            depth: 1,
            direction: ImpactDirection::Inbound,
            coverage: Default::default(),
            page: &opts,
        },
    )
    .unwrap();
    assert!(dt["summary"]["dead_tails_count"].as_u64().unwrap() >= 1);
    assert!(dt["summary"]["dangling_calls_count"].as_u64().unwrap() >= 1);
    let analyzed_doc =
        crate::common::analyze_summary(&conn, "docs/notes.md", Some(false), &opts).unwrap();
    assert_eq!(analyzed_doc["doc_diagnostics"]["total"], 1);
    let analyzed_ws = crate::common::analyze_summary(&conn, "", Some(true), &opts).unwrap();
    assert!(analyzed_ws["cycles"]["total"].as_u64().unwrap() >= 1);
}

#[cfg(feature = "lang-rust")]
#[test]
fn ast_clone_coalescing_and_import_cycle_separation_contract_matrix() {
    let ws = Workspace::new();
    // 1. Closing-brace blocks and wrapped single-statement calls must produce 0 duplicates.
    // 2. 8-statement shared block across distinct functions must coalesce into 1 maximal span.
    // 3. 1-node self-recursion and 2-node call-only recursion must produce 0 cycles.scc warnings,
    //    while 2-node module import SCC emits 1 cycles.scc warning.
    ws.write(
        "src/lib.rs",
        r#"pub mod imp_a;
pub mod imp_b;

pub fn braces_alpha() {
    if true {
        if true {
            if true {
                if true {
                    let _ = 1;
                }
            }
        }
    }
}

pub fn braces_beta() {
    if false {
        if false {
            if false {
                if false {
                    let _ = 2;
                }
            }
        }
    }
}

pub fn wrapped_alpha(a: i32, b: i32, c: i32, d: i32) -> i32 {
    helper_sum(
        a, // first
        b, // second
        c, // third
        d, // fourth
    )
}

pub fn wrapped_beta(a: i32, b: i32, c: i32, d: i32) -> i32 {
    helper_sum(
        a,
        b,
        c,
        d,
    )
}

fn helper_sum(a: i32, b: i32, c: i32, d: i32) -> i32 { a + b + c + d }

pub fn clone_host_one(v: i32) -> i32 {
    let preamble = v + 100;
    let s1 = preamble + 1;
    let s2 = s1 + 2;
    let s3 = s2 + 3;
    let s4 = s3 + 4;
    let s5 = s4 + 5;
    let s6 = s5 + 6;
    let s7 = s6 + 7;
    let s8 = s7 + 8;
    s8 + 11
}

pub fn clone_host_two(v: i32) -> i32 {
    let other_preamble = v + 200;
    let s1 = preamble + 1;
    let s2 = s1 + 2;
    let s3 = s2 + 3;
    let s4 = s3 + 4;
    let s5 = s4 + 5;
    let s6 = s5 + 6;
    let s7 = s6 + 7;
    let s8 = s7 + 8;
    s8 + 22
}

pub fn self_recursive(n: u32) -> u32 {
    if n == 0 { 0 } else { self_recursive(n - 1) }
}

pub fn mutual_ping(n: u32) -> u32 {
    if n == 0 { 0 } else { mutual_pong(n - 1) }
}

pub fn mutual_pong(n: u32) -> u32 {
    if n == 0 { 0 } else { mutual_ping(n - 1) }
}
"#,
    );
    ws.write(
        "src/imp_a.rs",
        "use crate::imp_b;\npub fn fa() { imp_b::fb(); }\n",
    );
    ws.write(
        "src/imp_b.rs",
        "use crate::imp_a;\npub fn fb() { imp_a::fa(); }\n",
    );

    ws.build();
    let conn = ws.open();
    let opts = page(100, 0, None);

    let dup_res = duplicates_paged(&conn, None, None, None, Some(5), &opts).unwrap();
    let dup_items = dup_res["items"].as_array().unwrap();
    assert_eq!(
        dup_items.len(),
        1,
        "closing braces & wrapped single-stmt calls must produce 0 duplicates, and 8-stmt clone must coalesce into 1 group: {dup_res}"
    );
    assert_eq!(dup_items[0]["match_type"], "similar");
    assert_eq!(dup_items[0]["line_count"], 12);

    let lint_res = crate::LintQuery::new(&conn, Some(ws.root()), &opts)
        .categories(&[LintCategory::Duplicates, LintCategory::Cycles])
        .run()
        .unwrap();
    let items = lint_res["items"].as_array().unwrap();
    let cycle_items: Vec<&Value> = items.iter().filter(|v| v["category"] == "cycles").collect();
    assert_eq!(
        cycle_items.len(),
        1,
        "only the multi-node module import SCC should emit cycles.scc, never self/mutual call recursion: {cycle_items:?}"
    );
    assert_eq!(cycle_items[0]["rule_id"], "cycles.scc");
    assert!(
        cycle_items[0]["symbol"]
            .as_str()
            .is_some_and(|s| s.starts_with("module:src/imp_")),
        "{cycle_items:?}"
    );

    // 4. File-level `forbid_cycles` with `edge_kinds: [imports]` enforces `error` severity on
    //    same-directory import SCCs while allowing ordinary self/mutual call recursion.
    let arch_cfg: acdd_code::lint_contract::ArchitectureConfig = serde_yaml::from_str(
        r#"
rules:
  - id: ARCH-ACYCLIC-SAME-DIR-IMPORTS
    severity: error
    kind: forbid_cycles
    from:
      paths: ["src/**"]
    edge_kinds: [imports]
"#,
    )
    .unwrap();
    let arch_res = crate::LintQuery::new(&conn, Some(ws.root()), &opts)
        .categories(&[LintCategory::Arch])
        .min_severity(LintSeverity::Error)
        .arch(&arch_cfg)
        .run()
        .unwrap();
    let arch_items = arch_res["items"].as_array().unwrap();
    assert_eq!(
        arch_items.len(),
        1,
        "same-directory module import SCC must fail forbid_cycles error check without rejecting call recursion: {arch_items:?}"
    );
    assert_eq!(arch_items[0]["rule_id"], "ARCH-ACYCLIC-SAME-DIR-IMPORTS");
    assert_eq!(arch_items[0]["severity"], "error");
    assert!(
        arch_items[0]["message"]
            .as_str()
            .is_some_and(|m| m.contains("src/imp_a.rs") && m.contains("src/imp_b.rs")),
        "{arch_items:?}"
    );
}

#[cfg(feature = "lang-rust")]
#[test]
fn structural_complexity_homonym_unused_zone_and_enforced_invariant_contract_matrix() {
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        ".acdd/lint/arch.yaml",
        r#"settings:
  syntax.fact_budget_exceeded:
    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY
  syntax.intra_crate_type_homonym:
    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY
zones:
  used_zone: ["src/clean/**"]
  unused_zone: ["src/unused/**"]
rules:
  - id: INV-USED-ONLY
    invariant: INV-USED-ONLY
    severity: error
    kind: forbid_dependency
    from: { zones: ["used_zone"] }
    to: { external_symbols: ["rusqlite"] }
"#,
    );
    ws.write(
        "src/clean/router.rs",
        r#"pub enum Code { A, B, C, D, E, F }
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
"#,
    );
    ws.write(
        "src/complex.rs",
        r#"pub fn deep_branching(items: &[i32]) -> i32 {
    let mut total = 0;
    for item in items {
        if *item > 0 {
            if *item % 2 == 0 {
                total += *item;
            }
        }
    }
    total
}
fn c1() {}
fn c2() {}
fn c3() {}
fn c4() {}
pub fn high_fanout_fn() {
    c1();
    c2();
    c3();
    c4();
}
pub fn overflow_budget_fn() {}
"#,
    );
    ws.write("src/hom_a.rs", "pub struct SharedType { pub a: i32 }\n");
    ws.write("src/hom_b.rs", "pub struct SharedType { pub b: i32 }\n");
    ws.write(
        "docs/arch.md",
        r#"---
title: Structural Bounds
doc_type: architecture
---
# Complexity
- INV-BOUNDED-STRUCTURAL-COMPLEXITY: Bounded complexity enforced via architecture.complexity.
- INV-USED-ONLY: Used zone rule.
"#,
    );

    ws.build();
    let conn = ws.open();

    // Verify syntax.fact_budget_exceeded via an in-memory SQLite fixture (< 1 ms, no sealed DB mutation).
    let mem_conn = rusqlite::Connection::open_in_memory().unwrap();
    mem_conn
        .execute_batch(&format!(
            "{}INSERT INTO metadata(key,value) VALUES ('output_root','mem-gen');
             INSERT INTO path_dictionary(path_id,path) VALUES (1,'src/complex.rs');
             INSERT INTO files(path,status,digest,size,language,is_test,generated,path_hash)
             VALUES ('src/complex.rs','ok','d',1,'rust',0,0,1);
             INSERT INTO nodes(node_id,id,kind,name,qualname,path_id,line,end_line,is_test,language,generated,details,node_hash,owner_path_id)
             VALUES (1,'rs:src/complex.rs:1:overflow_budget_fn','function','overflow_budget_fn','overflow_budget_fn',1,1,2,0,'rust',0,'{{\"fact_limit_exceeded\":true}}',100,1);",
            acdd_code::store::schema::SCHEMA_DDL
        ))
        .unwrap();
    let mem_cfg = acdd_code::lint_contract::lint_file::architecture_from_lint_yaml(&[(
        "t.yaml",
        "settings:\n  syntax.fact_budget_exceeded:\n    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY\n",
    )])
    .unwrap();
    let mem_lint = crate::LintQuery::new(&mem_conn, None, &page(20, 0, None))
        .categories(&[LintCategory::Syntax])
        .arch(&mem_cfg)
        .run()
        .unwrap();
    let mem_items = mem_lint["items"].as_array().unwrap();
    assert!(
        mem_items.iter().any(|v| {
            v["rule_id"] == "syntax.fact_budget_exceeded"
                && v["symbol"] == "overflow_budget_fn"
                && v["invariant"] == "INV-BOUNDED-STRUCTURAL-COMPLEXITY"
        }),
        "expected syntax.fact_budget_exceeded on overflow_budget_fn: {mem_lint}"
    );

    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();
    let enforced = enforced_invariant_ids(&conn, &lint).unwrap();
    assert!(
        enforced.contains("INV-BOUNDED-STRUCTURAL-COMPLEXITY"),
        "enforced_invariant_ids must include architecture.complexity.invariant: {enforced:?}"
    );
    assert!(enforced.contains("INV-USED-ONLY"));

    let opts = page(100, 0, None);
    let full = crate::LintQuery::new(&conn, Some(ws.root()), &opts)
        .run()
        .unwrap();
    let items = full["items"].as_array().unwrap();
    let has = |rule_id: &str, sym_substr: &str| {
        items.iter().any(|v| {
            v["rule_id"] == rule_id
                && (sym_substr.is_empty()
                    || v["symbol"].as_str().is_some_and(|s| s.contains(sym_substr)))
        })
    };

    let deep_details: Value = conn
        .query_row(
            "SELECT details FROM nodes WHERE name = 'deep_branching'",
            [],
            |r| r.get::<_, String>(0),
        )
        .map(|raw| serde_json::from_str(&raw).unwrap())
        .unwrap();
    assert!(
        deep_details["cognitive_complexity"].as_u64().unwrap_or(0) > 4,
        "deep_branching must record cognitive_complexity in node.details: {deep_details}"
    );
    assert!(
        deep_details["max_nesting_depth"].as_u64().unwrap_or(0) > 2,
        "deep_branching must record max_nesting_depth in node.details: {deep_details}"
    );
    let router_details: Value = conn
        .query_row(
            "SELECT details FROM nodes WHERE name = 'flat_router'",
            [],
            |r| r.get::<_, String>(0),
        )
        .map(|raw| serde_json::from_str(&raw).unwrap())
        .unwrap();
    assert!(
        router_details["cognitive_complexity"].as_u64().unwrap_or(0) <= 4,
        "flat_router must not inflate cognitive_complexity in node.details: {router_details}"
    );
    assert!(
        router_details["max_nesting_depth"].as_u64().unwrap_or(0) <= 2,
        "flat_router must not inflate max_nesting_depth in node.details: {router_details}"
    );
    assert!(!has("syntax.cognitive_complexity", ""), "{items:?}");
    assert!(!has("syntax.max_nesting_depth", ""), "{items:?}");
    assert!(!has("syntax.high_fanout", ""), "{items:?}");
    assert!(
        has("syntax.intra_crate_type_homonym", "SharedType"),
        "{items:?}"
    );

    let matching: Vec<&Value> = items
        .iter()
        .filter(|v| v["rule_id"] == "syntax.intra_crate_type_homonym")
        .collect();
    assert!(
        !matching.is_empty(),
        "missing syntax.intra_crate_type_homonym"
    );
    assert!(
        matching
            .iter()
            .all(|v| v["invariant"] == "INV-BOUNDED-STRUCTURAL-COMPLEXITY"),
        "syntax.intra_crate_type_homonym must bind invariant: {matching:?}"
    );

    assert!(
        items.iter().any(|v| {
            v["rule_id"] == "docs.unused_arch_zone"
                && v["severity"] == "warn"
                && v["target"] == "unused_zone"
        }),
        "expected docs.unused_arch_zone for unused_zone: {items:?}"
    );
    assert!(
        !items
            .iter()
            .any(|v| v["rule_id"] == "docs.unused_arch_zone" && v["target"] == "used_zone"),
        "used_zone must not emit docs.unused_arch_zone: {items:?}"
    );
    assert!(
        !items.iter().any(|v| {
            v["rule_id"] == "docs.orphan_invariant"
                && v["invariant"] == "INV-BOUNDED-STRUCTURAL-COMPLEXITY"
        }),
        "INV-BOUNDED-STRUCTURAL-COMPLEXITY must not be flagged as orphan: {items:?}"
    );
}

#[test]
fn must_implement_external_symbols_cannot_bypass_target_languages_or_decorators() {
    let ws = eight_primitive_fixture();
    let conn = ws.open();
    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();
    // Each row narrows `to` so the external-symbol match must not satisfy the rule.
    let rows = [
        acdd_code::lint_contract::ZoneSelector {
            external_symbols: vec!["DomainTrait".to_owned()],
            languages: vec!["python".to_owned()],
            ..Default::default()
        },
        acdd_code::lint_contract::ZoneSelector {
            external_symbols: vec!["DomainTrait".to_owned()],
            decorators: vec!["never_applied".to_owned()],
            ..Default::default()
        },
    ];
    for (i, to) in rows.into_iter().enumerate() {
        let id = format!("INV-MUST-IMPL-EXT-{i}");
        let mut arch = lint.clone();
        arch.rules.push(acdd_code::lint_contract::ArchRuleSpec {
            id: id.clone(),
            common: acdd_code::lint_contract::CommonSettings {
                invariant: Some(id.clone()),
                severity: Some(LintSeverity::Error),
                ..Default::default()
            },
            kind: acdd_code::lint_contract::ArchRuleKind::MustImplement,
            from: Some(acdd_code::lint_contract::ZoneSelector {
                paths: vec!["src/providers/**".to_owned()],
                ..Default::default()
            }),
            to: Some(to),
            owner_paths: Vec::new(),
            entrypoints: Vec::new(),
            edge_kinds: Vec::new(),
            confidences: Vec::new(),
            in_loop: None,
            consistent_param_types: false,
            forbid_external_symbols: Vec::new(),
            ast_pattern: None,
            zones: Vec::new(),
            depth: None,
            include_tests: false,
            message: None,
            fix: None,
            examples: None,
        });
        let res = crate::LintQuery::new(&conn, Some(ws.root()), &page(50, 0, None))
            .target(Some("src/providers/impls.rs"))
            .categories(&[LintCategory::Arch])
            .rule_ids(&[id])
            .arch(&arch)
            .run()
            .unwrap();
        assert!(
            res["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|it| it["symbol"]
                    .as_str()
                    .is_some_and(|s| s.ends_with("GoodProvider"))),
            "row {i}: external_symbols must not bypass languages/decorators: {res}"
        );
    }
}

#[test]
fn external_symbols_prefix_matching_matrix() {
    for (symbol, prefix, expected) in [
        ("@scope/pkg/subpath", "@scope/pkg", true),
        ("@scope/pkg/subpath", "@scope/pkg/subpath", true),
        ("@scope/pkg-extra/sub", "@scope/pkg", false),
        ("node:fs/promises", "node:fs", true),
        ("node:fs/promises", "node", true),
        ("Acme\\Http\\Client", "Acme\\Http", true),
        ("\\Acme\\Http\\Client", "Acme", true),
        ("Acme\\HttpClient", "Acme\\Http", false),
        ("sys/types.h", "sys/types.h", true),
        ("sys/types.h", "sys", true),
        ("sys_extra/types.h", "sys", false),
        ("std::fs::File", "std::fs", true),
    ] {
        assert_eq!(
            acdd_code::lint_contract::external_symbol_matches_prefix(symbol, prefix),
            expected,
            "symbol={symbol:?} prefix={prefix:?}"
        );
    }
}

#[test]
fn swallowed_error_callback_anchor_and_suppression_matrix() {
    let ws = Workspace::new();
    ws.write(
        "app/chain.ts",
        concat!(
            "export function c(p: Promise<void>, ok: () => void, s: { error: (e: unknown) => void }): void {\n",
            "  p.then(ok)\n    // allow-discard\n    .catch(() => {});\n",
            "  p.then(ok)\n    // allow-discard: expected abort\n    .catch(() => {});\n",
            "  p.catch(() => {}); // allow-discard: trailing reason\n",
            "  p.then(ok)\n    .catch(console.error);\n",
            "  p.catch((e) => { s.error(e); });\n  p.catch(() => undefined);\n",
            "  p.catch(() => void 0);\n  p.then(ok, () => {});\n",
            "  try { ok(); } catch { ; }\n  p.catch(() => { return; });\n  p.catch(() => []);\n}\n",
        ),
    );
    ws.write(
        "app/chain.js",
        "export function f(p) {\n  p.catch(() => {});\n}\n",
    );
    ws.build();
    let conn = ws.open();
    let res = crate::LintQuery::new(&conn, Some(ws.root()), &page(50, 0, None))
        .categories(&[LintCategory::Syntax])
        .rule_ids(&["syntax.swallowed_error".to_owned()])
        .run()
        .unwrap();
    let mut got: Vec<(&str, u64)> = res["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["path"].as_str().unwrap(), v["line"].as_u64().unwrap()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("app/chain.js", 2),
            ("app/chain.ts", 4),
            ("app/chain.ts", 10),
            ("app/chain.ts", 12),
            ("app/chain.ts", 13),
            ("app/chain.ts", 14),
            ("app/chain.ts", 15),
            ("app/chain.ts", 16),
        ],
        "unexpected swallowed_error sites: {res}"
    );
}

#[test]
fn assertion_callee_shapes_and_weakened_baseline_symmetry_matrix() {
    let py = "from app.prod import assert_valid\ndef _assert_ok(): pass\ndef _verify_mock(m): m.assert_called_once_with(1)\ndef make_order(): return 1\ndef test_ok(m):\n    m.assert_called_with(make_order())\n    _verify_mock(m)\ndef test_prod():\n    assert_valid(1)\n    assert_valid(2)\ndef test_empty(): _assert_ok()\n";
    let ts = "import { test } from \"node:test\";\ntest(\"fluent\", () => { expect(1).toBeVisible(); expect(1).not.toBeVisible(); });\ntest(\"bare\", () => { expect(1); });\ntest(\"presence\", () => { expect(1).toBeTruthy(); });\n";
    let ts_base =
        "import { test } from \"node:test\";\ntest(\"f\", () => { expect(1).toBeVisible(); });\n";
    let ws = Workspace::with_files(&[
        ("app/prod.py", "def assert_valid(x):\n    return x\n"),
        ("tests/test_shapes.py", py),
        ("tests/shapes.test.ts", ts),
        (
            "tests/test_move.py",
            "def test_old(m):\n    assert 1 == 1\n    m.assert_called_once_with(1)\n",
        ),
        (
            "tests/test_cand_only.py",
            "def test_gone(m):\n    m.assert_called_once_with(1)\n",
        ),
        ("tests/fluent.test.ts", ts_base),
    ]);
    ws.seed_git().unwrap();
    ws.write(
        "tests/test_move.py",
        "\n\ndef test_renamed(m):\n    assert 1 == 1\n    m.assert_called_once_with(1)\n",
    );
    ws.write("tests/test_cand_only.py", "# removed\n");
    ws.write(
        "tests/fluent.test.ts",
        "import { test } from \"node:test\";\ntest(\"f\", () => {});\n",
    );
    ws.build();
    let conn = ws.open();
    let run_rule = |rule: &str, diff: Option<&acdd_code::spectrum::lint::LintDiffContext>| {
        let mut items: Vec<(String, String)> =
            crate::LintQuery::new(&conn, Some(ws.root()), &page(50, 0, None))
                .categories(&[LintCategory::Syntax])
                .rule_ids(&[rule.to_owned()])
                .run_with_diff(diff)
                .unwrap()["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| {
                    (
                        v["path"].as_str().unwrap().into(),
                        v["symbol"].as_str().unwrap().into(),
                    )
                })
                .collect();
        items.sort();
        items
    };
    let pair = |p: &str, s: &str| (p.to_owned(), s.to_owned());
    let expected = vec![
        pair("tests/fluent.test.ts", "tests.fluent.test.anonymous@2:11"),
        pair("tests/shapes.test.ts", "tests.shapes.test.anonymous@3:14"),
        pair("tests/shapes.test.ts", "tests.shapes.test.anonymous@4:18"),
        pair("tests/test_shapes.py", "tests.test_shapes.test_empty"),
        pair("tests/test_shapes.py", "tests.test_shapes.test_prod"),
    ];
    assert_eq!(run_rule("syntax.test_strength", None), expected);
    let dp = [
        "tests/test_move.py",
        "tests/test_cand_only.py",
        "tests/fluent.test.ts",
    ]
    .map(str::to_owned);
    let diff = acdd_code::spectrum::lint::LintDiffContext {
        diff_paths: &dp,
        baseline_ref: Some("HEAD"),
        ..Default::default()
    };
    let weakened = run_rule("syntax.weakened_assertion", Some(&diff));
    assert_eq!(weakened.len(), 1, "got {weakened:?}");
    assert_eq!(weakened[0].0, "tests/fluent.test.ts");
}
