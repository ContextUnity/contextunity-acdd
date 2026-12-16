use crate::common::Workspace;
use acdd_core::config::load_adapter;
use acdd_core::lint::{LintCategory, LintSeverity};
use acdd_core::response::{QueryOptions, ResponsePolicy};
use acdd_index::db::{
    analyze::{analyze_with_mode, AnalyzeMode, AnalyzeRequest},
    lint::{enforced_invariant_ids, run_lint_with_diff, syntax_paged, LintRequest},
    reader,
    traversal::{duplicates_paged, query_with_path_options, GraphQueryOptions, ImpactDirection},
};
use acdd_index::docs;
use acdd_index::models::details::NodeDetailKey;
use acdd_index::pipeline;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Ids of the repository rules of `arch`: restricts an eval to them, leaving out the embedded built-in examples.
fn repository_rule_ids(arch: &acdd_core::lint::ArchitectureConfig) -> Vec<String> {
    arch.rules.iter().map(|rule| rule.id.clone()).collect()
}

fn page(limit: usize, offset: usize, generation: Option<&str>) -> QueryOptions {
    QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(limit),
        offset,
        None,
        generation.map(str::to_owned),
    )
    .unwrap()
}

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

    let cache_dir = ws.path(".acdd/cache");
    let cold_db = ws.path(".acdd/cold.sqlite");
    let cached_db = ws.path(".acdd/cached.sqlite");
    let delta_db = ws.path(".acdd/delta.sqlite");
    let cold_after_db = ws.path(".acdd/cold_after.sqlite");

    let cold_report =
        pipeline::build_with_cache_dir(ws.root(), &cold_db, None, &cache_dir).unwrap();
    let cached_report =
        pipeline::build_with_cache_dir(ws.root(), &cached_db, None, &cache_dir).unwrap();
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
        Some(&cache_dir),
    )
    .unwrap();
    let cold_after_report =
        pipeline::build_with_cache_dir(ws.root(), &cold_after_db, None, &cache_dir).unwrap();
    assert_eq!(
        cold_after_report["output_root"], delta_report["output_root"],
        "cold vs delta Merkle parity"
    );

    let conn = reader::open(&delta_db, ws.root()).unwrap();
    acdd_index::db::commitments::verify(&conn).unwrap();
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

#[test]
fn unified_lint_all_eight_arch_primitives_and_multi_language_matrix() {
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
    // Read-surface rows at the production owner paths of `.acdd/lint/rules.yaml` (asserted below):
    // read/query/guide/CLI-dispatch owners fire; init and index-build writers stay silent.
    let read_surface_rows = [
        ("src/cli/dispatch_code.rs", true),
        ("src/engine/guide.rs", true),
        ("crates/acdd-index/src/reader/mod.rs", true),
        ("src/state_bridge/overview.rs", true),
        ("src/state_bridge/mod.rs", true),
        ("crates/acdd-index/src/db/lint/rogue.rs", true),
        ("src/engine/init.rs", false),
        ("crates/acdd-index/src/pipeline/publish.rs", false),
    ];
    for (path, _) in read_surface_rows {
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
    let conn = ws.open();
    let adapter = load_adapter(ws.root(), None).unwrap();

    // 1. Fail-closed when ast_pattern is evaluated with workspace_root: None
    let no_root_err = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: Some(&["INV-AST-GIT".to_owned()]),
            minimum_severity: None,
            architecture: Some(&adapter.architecture),
            workspace_root: None,
            page: &page(50, 0, None),
        },
        None,
    )
    .unwrap_err()
    .to_string();
    assert!(no_root_err.contains("workspace_root"), "{no_root_err}");

    // 2. Fallback to persisted MetadataKey::Adapter when architecture: None
    let full_default = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: None, // defaults to LintCategory::DEFAULT_VERIFY = [Arch, Syntax, Docs]
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &page(100, 0, None),
        },
        None,
    )
    .unwrap();
    assert_eq!(
        full_default["categories"],
        json!(["arch", "syntax", "docs"])
    );
    let items = full_default["items"].as_array().unwrap();
    let has_rule_at = |rule_id: &str, path_substr: &str| {
        items.iter().any(|item| {
            item["rule_id"] == rule_id
                && item["path"]
                    .as_str()
                    .is_some_and(|p| p.contains(path_substr))
        })
    };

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
    let repo_arch = load_adapter(std::path::Path::new(env!("CARGO_MANIFEST_DIR")), None)
        .unwrap()
        .architecture;
    let read_rule_ids: Vec<String> = repo_arch
        .rules
        .iter()
        .map(|rule| rule.id.clone())
        .filter(|id| id.starts_with("ARCH-READ-SURFACE-"))
        .collect();
    let read_lint = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: Some(&read_rule_ids),
            minimum_severity: None,
            architecture: Some(&repo_arch),
            workspace_root: Some(ws.root()),
            page: &page(100, 0, None),
        },
        None,
    )
    .unwrap();
    let read_items = read_lint["items"].as_array().unwrap();
    for (path, owned) in read_surface_rows {
        for rule_id in [
            "ARCH-READ-SURFACE-NO-WRITE",
            "ARCH-READ-SURFACE-NO-FILE-CREATE",
            "ARCH-READ-SURFACE-NO-OPEN-APPEND",
        ] {
            let fired = read_items
                .iter()
                .any(|it| it["rule_id"] == rule_id && it["path"] == path);
            assert_eq!(fired, owned, "{rule_id} at {path}: {read_items:?}");
        }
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
            it["invariant"].as_str() == Some("INV-IMPL-FILTER")
                || it["symbol"]
                    .as_str()
                    .is_some_and(|s| s.contains("GoodProvider"))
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
    // Arch violations carry a recorded rule_source { path, line } unless the rule is lint configuration.
    for item in items.iter().filter(|it| it["category"] == "arch") {
        let src = &item["rule_source"];
        let recorded =
            src["path"].as_str().is_some_and(|p| p != "acdd.yaml") && src["line"].is_u64();
        assert!(src.is_null() || recorded, "{item}");
    }

    // 3. enforced_invariant_ids returns both config and doc rule invariants
    let enforced = enforced_invariant_ids(&conn, &adapter.architecture.rules).unwrap();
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

    // 4. Scope filtering, category non-leak, --rule doc_integrity filtering, [linked] validation & pagination
    let scoped = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: Some("py/"),
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: Some(LintSeverity::Error),
            architecture: Some(&adapter.architecture),
            workspace_root: Some(ws.root()),
            page: &page(2, 0, None),
        },
        None,
    )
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
    let doc_rule_only = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: Some("docs/"),
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: Some(&["INV-DOC-CHECK".to_owned()]),
            minimum_severity: None,
            architecture: Some(&adapter.architecture),
            workspace_root: Some(ws.root()),
            page: &page(50, 0, None),
        },
        None,
    )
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
    let linked_missing = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: Some("[repo]/missing.rs"),
            paths: None,
            categories: None,
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &page(10, 0, None),
        },
        None,
    )
    .unwrap_err()
    .to_string();
    assert!(
        linked_missing.contains("PATH_NOT_INDEXED"),
        "{linked_missing}"
    );

    // must_implement must still enforce `to.zones` even when `to.symbols` matches in another zone.
    let mut strict_zone_arch = adapter.architecture.clone();
    strict_zone_arch.rules.push(acdd_core::lint::ArchRuleSpec {
        id: "INV-MUST-IMPL-ZONE".to_owned(),
        common: acdd_core::lint::CommonSettings {
            invariant: Some("INV-MUST-IMPL-ZONE".to_owned()),
            severity: Some(LintSeverity::Error),
            ..Default::default()
        },
        kind: acdd_core::lint::ArchRuleKind::MustImplement,
        from: Some(acdd_core::lint::ZoneSelector {
            paths: vec!["src/providers/**".to_owned()],
            ..Default::default()
        }),
        to: Some(acdd_core::lint::ZoneSelector {
            zones: vec!["core".to_owned()],
            symbols: vec!["DomainTrait".to_owned()],
            ..Default::default()
        }),
        owner_paths: Vec::new(),
        entrypoints: Vec::new(),
        edge_kinds: Vec::new(),
        confidences: Vec::new(),
        ast_pattern: None,
        zones: Vec::new(),
        depth: None,
        include_tests: false,
        message: None,
        fix: None,
        examples: None,
    });
    let zone_res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: Some("src/providers/impls.rs"),
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: Some(&["INV-MUST-IMPL-ZONE".to_owned()]),
            minimum_severity: None,
            architecture: Some(&strict_zone_arch),
            workspace_root: Some(ws.root()),
            page: &page(50, 0, None),
        },
        None,
    )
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

    let missing_err = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: Some("does/not/exist.rs"),
            paths: None,
            categories: None,
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &page(10, 0, None),
        },
        None,
    )
    .unwrap_err()
    .to_string();
    assert!(missing_err.contains("PATH_NOT_INDEXED"), "{missing_err}");

    let p1 = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(LintCategory::ALL),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&adapter.architecture),
            workspace_root: Some(ws.root()),
            page: &page(2, 0, None),
        },
        None,
    )
    .unwrap();
    assert_eq!(p1["has_more"], true);
    let p2 = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(LintCategory::ALL),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&adapter.architecture),
            workspace_root: Some(ws.root()),
            page: &page(2, 2, p1["generation"].as_str()),
        },
        None,
    )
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

    let all = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(LintCategory::ALL),
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &opts,
        },
        None,
    )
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

    let lint_res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Duplicates, LintCategory::Cycles]),
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &opts,
        },
        None,
    )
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
    let arch_cfg: acdd_core::lint::ArchitectureConfig = serde_yaml::from_str(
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
    let arch_res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: Some(LintSeverity::Error),
            architecture: Some(&arch_cfg),
            workspace_root: Some(ws.root()),
            page: &opts,
        },
        None,
    )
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
            acdd_index::db::schema::SCHEMA_DDL
        ))
        .unwrap();
    let mem_cfg = acdd_core::config::lint_file::architecture_from_lint_yaml(&[(
        "t.yaml",
        "settings:\n  syntax.fact_budget_exceeded:\n    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY\n",
    )])
    .unwrap();
    let mem_lint = run_lint_with_diff(
        &mem_conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Syntax]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&mem_cfg),
            workspace_root: None,
            page: &page(20, 0, None),
        },
        None,
    )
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

    let adapter = load_adapter(ws.root(), None).unwrap();
    let enforced = enforced_invariant_ids(&conn, &adapter.architecture.rules).unwrap();
    assert!(
        enforced.contains("INV-BOUNDED-STRUCTURAL-COMPLEXITY"),
        "enforced_invariant_ids must include architecture.complexity.invariant: {enforced:?}"
    );
    assert!(enforced.contains("INV-USED-ONLY"));

    let opts = page(100, 0, None);
    let full = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: None,
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &opts,
        },
        None,
    )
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

#[cfg(feature = "lang-rust")]
#[test]
fn dead_tails_unused_public_api_enforces_cross_module_non_test_usage_matrix() {
    let ws = Workspace::new();
    ws.write(
        "Cargo.toml",
        r#"[package]
name = "sample-app"
version = "0.1.0"
edition = "2021"

[lib]
name = "sample_app"
path = "src/lib.rs"
"#,
    );
    ws.write(
        "build.rs",
        r#"#[path = "build_helper.rs"]
mod build_helper;

fn main() {
    build_helper::emit();
}
"#,
    );
    ws.write(
        "build_helper.rs",
        r#"pub fn emit() {}
"#,
    );
    ws.write(
        "src/lib.rs",
        r#"pub mod inner;
pub mod other;
pub mod caller;
pub mod glob_used;
pub mod glob_unused;
#[cfg(test)]
pub mod helper;
pub mod harness;
#[cfg(test)]
pub(crate) mod dual_cfg;
#[cfg(not(test))]
mod dual_cfg;
pub mod a;
pub mod reexport_a;
pub mod reexport_b;
pub mod reexport_c;
pub mod reexport_named_b;
pub mod dead_glob_mod;
pub mod data_only;

pub use inner::unused_reexport;
pub use inner::test_only_reexport;
pub use inner::used_reexport;
pub use inner::direct_submod_masked;
pub use inner::main_reexport;
pub use inner::unrelated_unresolved_reexport;
pub use inner::test_only_unresolved_reexport;
pub use missing_mod::mixed_unresolved_reexport;
pub use missing_mod::helper_unresolved_reexport;
pub use missing_mod::data_only_unresolved;
pub use glob_used::*;
pub use glob_unused::*;

#[derive(serde::Serialize)]
pub struct PublicDto {
    pub field: i32,
}

#[derive(Debug, Clone, Default)]
pub struct NonWireDeadDto {
    pub field: i32,
}

pub fn main_entrypoint() {}
pub fn lib_unused() {}

#[cfg(test)]
mod test_imports {
    use crate::used_reexport;
}
"#,
    );
    ws.write(
        "src/data_only.rs",
        r#"pub struct DataDto {
    pub value: i32,
}

#[cfg(test)]
mod tests {
    #[test]
    fn t() {
        let _ = crate::data_only_unresolved();
    }
}
"#,
    );
    ws.write(
        "src/helper.rs",
        r#"pub fn test_helper_only() -> i32 {
    let _ = sample_app::helper_unresolved_reexport();
    crate::inner::test_only_from_cfg_test_mod()
}
"#,
    );
    ws.write(
        "src/harness.rs",
        r#"pub fn prod_harness_used() -> i32 { 101 }
pub fn prod_harness_unused() -> i32 { 102 }
"#,
    );
    ws.write(
        "src/dual_cfg.rs",
        r#"pub fn dual_cfg_used() -> i32 { 103 }
pub fn dual_cfg_unused() -> i32 { 104 }
"#,
    );
    ws.write(
        "src/a/mod.rs",
        r#"pub mod b;
pub mod child;

pub use b::submod_reexport;
pub use b::used_via_a;
pub use b::used_via_alias;
pub use b::super_submod_masked;
pub use b::super_used_via_a;
pub use missing_sub::a_test_unresolved;
"#,
    );
    ws.write(
        "src/a/b.rs",
        r#"pub fn submod_reexport() -> i32 { 110 }
pub fn used_via_a() -> i32 { 111 }
pub fn used_via_alias() -> i32 { 114 }
pub fn super_submod_masked() -> i32 { 112 }
pub fn super_used_via_a() -> i32 { 113 }
"#,
    );
    ws.write(
        "src/a/child.rs",
        r#"pub fn child_entry() -> i32 {
    super::super_used_via_a() + super::b::super_submod_masked()
}
"#,
    );
    ws.write(
        "src/reexport_a.rs",
        r#"pub use crate::reexport_b::*;
pub use crate::reexport_named_b::direct_foo;
"#,
    );
    ws.write(
        "src/reexport_b.rs",
        r#"pub use crate::reexport_c::via_glob_named;
pub use crate::reexport_c::unused_in_c;
"#,
    );
    ws.write(
        "src/reexport_c.rs",
        r#"pub fn via_glob_named() -> i32 { 120 }
pub fn unused_in_c() -> i32 { 121 }
"#,
    );
    ws.write(
        "src/reexport_named_b.rs",
        r#"pub fn direct_foo() -> i32 { 122 }
pub use crate::dead_glob_mod::*;
"#,
    );
    ws.write(
        "src/dead_glob_mod.rs",
        r#"pub fn dead_glob_fn() -> i32 { 123 }
"#,
    );
    ws.write(
        "src/glob_used.rs",
        r#"pub fn glob_live() -> i32 { 10 }
pub fn glob_dead() -> i32 { 11 }
"#,
    );
    ws.write(
        "src/glob_unused.rs",
        r#"pub fn never_used_via_glob() -> i32 { 12 }
"#,
    );
    ws.write(
        "src/other.rs",
        r#"pub fn shadowed_local_fn() -> i32 { 20 }
pub fn macro_arg_fn() -> i32 { 21 }
pub fn macro_path_fn() -> i32 { 22 }
"#,
    );
    ws.write(
        "src/inner.rs",
        r#"pub fn used_reexport() -> i32 { 1 }
pub fn unused_reexport() -> i32 { 2 }
pub fn test_only_reexport() -> i32 { 3 }
pub fn used_direct_pub() -> i32 { 4 }
pub fn unused_pub_fn() -> i32 { 5 }
pub fn test_only_pub_fn() -> i32 { 6 }
pub fn cfg_all_test_only_fn() -> i32 { 7 }
pub fn cfg_any_test_only_fn() -> i32 { 8 }
pub fn shadowed_local_fn() -> i32 { 9 }
pub fn direct_submod_masked() -> i32 { 10 }
pub fn main_reexport() -> i32 { 11 }
pub fn unrelated_unresolved_reexport() -> i32 { 12 }
pub fn test_only_unresolved_reexport() -> i32 { 13 }
pub fn test_only_from_cfg_test_mod() -> i32 { 14 }

#[cfg(test)]
mod tests {
    use crate::test_only_reexport;
    #[test]
    fn t() {
        let _brace_trap = "}}}";
        let _ = test_only_reexport();
        let _ = super::test_only_pub_fn();
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    #[test]
    fn l() {
        let _ = super::cfg_all_test_only_fn();
    }
}

#[cfg(any(test, feature = "nonexistent-test-flag"))]
mod any_tests {
    #[test]
    fn a() {
        let _ = super::cfg_any_test_only_fn();
    }
}
"#,
    );
    ws.write(
        "src/caller.rs",
        r#"use crate::used_reexport;
use crate::glob_live;
use crate::inner::used_direct_pub;
use crate::other::shadowed_local_fn as other_shadowed;
use crate::a::{self, self as aliased_a};

struct Helper;
impl Helper {
    fn shadowed_local_fn(&self) -> i32 { 0 }
}

fn shadowed_local_fn() -> i32 { 0 }

macro_rules! invoke_helper {
    ($e:expr) => {
        $e
    };
}

pub fn prod_entry() -> i32 {
    let h = Helper;
    used_reexport()
        + glob_live()
        + used_direct_pub()
        + other_shadowed()
        + shadowed_local_fn()
        + h.shadowed_local_fn()
        + invoke_helper!(crate::other::macro_arg_fn())
        + crate::inner::direct_submod_masked()
        + a::used_via_a()
        + aliased_a::used_via_alias()
        + aliased_a::b::submod_reexport()
        + a::b::submod_reexport()
        + crate::a::b::submod_reexport()
        + crate::a::child::child_entry()
        + crate::harness::prod_harness_used()
        + crate::dual_cfg::dual_cfg_used()
        + crate::reexport_a::via_glob_named()
        + crate::reexport_a::direct_foo()
        + unknown_crate::unrelated_unresolved_reexport()
}

#[cfg(test)]
mod tests {
    #[test]
    fn mixed_file_unresolved_test_call() {
        let _ = crate::mixed_unresolved_reexport();
        let _ = sample_app::mixed_unresolved_reexport();
        let _ = a::a_test_unresolved();
        let _ = crate::unknown_test_mod::test_only_unresolved_reexport();
    }
}
"#,
    );
    ws.write(
        "src/main.rs",
        r#"macro_rules! pass_path_helper {
    ($f:path) => {
        $f()
    };
}

fn main() {
    let _ = sample_app::caller::prod_entry();
    let _ = pass_path_helper!(sample_app::other::macro_path_fn);
    sample_app::main_entrypoint();
    let _ = sample_app::main_reexport();
}
"#,
    );

    ws.build();
    let conn = ws.open();
    let opts = page(100, 0, None);

    let default_disabled = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::DeadTails]),
            rule_ids: Some(&["dead_tails.unused_public_api".to_owned()]),
            minimum_severity: Some(LintSeverity::Error),
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &opts,
        },
        None,
    )
    .unwrap();
    assert!(
        default_disabled["items"].as_array().unwrap().is_empty(),
        "dead_tails.unused_public_api must be opt-in (false by default): {default_disabled:?}"
    );

    let opt_in_arch = acdd_core::config::lint_file::architecture_from_lint_yaml(&[(
        "t.yaml",
        "settings:\n  dead_tails.unused_public_api:\n    enabled: true\n",
    )])
    .unwrap();
    let res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::DeadTails]),
            rule_ids: Some(&["dead_tails.unused_public_api".to_owned()]),
            minimum_severity: Some(LintSeverity::Error),
            architecture: Some(&opt_in_arch),
            workspace_root: Some(ws.root()),
            page: &opts,
        },
        None,
    )
    .unwrap();
    let items = res["items"].as_array().unwrap();

    let expect_flagged = [
        ("unused_reexport", Some("src/lib.rs")),
        ("test_only_reexport", Some("src/lib.rs")),
        ("direct_submod_masked", Some("src/lib.rs")),
        ("unrelated_unresolved_reexport", Some("src/lib.rs")),
        ("test_only_unresolved_reexport", Some("src/lib.rs")),
        ("mixed_unresolved_reexport", Some("src/lib.rs")),
        ("helper_unresolved_reexport", Some("src/lib.rs")),
        ("data_only_unresolved", Some("src/lib.rs")),
        ("DataDto", Some("src/data_only.rs")),
        ("submod_reexport", Some("src/a/mod.rs")),
        ("a_test_unresolved", Some("src/a/mod.rs")),
        ("super_submod_masked", Some("src/a/mod.rs")),
        ("unused_pub_fn", Some("src/inner.rs")),
        ("test_only_pub_fn", Some("src/inner.rs")),
        ("cfg_all_test_only_fn", Some("src/inner.rs")),
        ("cfg_any_test_only_fn", Some("src/inner.rs")),
        ("shadowed_local_fn", Some("src/inner.rs")),
        ("test_only_from_cfg_test_mod", Some("src/inner.rs")),
        ("glob_dead", Some("src/glob_used.rs")),
        ("never_used_via_glob", Some("src/glob_unused.rs")),
        ("NonWireDeadDto", Some("src/lib.rs")),
        ("lib_unused", Some("src/lib.rs")),
        ("prod_harness_unused", Some("src/harness.rs")),
        ("dual_cfg_unused", Some("src/dual_cfg.rs")),
        ("unused_in_c", Some("src/reexport_b.rs")),
    ];
    for (name, expected_path) in expect_flagged {
        assert!(
            items.iter().any(|v| {
                v["symbol"].as_str().and_then(|s| s.rsplit('.').next()) == Some(name)
                    && expected_path.is_none_or(|p| v["path"] == p)
            }),
            "expected dead_tails.unused_public_api for '{name}' at {expected_path:?}: {items:?}"
        );
    }
    for (expected_path, expected_glob) in [
        ("src/lib.rs", "glob_unused::*"),
        ("src/reexport_named_b.rs", "dead_glob_mod::*"),
    ] {
        assert!(
            items.iter().any(|v| {
                v["path"] == expected_path
                    && v["message"]
                        .as_str()
                        .is_some_and(|m| m.contains(expected_glob))
            }),
            "expected unused glob pub use violation for {expected_glob} at {expected_path}: {items:?}"
        );
    }
    assert!(
        !items.iter().any(|v| {
            v["path"] == "src/lib.rs"
                && v["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("glob_used::*"))
        }),
        "did not expect unused glob pub use violation for glob_used::*: {items:?}"
    );
    for (name, disallowed_path) in [
        ("used_reexport", None),
        ("used_direct_pub", None),
        ("main_reexport", Some("src/lib.rs")),
        ("used_via_a", Some("src/a/mod.rs")),
        ("used_via_alias", Some("src/a/mod.rs")),
        ("super_used_via_a", Some("src/a/mod.rs")),
        ("prod_harness_used", Some("src/harness.rs")),
        ("dual_cfg_used", Some("src/dual_cfg.rs")),
        ("test_helper_only", Some("src/helper.rs")),
        ("via_glob_named", Some("src/reexport_b.rs")),
        ("direct_foo", Some("src/reexport_a.rs")),
        ("glob_live", None),
        ("prod_entry", None),
        ("PublicDto", None),
        ("main", None),
        ("main_entrypoint", None),
        ("emit", Some("build_helper.rs")),
        ("macro_arg_fn", Some("src/other.rs")),
        ("macro_path_fn", Some("src/other.rs")),
        ("shadowed_local_fn", Some("src/other.rs")),
    ] {
        assert!(
            !items.iter().any(|v| {
                v["symbol"]
                    .as_str()
                    .and_then(|s| s.rsplit('.').next())
                    == Some(name)
                    && disallowed_path.is_none_or(|p| v["path"] == p)
            }),
            "did not expect dead_tails.unused_public_api for '{name}' at {disallowed_path:?}: {items:?}"
        );
    }
    assert!(
        items.iter().all(|v| v["severity"] == "error"),
        "dead_tails.unused_public_api must emit error severity: {items:?}"
    );

    let warn_res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::DeadTails]),
            rule_ids: None,
            minimum_severity: Some(LintSeverity::Warn),
            architecture: Some(&opt_in_arch),
            workspace_root: Some(ws.root()),
            page: &opts,
        },
        None,
    )
    .unwrap();
    let warn_items = warn_res["items"].as_array().unwrap();
    assert!(
        !warn_items
            .iter()
            .any(|v| v["path"] == "src/helper.rs"),
        "#[cfg(test)] pub mod helper in src/lib.rs must mark src/helper.rs test-only: {warn_items:?}"
    );
}

#[test]
fn soundness_batch_ast_pattern_possible_calls_externals_cycles_and_must_implement_matrix() {
    let ws = Workspace::new();
    ws.write(
        "acdd.yaml",
        r##"roots:
  - src
  - py
"##,
    );
    ws.write(
        ".acdd/lint/arch.yaml",
        r##"zones:
  a_broad: ["src/**"]
  z_nested: ["src/nested/**"]
  other: ["src/other/**"]
  api: ["src/api/**", "py/api/**"]
  domain: ["src/domain/**", "py/domain/**"]
rules:
  - id: AST-CMD-QUAL
    severity: error
    kind: ast_pattern
    from: { zones: ["a_broad"] }
    ast_pattern: "std::process::Command::new($PROGRAM)"
  - id: AST-SQL-QUAL
    severity: error
    kind: ast_pattern
    from: { zones: ["a_broad"] }
    ast_pattern: "rusqlite::Connection::open($PATH)"
  - id: AST-ALLOW-INNER
    severity: error
    kind: ast_pattern
    from: { zones: ["a_broad"] }
    ast_pattern: "#![allow(dead_code)]"
  - id: AST-EXPECT-ATTR
    severity: error
    kind: ast_pattern
    from: { zones: ["a_broad"] }
    ast_pattern: "#[expect(dead_code)]"
  - id: AST-EXPECT-INNER
    severity: error
    kind: ast_pattern
    from: { zones: ["a_broad"] }
    ast_pattern: "#![expect(dead_code)]"
  - id: ALLOW-ONLY-SERDE
    severity: error
    kind: allow_only_dependencies
    from: { zones: ["domain"] }
    to: { zones: ["api"], external_symbols: ["serde"] }
  - id: POSSIBLE-EDGE-FORBID
    severity: error
    kind: forbid_dependency
    from: { zones: ["api"] }
    to: { zones: ["domain"] }
  - id: CYCLE-ZONE-SPECIFICITY
    severity: error
    kind: forbid_cycles
    zones: ["a_broad", "z_nested", "other"]
  - id: MUST-IMPL-HANDLER
    severity: error
    kind: must_implement
    from: { zones: ["api"] }
    to: { symbols: ["Handler"] }
"##,
    );
    ws.write(
        "src/lib.rs",
        "pub mod ast_hits;\npub mod clean_with_test;\npub mod nested;\npub mod other;\npub mod api;\npub mod domain;\n",
    );
    ws.write(
        "src/ast_hits.rs",
        r#"#![allow(dead_code)]
#![expect(dead_code)]

#[expect(dead_code)]
fn suppressed() {}

pub fn spawn_and_open() {
    let _ = std::process::Command::new("echo");
    let _ = rusqlite::Connection::open("db.sqlite");
}
"#,
    );
    ws.write(
        "src/clean_with_test.rs",
        r#"pub fn prod_ok() -> usize { 1 }

#[cfg(test)]
mod tests {
    #[test]
    fn test_open() {
        let _ = rusqlite::Connection::open("test.sqlite");
    }
}
"#,
    );
    ws.write(
        "src/domain/mod.rs",
        "pub mod allowed;\npub mod disallowed;\n",
    );
    ws.write(
        "src/domain/allowed.rs",
        r#"use serde::Serialize;

pub fn target_a() {}
pub fn target_b() {}

pub trait DomainLocalTrait {
    fn local_op(&self);
}

pub struct DomainPortImpl;
pub struct AltPortImpl;
pub fn new_port() -> DomainPortImpl { DomainPortImpl }
pub fn new_alt_port() -> AltPortImpl { AltPortImpl }
impl crate::api::types::Port for DomainPortImpl {
    fn ping(&self) {}
}
impl DomainLocalTrait for DomainPortImpl {
    fn local_op(&self) {}
}
impl DomainPortImpl {
    pub fn inherent_secret(&self) {}
}
impl AltPortImpl {
    pub fn inherent_secret(&self) {}
}

#[derive(Serialize)]
pub struct Payload {
    pub x: i32,
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;
    #[test]
    fn allowed_test_dep() {
        let _ = Connection::open("t.sqlite");
    }
}
"#,
    );
    ws.write(
        "src/domain/disallowed.rs",
        r#"use tokio::runtime::Runtime;
pub fn bad_ext_user() {
    let _ = Runtime::new();
}

#[cfg(test)]
mod tests {
    use tokio::runtime::Runtime;
    #[test]
    fn mixed_test_tokio_usage() {
        let _ = Runtime::new();
    }
}
"#,
    );
    ws.write("src/nested/mod.rs", "pub mod a;\n");
    ws.write(
        "src/nested/a.rs",
        "use crate::other::b;\npub fn fa() { b::fb(); }\n",
    );
    ws.write("src/other/mod.rs", "pub mod b;\n");
    ws.write(
        "src/other/b.rs",
        "use crate::nested::a;\npub fn fb() { a::fa(); }\n",
    );
    ws.write(
        "src/api/mod.rs",
        "pub mod types;\npub mod impls;\npub mod branch;\n",
    );
    ws.write(
        "src/api/types.rs",
        r#"pub trait Handler {}
pub trait Port {
    fn ping(&self);
}

pub struct MissingStruct {
    pub id: i32,
}

pub enum MissingEnum {
    Alpha,
    Beta,
}

pub struct CrossFileOk;

struct PrivateSerdeHelper;

pub fn unrelated_helper() {
    external_crate::tick();
}
"#,
    );
    ws.write(
        "src/api/impls.rs",
        "use crate::api::types::{CrossFileOk, Handler};\nimpl Handler for CrossFileOk {}\n",
    );
    ws.write(
        "src/api/branch.rs",
        r#"pub fn via_port(port: &dyn crate::api::types::Port) {
    port.ping();
}

pub fn maybe_call(flag: bool) {
    let callee = if flag {
        crate::domain::allowed::target_a
    } else {
        crate::domain::allowed::target_b
    };
    callee();
}
"#,
    );
    ws.write(
        "py/api/types.py",
        "class PyPort:\n    def ping(self):\n        pass\n",
    );
    ws.write(
        "py/domain/allowed.py",
        "from py.api.types import PyPort\nclass PyPortImpl(PyPort):\n    def ping(self):\n        pass\n    def inherent_secret(self):\n        pass\nclass AltPyImpl:\n    def inherent_secret(self):\n        pass\n",
    );
    ws.write(
        "py/api/branch.py",
        "from py.domain.allowed import PyPortImpl, AltPyImpl\ndef maybe_inherent(condition):\n    if condition:\n        receiver = PyPortImpl()\n    else:\n        receiver = AltPyImpl()\n    receiver.inherent_secret()\n",
    );

    ws.build();
    let conn = ws.open();
    let opts = page(100, 0, None);
    let res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: Some(LintSeverity::Error),
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &opts,
        },
        None,
    )
    .unwrap();
    let items = res["items"].as_array().unwrap();

    for rule_id in [
        "AST-CMD-QUAL",
        "AST-SQL-QUAL",
        "AST-ALLOW-INNER",
        "AST-EXPECT-ATTR",
        "AST-EXPECT-INNER",
    ] {
        assert!(
            items
                .iter()
                .any(|v| v["rule_id"] == rule_id && v["path"] == "src/ast_hits.rs"),
            "expected batched ast_pattern rule {rule_id} hit in src/ast_hits.rs: {items:?}"
        );
        assert!(
            !items
                .iter()
                .any(|v| v["rule_id"] == rule_id && v["path"] == "src/clean_with_test.rs"),
            "test-only code in clean_with_test.rs must not trigger {rule_id}: {items:?}"
        );
    }

    assert!(
        items.iter().any(|v| {
            v["rule_id"] == "ALLOW-ONLY-SERDE"
                && v["path"] == "src/domain/disallowed.rs"
                && v["line"].as_u64().is_some_and(|l| l <= 3)
                && v["message"].as_str().is_some_and(|m| m.contains("tokio"))
        }),
        "allow_only_dependencies must flag prod tokio in mixed prod+test file: {items:?}"
    );
    assert!(
        !items.iter().any(|v| {
            v["rule_id"] == "ALLOW-ONLY-SERDE"
                && v["path"] == "src/domain/disallowed.rs"
                && v["line"].as_u64().is_some_and(|l| l >= 6)
        }),
        "test-only tokio lines inside mixed file must remain excluded: {items:?}"
    );
    assert!(
        !items.iter().any(|v| {
            v["rule_id"] == "ALLOW-ONLY-SERDE" && v["path"] == "src/domain/allowed.rs"
        }),
        "allow_only_dependencies must permit serde and ignore #[cfg(test)] rusqlite: {items:?}"
    );

    assert!(
        items.iter().any(|v| {
            v["rule_id"] == "CYCLE-ZONE-SPECIFICITY"
                && v["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("other") && m.contains("z_nested"))
        }),
        "forbid_cycles must pick most-specific zone 'z_nested' over alphabetical 'a_broad': {items:?}"
    );

    assert!(
        items.iter().any(|v| {
            v["rule_id"] == "POSSIBLE-EDGE-FORBID" && v["path"] == "src/api/branch.rs"
        }),
        "forbid_dependency with default confidences must admit possible_calls/branch edges: {items:?}"
    );
    assert!(
        items.iter().any(|v| {
            v["rule_id"] == "POSSIBLE-EDGE-FORBID"
                && v["path"] == "py/api/branch.py"
                && v["symbol"]
                    .as_str()
                    .is_some_and(|s| s.ends_with(".inherent_secret"))
        }),
        "inherent method on PyPortImpl (inheriting PyPort) must still be flagged on possible_calls from api->domain: {items:?}"
    );
    assert!(
        !items.iter().any(|v| {
            v["rule_id"] == "POSSIBLE-EDGE-FORBID"
                && v["symbol"]
                    .as_str()
                    .is_some_and(|s| s.contains("DomainPortImpl") && s.ends_with(".ping"))
        }),
        "Dependency Inversion via allowed Port trait must not false-positive even when DomainPortImpl also implements DomainLocalTrait: {items:?}"
    );

    assert!(
        items.iter().any(|v| {
            v["rule_id"] == "MUST-IMPL-HANDLER"
                && v["symbol"].as_str().and_then(|s| s.rsplit('.').next()) == Some("MissingStruct")
        }),
        "must_implement must flag public struct MissingStruct: {items:?}"
    );
    assert!(
        items.iter().any(|v| {
            v["rule_id"] == "MUST-IMPL-HANDLER"
                && v["symbol"].as_str().and_then(|s| s.rsplit('.').next()) == Some("MissingEnum")
        }),
        "must_implement must flag public enum MissingEnum: {items:?}"
    );
    for exempt in ["CrossFileOk", "PrivateSerdeHelper"] {
        assert!(
            !items.iter().any(|v| {
                v["rule_id"] == "MUST-IMPL-HANDLER"
                    && v["symbol"].as_str().and_then(|s| s.rsplit('.').next()) == Some(exempt)
            }),
            "must_implement must not flag cross-file impl or private struct '{exempt}': {items:?}"
        );
    }
}

#[test]
fn lint_hygiene_docs_homonym_duplicates_callbacks_and_cycles_matrix() {
    let ws = Workspace::new();
    ws.write(
        "acdd.yaml",
        r#"roots:
  - crates
docs:
  - docs
"#,
    );
    ws.write(
        ".acdd/lint/complexity.yaml",
        r#"settings:
  syntax.fact_budget_exceeded:
    severity: error
    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY
  syntax.intra_crate_type_homonym:
    severity: error
    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY
"#,
    );
    ws.write(
        "crates/pkg_a/Cargo.toml",
        "[package]\nname = \"pkg_a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    ws.write(
        "crates/pkg_b/Cargo.toml",
        "[package]\nname = \"pkg_b\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    ws.write(
        "crates/pkg_a/src/lib.rs",
        "pub mod m1;\npub mod m2;\npub mod cyc_a;\npub mod cyc_b;\n",
    );
    ws.write(
        "crates/pkg_a/src/m1.rs",
        r#"pub struct SharedCfg { pub a: i32 }
pub mod sub_one { pub struct LocalDup { pub x: i32 } }
pub mod sub_two { pub struct LocalDup { pub z: i32 } }
pub fn local_a() -> i32 { struct FnLocalRepr { v: i32 } mod nested_local { pub struct NestedHidden; } FnLocalRepr { v: 1 }.v }

pub fn compute_alpha(input: i32) -> i32 {
    let base = input + 1;
    let s1 = base * 2;
    let s2 = s1 + 3;
    let s3 = s2 - 1;
    let s4 = s3 * 3;
    s4 + 10
}

pub fn near_alpha(v: i32) -> i32 {
    let a = v + 100;
    let b = a * 4;
    let c = b - 7;
    let d = c + 19;
    let e = d * 5;
    let f = e - 3;
    f + 42
}

#[cfg(test)]
mod tests {
    pub fn test_clone_one(x: i32) -> i32 {
        let base = x + 1;
        let s1 = base * 2;
        let s2 = s1 + 3;
        let s3 = s2 - 1;
        let s4 = s3 * 3;
        s4 + 10
    }
}
"#,
    );
    ws.write(
        "crates/pkg_a/src/m2.rs",
        r#"pub struct LocalDup { pub y: i32 }
pub fn local_b() -> i32 { struct FnLocalRepr { v: i32 } mod nested_local { pub struct NestedHidden; } FnLocalRepr { v: 2 }.v }

pub fn compute_beta(val: i32) -> i32 {
    let seed = val + 1;
    let t1 = seed * 2;
    let t2 = t1 + 3;
    let t3 = t2 - 1;
    let t4 = t3 * 3;
    t4 + 10
}

pub fn near_beta(w: i32) -> i32 {
    let x = w + 100;
    let y = x * 4;
    let extra = y ^ 99;
    let z = y - 7;
    let u = z + 19;
    let p = u * 5;
    let q = p - 3;
    q + 42
}

#[cfg(test)]
mod tests {
    pub fn test_clone_two(y: i32) -> i32 {
        let seed = y + 1;
        let t1 = seed * 2;
        let t2 = t1 + 3;
        let t3 = t2 - 1;
        let t4 = t3 * 3;
        t4 + 10
    }
}
"#,
    );
    for (file, outer) in [("py_one", "outer_one"), ("py_two", "outer_two")] {
        ws.write(
            format!("crates/pkg_a/{file}.py"),
            &format!("class PyDup:\n    pass\n\ndef {outer}():\n    class Wrapper:\n        class PyHidden:\n            pass\n"),
        );
    }
    ws.write(
        "crates/pkg_b/src/lib.rs",
        "pub struct SharedCfg { pub b: i32 }\n",
    );
    ws.write(
        "crates/pkg_a/src/cyc_a.rs",
        "#[cfg(test)]\nmod tests {\n    use crate::cyc_b;\n    pub fn ta() { cyc_b::tests::tb(); }\n}\n",
    );
    ws.write(
        "crates/pkg_a/src/cyc_b.rs",
        "#[cfg(test)]\nmod tests {\n    use crate::cyc_a;\n    pub fn tb() { cyc_a::tests::ta(); }\n}\n",
    );
    ws.write(
        "crates/pkg_a/src/reexports/mod.rs",
        r#"mod reexport_fn;
mod builder_def;
mod builder_impl;
pub(crate) use reexport_fn::reexport_fn;
pub(in crate) use builder_def::Builder;
impl builder_def::Builder {
    pub(in crate) fn finish_step(self) {}
}
"#,
    );
    ws.write(
        "crates/pkg_a/src/reexports/reexport_fn.rs",
        "pub(crate) fn reexport_fn() {}\n",
    );
    ws.write(
        "crates/pkg_a/src/reexports/builder_def.rs",
        r#"pub(crate) struct Builder;
impl Builder {
    pub(crate) fn with_step(self) -> Self { self }
}
"#,
    );
    ws.write(
        "crates/pkg_a/src/reexports/builder_impl.rs",
        r#"use super::builder_def::Builder;
impl Builder {
    pub(crate) fn build() -> Self { Self }
}
"#,
    );
    ws.write(
        "crates/pkg_a/src/main.rs",
        r#"pub mod reexports;
pub struct UnknownApi;
pub fn on_event(v: i32) -> i32 { v + 1 }
pub fn register(_f: fn(i32) -> i32) {}
fn comb_cb(v: i32) -> i32 { v + 2 }
fn depth() -> i32 { 2 }
fn schemars_cb() -> i32 { 3 }
fn tokens(s: &str) -> &str { s }
fn macro_guard_fn(v: i32) -> bool { v > 0 }

#[derive(Deserialize, JsonSchema)]
pub struct AttrHolder {
    #[serde(default = "depth")]
    pub depth: i32,
    #[schemars(schema_with = "schemars_cb")]
    pub extra: i32,
}

pub struct Holder;
impl Holder {
    pub fn custom_hook(&self) {}
}

pub fn main_wire(ext: UnknownApi) {
    let cb = on_event;
    register(cb);
    ext.custom_hook();
    let _ = [1].into_iter().map(comb_cb).count();
    let tokens = tokens("SELECT 1");
    let _ = tokens;
    let _ = matches!(Some(1), Some(v) if macro_guard_fn(v));
    let _ = core::mem::size_of::<AttrHolder>();
    reexports::reexport_fn();
    let builder = reexports::Builder::build().with_step().finish_step();
    let _ = builder;
}

fn main() {
    main_wire(UnknownApi);
}
"#,
    );
    ws.write(
        "docs/arch.md",
        r#"---
title: Arch Spec
doc_type: architecture
---
# Spec

- Broken link: [missing](missing.md)
- Out of range: [`SharedCfg`](../crates/pkg_b/src/lib.rs#L1-L99)
- Ambiguous multi-match: [`LocalDup`](../crates/pkg_a/src/m1.rs#L9-L10)
"#,
    );
    ws.write(
        "docs/archive/old_a.rs",
        "use crate::old_b;\npub fn oa() {}\n",
    );
    ws.write(
        "docs/archive/old_b.rs",
        "use crate::old_a;\npub fn ob() {}\n",
    );

    ws.build();
    let conn = ws.open();
    let opts = page(100, 0, None);
    let res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[
                LintCategory::Docs,
                LintCategory::Syntax,
                LintCategory::Duplicates,
                LintCategory::DeadTails,
                LintCategory::Cycles,
            ]),
            rule_ids: None,
            minimum_severity: Some(LintSeverity::Warn),
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &opts,
        },
        None,
    )
    .unwrap();
    let items = res["items"].as_array().unwrap();

    assert!(
        !items.iter().any(|v| v["rule_id"] == "docs.broken_doc_link"),
        "docs.broken_doc_link must be retired from run_lint_with_diff: {items:?}"
    );
    assert!(
        items
            .iter()
            .any(|v| v["rule_id"] == "docs.stale_symbol_range" && v["symbol"] == "SharedCfg"),
        "out-of-range #L1-L99 must emit docs.stale_symbol_range in lint mode: {items:?}"
    );
    assert!(
        items.iter().any(|v| v["rule_id"] == "docs.stale_symbol_range" && v["symbol"] == "LocalDup"),
        "multi-match ambiguous symbol claim must emit docs.stale_symbol_range in lint mode: {items:?}"
    );

    assert!(
        items.iter().any(|v| {
            v["rule_id"] == "syntax.intra_crate_type_homonym"
                && v["symbol"]
                    .as_str()
                    .and_then(|s| s.rsplit('.').next())
                    == Some("LocalDup")
                && v["severity"] == "error"
        }),
        "intra-package LocalDup must emit syntax.intra_crate_type_homonym at complexity.severity=error: {items:?}"
    );
    assert!(
        !items.iter().any(|v| {
            v["rule_id"] == "syntax.intra_crate_type_homonym"
                && v["symbol"]
                    .as_str()
                    .and_then(|s| s.rsplit('.').next())
                    == Some("SharedCfg")
        }),
        "cross-package SharedCfg (pkg_a vs pkg_b Cargo.toml) must NOT emit intra_crate_type_homonym: {items:?}"
    );
    assert!(
        !items.iter().any(|v| {
            v["rule_id"] == "syntax.intra_crate_type_homonym"
                && v["symbol"].as_str().and_then(|s| s.rsplit('.').next()) == Some("FnLocalRepr")
        }),
        "function-local FnLocalRepr types must NOT emit intra_crate_type_homonym: {items:?}"
    );
    for hidden in ["NestedHidden", "PyHidden"] {
        assert!(
            !items.iter().any(|v| {
                v["rule_id"] == "syntax.intra_crate_type_homonym"
                    && v["symbol"].as_str().and_then(|s| s.rsplit('.').next()) == Some(hidden)
            }),
            "types nested under a function at any depth ({hidden}) must NOT emit intra_crate_type_homonym: {items:?}"
        );
    }
    assert!(
        items.iter().any(|v| {
            v["rule_id"] == "syntax.intra_crate_type_homonym"
                && v["symbol"].as_str().and_then(|s| s.rsplit('.').next()) == Some("PyDup")
        }),
        "module-scope Python PyDup must emit syntax.intra_crate_type_homonym: {items:?}"
    );

    assert!(
        items.iter().any(|v| v["category"] == "duplicates" && !v["path"].as_str().unwrap_or("").contains("test")),
        "Type-2 renamed-local cross-name functions compute_alpha/compute_beta must emit duplicate clone: {items:?}"
    );
    assert!(
        items.iter().any(|v| v["rule_id"] == "duplicates.similar"),
        "LCS/Jaccard near-clone pair near_alpha/near_beta must emit duplicates.similar: {items:?}"
    );
    assert!(
        !items.iter().any(|v| {
            v["category"] == "duplicates"
                && v["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("test_clone_"))
        }),
        "duplicates must exclude #[cfg(test)] functions by default: {items:?}"
    );

    assert!(
        items.iter().filter(|v| v["category"] == "cycles").count() == 0,
        "test-only and archive import cycles must be filtered from cycles.scc: {items:?}"
    );

    for live_fn in [
        "on_event",
        "custom_hook",
        "comb_cb",
        "depth",
        "schemars_cb",
        "tokens",
        "macro_guard_fn",
        "reexport_fn",
        "build",
        "with_step",
        "finish_step",
    ] {
        assert!(
            !items.iter().any(|v| {
                v["category"] == "dead_tails"
                    && v["symbol"]
                        .as_str()
                        .is_some_and(|s| s.rsplit('.').next() == Some(live_fn))
            }),
            "indexed callback/unresolved receiver '{live_fn}' must remain live: {items:?}"
        );
    }
}

#[cfg(feature = "lang-rust")]
#[test]
fn complexity_limits_file_prod_lines_contract_matrix() {
    let ws = Workspace::new();
    // Above threshold: production fn ends at line 15 (> 10).
    ws.write(
        "src/oversized.rs",
        "pub fn alpha() -> i32 {\n    let a = 1;\n    let b = 2;\n    let c = 3;\n    let d = 4;\n    let e = 5;\n    let f = 6;\n    let g = 7;\n    let h = 8;\n    let i = 9;\n    let j = 10;\n    let k = 11;\n    let l = 12;\n    a + b + c + d + e + f + g + h + i + j + k + l\n}\n",
    );
    // Facade bridging two independent helper clusters, and one deeply nested callable (CC > 20).
    let cluster = |entry: &str, helper: &str| {
        format!(
            "fn {entry}() -> i32 {{\n    let x = {helper}();\n    x + 1\n}}\n\nfn {helper}() -> i32 {{\n    let a = 1;\n    let b = 2;\n    a + b\n}}\n\n"
        )
    };
    ws.write(
        "src/multi_domain.rs",
        &format!(
            "pub fn facade() -> i32 {{\n    left_entry() + right_entry()\n}}\n\n{}{}",
            cluster("left_entry", "left_helper"),
            cluster("right_entry", "right_helper")
        ),
    );
    let nested = |levels: usize| {
        (0..levels).fold(String::from("        1\n"), |body, depth| {
            format!(
                "    {}if n > {depth} {{\n{body}    {}}}\n",
                "    ".repeat(depth),
                "    ".repeat(depth)
            )
        })
    };
    ws.write(
        "src/deep.rs",
        &format!("pub fn deep(n: i32) -> i32 {{\n{}}}\n", nested(7)),
    );
    // CC ~10: cohesive under the default limit, oversized only under the configured limit (5).
    ws.write(
        "src/mid.rs",
        &format!("pub fn mid(n: i32) -> i32 {{\n{}}}\n", nested(4)),
    );
    // Below threshold with trailing #[cfg(test)] lines past line 10.
    ws.write(
        "src/clean_with_tests.rs",
        "pub fn beta() -> i32 {\n    42\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn t1() {\n        let a = beta();\n        let b = a + 1;\n        let c = b + 2;\n        let d = c + 3;\n        assert_eq!(d, 48);\n    }\n}\n",
    );
    ws.write(
        ".acdd/lint/zones.yaml",
        "settings:\n  syntax.fact_budget_exceeded:\n    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY\n  syntax.intra_crate_type_homonym:\n    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY\n  syntax.file_prod_lines_exceeded:\n    enabled: true\n    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY\n    max_file_prod_lines: 10\n  syntax.cognitive_complexity_exceeded:\n    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY\n    max_cognitive_complexity: 5\n",
    );
    ws.build();
    let conn = ws.open();
    let adapter = acdd_core::config::load_adapter(ws.root(), None).unwrap();
    let opts = page(50, 0, None);
    let res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Syntax]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&adapter.architecture),
            workspace_root: Some(ws.root()),
            page: &opts,
        },
        None,
    )
    .unwrap();
    let items = res["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|v| v["rule_id"] == "syntax.file_prod_lines_exceeded"
                && v["path"] == "src/oversized.rs"
                && v["severity"] == "warn"
                && v["invariant"] == "INV-BOUNDED-STRUCTURAL-COMPLEXITY"),
        "oversized production file must trigger syntax.file_prod_lines_exceeded: {items:?}"
    );
    assert!(
        !items
            .iter()
            .any(|v| v["rule_id"] == "syntax.file_prod_lines_exceeded"
                && v["path"] == "src/clean_with_tests.rs"),
        "trailing #[cfg(test)] lines must not trigger syntax.file_prod_lines_exceeded: {items:?}"
    );
    // AC-02: classification in the message and concrete split guidance in `fix`.
    for (path, class, fix_needles) in [
        (
            "src/multi_domain.rs",
            "multi_domain",
            &["Extract cluster", "Keep facade facade"][..],
        ),
        (
            "src/deep.rs",
            "oversized_callables",
            &["Simplify", "deep"][..],
        ),
        (
            "src/mid.rs",
            "oversized_callables",
            &["Simplify", "mid"][..],
        ),
        (
            "src/oversized.rs",
            "cohesive",
            &["No domain seam found"][..],
        ),
    ] {
        let item = items
            .iter()
            .find(|v| v["rule_id"] == "syntax.file_prod_lines_exceeded" && v["path"] == path)
            .unwrap_or_else(|| panic!("{path} must be flagged: {items:?}"));
        let message = item["message"].as_str().unwrap();
        assert!(
            message.contains("(limit 10, file domain ") && message.contains(class),
            "{path}: {message}"
        );
        let fix = item["fix"].as_str().unwrap_or_default();
        for needle in fix_needles {
            assert!(fix.contains(needle), "{path} fix missing '{needle}': {fix}");
        }
        // Analyze resolves the same stored limit, so both surfaces classify identically.
        let analyzed = analyze_with_mode(
            &conn,
            &AnalyzeRequest {
                mode: AnalyzeMode::FileDomains,
                target: path,
                to: None,
                include_cycles: None,
                page: &opts,
                root: None,
                base: None,
                policy: None,
            },
        )
        .unwrap();
        assert_eq!(
            analyzed["files"]["items"][0]["classification"], class,
            "{path}"
        );
    }
}

#[test]
fn rule_evals_fix_rendering_and_unmatched_selector_warnings_matrix() {
    let arch_yaml = r#"
zones:
  core: ["crates/core/src/**"]
  app: ["src/**"]
  empty_zone: ["crates/does-not-exist/**"]
rules:
  - id: TEST-NO-FS
    severity: error
    kind: forbid_dependency
    from: { zones: ["core"] }
    to: { external_symbols: ["std::fs"] }
    fix: "Route filesystem reads through the storage port."
    examples:
      fail:
        - name: uses_fs
          path: "crates/core/src/lib.rs"
          code: |
            use std::fs;
            pub fn bad() { let _ = fs::read_to_string("a"); }
      pass:
        - name: pure_fn
          path: "crates/core/src/lib.rs"
          code: |
            pub fn good(x: usize) -> usize { x + 1 }
      skip:
        - name: app_allowed
          path: "src/main.rs"
          code: |
            use std::fs;
            pub fn allowed() { let _ = fs::read_to_string("a"); }
  - id: TEST-AST-BAN
    severity: error
    kind: ast_pattern
    from: { zones: ["core"], languages: ["rust"] }
    ast_pattern: "std::env::var($K)"
    examples:
      fail:
        - path: "crates/core/src/env.rs"
          code: 'pub fn bad() { let _ = std::env::var("HOME"); }'
      pass:
        - path: "crates/core/src/env.rs"
          code: 'pub fn good() -> usize { 42 }'
      skip:
        - name: test_path_excluded
          path: "crates/core/tests/env.rs"
          code: 'pub fn test_allowed() { let _ = std::env::var("HOME"); }'
  - id: TEST-DOC-INTEGRITY
    severity: error
    kind: doc_integrity
    from: { paths: ["docs/**"] }
    examples:
      fail:
        - path: "docs/architecture/arch.md"
          code: |
            # Arch
            > - INV-UNENFORCED-EVAL: rule without executable backing.
      pass:
        - path: "docs/architecture/arch.md"
          code: |
            # Arch
            Plain prose without invariant declarations.
  - id: TEST-UNMATCHED
    severity: warn
    kind: forbid_dependency
    from: { zones: ["empty_zone"] }
    to: { external_symbols: ["walkdir"] }
"#;
    let arch: acdd_core::lint::ArchitectureConfig = serde_yaml::from_str(arch_yaml).unwrap();
    arch.validate().unwrap();

    // 1. In-memory rule evals pass when fail/pass/skip fixtures match expectations.
    let eval_ok = acdd_index::db::lint::eval_rules(&acdd_index::db::lint::RuleEvalRequest {
        reader: None,
        architecture: Some(&arch),
        rule_ids: Some(&repository_rule_ids(&arch)),
        link_fn: acdd_index::linker::link_compact_with_typed_registry,
    })
    .unwrap();
    assert_eq!(eval_ok["summary"]["rules_evaluated"], 3);
    assert_eq!(eval_ok["summary"]["rules_without_examples"], 1);
    assert_eq!(eval_ok["summary"]["fixtures_total"], 8);
    assert_eq!(eval_ok["summary"]["fixtures_passed"], 8, "{eval_ok:#}");
    assert_eq!(eval_ok["summary"]["errors"], 0);

    // 2. Mismatched fixtures report per-fixture detail and increment summary.errors.
    let mut mismatch_arch = arch.clone();
    mismatch_arch.rules[1].examples = Some(acdd_core::lint::RuleExamples {
        fail: vec![acdd_core::lint::RuleExampleFixture {
            name: Some("false_negative".to_owned()),
            path: Some("crates/core/src/env.rs".to_owned()),
            code: Some("pub fn clean() -> usize { 1 }".to_owned()),
            ..Default::default()
        }],
        pass: vec![acdd_core::lint::RuleExampleFixture {
            name: Some("false_positive".to_owned()),
            path: Some("crates/core/src/env.rs".to_owned()),
            code: Some("pub fn dirty() { let _ = std::env::var(\"X\"); }".to_owned()),
            ..Default::default()
        }],
        skip: vec![],
    });
    let eval_bad = acdd_index::db::lint::eval_rules(&acdd_index::db::lint::RuleEvalRequest {
        reader: None,
        architecture: Some(&mismatch_arch),
        rule_ids: Some(&["TEST-AST-BAN".to_owned()]),
        link_fn: acdd_index::linker::link_compact_with_typed_registry,
    })
    .unwrap();
    assert_eq!(eval_bad["summary"]["errors"], 2);
    let bad_items = eval_bad["items"].as_array().unwrap();
    assert!(bad_items
        .iter()
        .all(|i| i["passed"] == false && i["detail"].is_string()));

    // 3. LintViolation.fix propagation + unmatched-selector warnings against an indexed workspace.
    let ws = Workspace::new();
    ws.write(
        "crates/core/src/lib.rs",
        "use std::fs;\npub fn bad() { let _ = fs::read_to_string(\"a\"); }\n",
    );
    ws.write(
        "crates/core/src/env.rs",
        "pub fn bad_env() { let _ = std::env::var(\"HOME\"); }\n",
    );
    ws.write("src/main.rs", "pub fn main() {}\n");
    ws.write(
        "docs/architecture/arch.md",
        "# Arch\n\n```acdd-rule\nid: TEST-NO-FS\nkind: forbid_dependency\nfrom: { paths: [crates/core/**] }\nto: { external_symbols: [std::env] }\n```\n",
    );
    ws.build();
    let conn = ws.open();
    let lint_res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch, LintCategory::Docs]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&arch),
            workspace_root: Some(ws.root()),
            page: &page(50, 0, None),
        },
        None,
    )
    .unwrap();
    let items = lint_res["items"].as_array().unwrap();
    let fs_item = items.iter().find(|v| v["rule_id"] == "TEST-NO-FS").unwrap();
    assert_eq!(
        fs_item["fix"],
        "Route filesystem reads through the storage port."
    );
    let ast_item = items
        .iter()
        .find(|v| v["rule_id"] == "TEST-AST-BAN")
        .unwrap();
    assert!(ast_item.get("fix").is_none());
    // Lint-configuration declarations carry no fabricated location; the acdd-rule block keeps its path:line.
    let by_rule = |id: &str| {
        items
            .iter()
            .find(|v| v["rule_id"] == id)
            .unwrap_or_else(|| panic!("{id}: {items:#?}"))
    };
    let dup = by_rule("docs.duplicate_rule_id");
    assert_eq!(
        dup["rule_source"],
        json!({"path": "docs/architecture/arch.md", "line": 4})
    );
    assert!(
        dup["message"]
            .as_str()
            .unwrap()
            .contains("already declared in lint configuration"),
        "{dup}"
    );
    let zone = by_rule("docs.unused_arch_zone");
    assert_eq!(
        (&zone["path"], &zone["target"]),
        (&json!("lint configuration"), &json!("app"))
    );
    for item in [fs_item, dup, zone] {
        assert!(!item.to_string().contains("acdd.yaml"), "{item}");
    }
    assert!(fs_item.get("rule_source").is_none() && zone.get("rule_source").is_none());

    let reader =
        acdd_index::db::CodeMapReader::open(&ws.root().join(".acdd/code-map.sqlite"), ws.root())
            .unwrap();
    let warnings =
        acdd_index::db::lint::collect_unmatched_rule_selector_warnings(&reader, &arch).unwrap();
    assert_eq!(
        warnings.len(),
        1,
        "expected only TEST-UNMATCHED: {warnings:?}"
    );
    assert_eq!(warnings[0]["code"], "UNMATCHED_RULE_SELECTOR");
    assert_eq!(warnings[0]["rule_id"], "TEST-UNMATCHED");
    assert!(warnings[0].get("path").is_none() && warnings[0].get("line").is_none());
}

#[test]
fn lint_file_rule_and_zone_sources_reach_violations_warnings_and_catalog() {
    let yaml = "zones:\n  app:\n    - \"src/**\"\n  spare:\n    - \"nowhere/**\"\nrules:\n  - id: LINT-A\n    kind: forbid_dependency\n    from: { zones: [app] }\n    to: { external_symbols: [std::env] }\n  - id: LINT-B\n    kind: forbid_dependency\n    from: { paths: [\"missing/**\"] }\n    to: { external_symbols: [std::fs] }\n";
    let flow_yaml = "# flow\nzones: {\n  flow_zone: [\"flow/**\"]\n}\nrules: [\n  {id: LINT-F, kind: forbid_dependency, from: { paths: [\"missing-flow/**\"] }, to: { external_symbols: [std::fs] }},\n  {id: LINT-OFF, kind: forbid_cycles, enabled: false}\n]\n";
    let quoted_yaml = "--- # header\n\"zones\":\n  \"api:edge\":\n    - \"edge/**\"\n";
    let arch = acdd_core::config::lint_file::architecture_from_lint_yaml(&[
        (".acdd/lint/rules.yaml", yaml),
        (".acdd/lint/flow.yaml", flow_yaml),
        (".acdd/lint/quoted.yaml", quoted_yaml),
    ])
    .unwrap();
    let ws = Workspace::new();
    ws.write(
        "src/main.rs",
        "pub fn main() { let _ = std::env::var(\"X\"); }\n",
    );
    ws.write(
        "docs/architecture/arch.md",
        "# Arch\n\n```acdd-rule\nid: LINT-A\nkind: forbid_cycles\n```\n\n```acdd-rule\n--- # header\n- id: LINT-F\n  kind: forbid_cycles\n```\n",
    );
    ws.build();
    let conn = ws.open();
    let res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch, LintCategory::Docs]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&arch),
            workspace_root: Some(ws.root()),
            page: &page(50, 0, None),
        },
        None,
    )
    .unwrap();
    let items = res["items"].as_array().unwrap();
    let by_rule = |id: &str| {
        items
            .iter()
            .find(|v| v["rule_id"] == id)
            .unwrap_or_else(|| panic!("{id}: {items:#?}"))
    };
    let lint_a = by_rule("LINT-A");
    assert_eq!(
        lint_a["rule_source"],
        json!({"path": ".acdd/lint/rules.yaml", "line": 7})
    );
    let dup = by_rule("docs.duplicate_rule_id");
    assert!(
        dup["message"]
            .as_str()
            .unwrap()
            .contains("already declared at .acdd/lint/rules.yaml:7"),
        "{dup}"
    );
    let zone_at = |target: &str| {
        let zone = items
            .iter()
            .find(|v| v["rule_id"] == "docs.unused_arch_zone" && v["target"] == target)
            .unwrap_or_else(|| panic!("{target}: {items:#?}"));
        (zone["path"].clone(), zone["line"].clone())
    };
    assert_eq!(zone_at("spare"), (json!(".acdd/lint/rules.yaml"), json!(4)));
    assert_eq!(
        zone_at("flow_zone"),
        (json!(".acdd/lint/flow.yaml"), json!(3))
    );
    assert_eq!(
        zone_at("api:edge"),
        (json!(".acdd/lint/quoted.yaml"), json!(3))
    );
    let flow_dup = items
        .iter()
        .find(|v| {
            v["rule_id"] == "docs.duplicate_rule_id" && v["message"].to_string().contains("LINT-F")
        })
        .unwrap_or_else(|| panic!("{items:#?}"));
    assert!(
        flow_dup["message"]
            .as_str()
            .unwrap()
            .contains("already declared at .acdd/lint/flow.yaml:6"),
        "{flow_dup}"
    );
    assert_eq!(
        flow_dup["rule_source"],
        json!({"path": "docs/architecture/arch.md", "line": 10})
    );

    let reader =
        acdd_index::db::CodeMapReader::open(&ws.root().join(".acdd/code-map.sqlite"), ws.root())
            .unwrap();
    let warnings =
        acdd_index::db::lint::collect_unmatched_rule_selector_warnings(&reader, &arch).unwrap();
    let located: Vec<_> = warnings
        .iter()
        .map(|w| (w["rule_id"].clone(), w["path"].clone(), w["line"].clone()))
        .collect();
    assert_eq!(
        located,
        [
            (json!("LINT-B"), json!(".acdd/lint/rules.yaml"), json!(11)),
            (json!("LINT-F"), json!(".acdd/lint/flow.yaml"), json!(6)),
        ],
        "{warnings:?}"
    );

    let catalog =
        acdd_index::db::lint::rule_catalog(Some(&reader), Some(&arch), None, None, None).unwrap();
    let source = |id: &str| {
        catalog
            .rules
            .iter()
            .find(|r| r.id == id)
            .and_then(|r| r.source.clone())
    };
    assert_eq!(source("LINT-A").as_deref(), Some(".acdd/lint/rules.yaml:7"));
    assert_eq!(
        source("LINT-B").as_deref(),
        Some(".acdd/lint/rules.yaml:11")
    );
    assert_eq!(source("LINT-F").as_deref(), Some(".acdd/lint/flow.yaml:6"));
    let off = catalog.disabled_rules.iter().find(|d| d.id == "LINT-OFF");
    assert_eq!(
        off.and_then(|d| d.source.as_deref()),
        Some(".acdd/lint/flow.yaml:7")
    );
}

#[cfg(feature = "lang-python")]
#[test]
fn complexity_baseline_follows_renames_splits_and_moves_matrix() {
    // Python callable `name` with `depth` nested ifs: cognitive complexity 28 at depth 7 (default limit 20).
    let heavy = |name: &str, depth: usize| {
        let mut code = format!("def {name}(items):\n    total = 0\n");
        for i in 0..depth {
            code.push_str(&format!("{}if items:\n", "    ".repeat(i + 1)));
        }
        code.push_str(&format!("{}total += 1\n", "    ".repeat(depth + 1)));
        code + "    return total\n"
    };
    let (base, grown) = (heavy("heavy", 7), heavy("heavy", 8));
    let namesake = "def heavy(items):\n    return items\n".to_owned();
    let (small, other) = (
        "def small():\n    return 1\n",
        "def other():\n    return 2\n",
    );
    let (both, touched) = (format!("{small}\n{base}"), format!("{other}# touched\n"));
    let moved_in = format!("{other}\n{base}");
    let both_touched = format!("{both}# touched\n");
    let sibling_small = format!("{other}\n{namesake}");
    let other_var = format!("{other}heavy = 42\n");
    // One shared baseline commit; every row resets to it. `lib/c.py` holds an unrelated unscored (zero-complexity) namesake.
    let baseline: &[(&str, &str)] = &[
        ("app/a.py", &both),
        ("app/b.py", other),
        ("lib/c.py", &namesake),
    ];
    let ws = Workspace::with_files(baseline);
    ws.seed_git().unwrap();
    // (label, staged `git mv`, working tree files, lint target, expected ratchet message needles in report order; empty = suppressed)
    type Row<'a> = (
        &'a str,
        Option<[&'a str; 2]>,
        Vec<(&'a str, &'a str)>,
        Option<&'a str>,
        &'a [&'a str],
    );
    let rows: [Row; 9] = [
        (
            "whole-file rename leaving a same-named class behind",
            None,
            vec![
                ("app/renamed.py", &both),
                ("app/a.py", "class heavy:\n    pass\n"),
                ("app/b.py", other),
                ("lib/c.py", &namesake),
            ],
            None,
            &[],
        ),
        (
            "git mv rename beside a deleted unrelated namesake",
            Some(["app/a.py", "pkg/moved.py"]),
            vec![("pkg/moved.py", &both), ("app/b.py", other)],
            None,
            &[],
        ),
        (
            "split into an extracted file beside a same-named variable",
            None,
            vec![
                ("app/a.py", small),
                ("app/extracted.py", &base),
                ("app/b.py", &other_var),
                ("lib/c.py", &namesake),
            ],
            None,
            &[],
        ),
        (
            "cross-file move between existing files",
            None,
            vec![
                ("app/a.py", small),
                ("app/b.py", &moved_in),
                ("lib/c.py", &namesake),
            ],
            None,
            &[],
        ),
        (
            "moved with growth",
            None,
            vec![
                ("app/a.py", small),
                ("app/moved.py", &grown),
                ("app/b.py", other),
                ("lib/c.py", &namesake),
            ],
            None,
            &["baseline 28"],
        ),
        (
            "new homonym beside an unchanged callable",
            None,
            vec![
                ("app/a.py", &both),
                ("app/other.py", &base),
                ("app/b.py", &touched),
                ("lib/c.py", &namesake),
            ],
            None,
            &["new)"],
        ),
        (
            "scoped lint: new homonym while the modified origin outside the target keeps it",
            None,
            vec![
                ("app/a.py", &both_touched),
                ("app/b.py", other),
                ("lib/c.py", &namesake),
                ("ext/new.py", &base),
            ],
            Some("ext"),
            &["new)"],
        ),
        (
            "ambiguous origins: a fresh homonym beside a deleted unscored namesake",
            None,
            vec![
                ("app/a.py", small),
                ("app/b.py", other),
                ("pkg/fresh.py", &base),
            ],
            None,
            &["new)"],
        ),
        (
            "ambiguous move: one origin, an under-limit namesake outside the target, and an untracked homonym",
            None,
            vec![
                ("app/a.py", small),
                ("app/b.py", &sibling_small),
                ("lib/c.py", &namesake),
                ("pkg/fresh.py", &base),
            ],
            Some("pkg"),
            &["new)"],
        ),
    ];
    for (label, git_mv, files, target, expected) in rows {
        ws.run_git(&["reset", "-q", "--hard"]).unwrap();
        ws.run_git(&["clean", "-qfdx"]).unwrap();
        if let Some([from, to]) = git_mv {
            std::fs::create_dir_all(ws.path(to).parent().unwrap()).unwrap();
            ws.run_git(&["mv", from, to]).unwrap();
        }
        for (path, _) in baseline.iter().filter(|(path, _)| ws.path(path).exists()) {
            ws.remove(path);
        }
        ws.write_all(&files);
        ws.build();
        let conn = ws.open();
        let reported = |no_baseline: bool| {
            let res = run_lint_with_diff(
                &conn,
                &LintRequest {
                    target,
                    paths: None,
                    categories: Some(&[LintCategory::Syntax]),
                    rule_ids: None,
                    minimum_severity: None,
                    architecture: Some(&acdd_core::lint::ArchitectureConfig::default()),
                    workspace_root: Some(ws.root()),
                    page: &page(50, 0, None),
                },
                Some(&acdd_index::db::lint::LintDiffContext {
                    no_baseline,
                    ..Default::default()
                }),
            )
            .unwrap();
            res["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|v| v["rule_id"] == "syntax.cognitive_complexity_exceeded")
                .map(|v| {
                    let field = |key: &str| v[key].as_str().unwrap().to_owned();
                    (field("path"), field("symbol"), field("message"))
                })
                .collect::<Vec<_>>()
        };
        let ratchet = reported(false);
        let messages: Vec<_> = ratchet
            .iter()
            .map(|(.., message)| message.as_str())
            .collect();
        assert!(
            messages.len() == expected.len()
                && messages
                    .iter()
                    .zip(expected)
                    .all(|(m, needle)| m.contains(needle)),
            "{label}: {ratchet:?}"
        );
        // `--no-baseline` reports exactly the over-limit (depth 7+) callables inside the target.
        let mut expected_debt: Vec<_> = files
            .iter()
            .filter(|(path, code)| {
                code.contains(&" ".repeat(32))
                    && target.is_none_or(|t| path.starts_with(&format!("{t}/")))
            })
            .map(|(path, _)| {
                let module = path.trim_end_matches(".py").replace('/', ".");
                ((*path).to_owned(), format!("{module}.heavy"))
            })
            .collect();
        expected_debt.sort();
        let debt: Vec<_> = reported(true).into_iter().map(|(p, s, _)| (p, s)).collect();
        assert_eq!(debt, expected_debt, "{label}");
    }
}

#[test]
fn complexity_ceiling_and_fixture_baseline_files_validation_matrix() {
    let rule = |fixture: &str| {
        format!(
            "rules:\n  - id: R1\n    kind: forbid_dependency\n    from: {{ paths: [\"src/**\"] }}\n    to: {{ external_symbols: [\"std::fs\"] }}\n    examples:\n      fail:\n        - path: src/a.py\n          code: 'x = 1'\n{fixture}"
        )
    };
    let baseline = |files: &str| rule(&format!("          baseline_files:\n{files}"));
    let entry = |path: &str, code: &str| {
        format!("            - path: {path}\n              code: '{code}'\n")
    };
    let cases = [
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity_ceiling: 60\n".to_owned(),
            true,
        ),
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity_ceiling: 20\n".to_owned(),
            true,
        ),
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity: 30\n    max_cognitive_complexity_ceiling: 30\n"
                .to_owned(),
            true,
        ),
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity_ceiling: 0\n".to_owned(),
            false,
        ),
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity_ceiling: 15\n".to_owned(),
            false,
        ),
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity: 30\n    max_cognitive_complexity_ceiling: 25\n"
                .to_owned(),
            false,
        ),
        (baseline(&entry("src/a.py", "x = 0")), true),
        (baseline(&entry("../a.py", "x = 0")), false),
        (baseline(&entry("src/a.py", " ")), false),
        (
            baseline(&format!(
                "{}{}",
                entry("src/a.py", "x = 0"),
                entry("./src/a.py", "x = 1")
            )),
            false,
        ),
    ];
    for (yaml, valid) in cases {
        let loaded =
            acdd_core::config::lint_file::architecture_from_lint_yaml(&[("t.yaml", &yaml)]);
        assert_eq!(loaded.is_ok(), valid, "{yaml}");
    }
}

#[cfg(all(
    feature = "lang-rust",
    feature = "lang-typescript",
    feature = "lang-python"
))]
#[test]
fn design_depth_pass_through_and_field_leak_seam_matrix() {
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        ".acdd/lint/design_depth.yaml",
        "settings:\n  arch.design_depth.field_leak:\n    invariant: INV-DESIGN-DEPTH-LINTS\n",
    );
    ws.write(
        "crates/lib/src/lib.rs",
        r#"use std::fmt;
pub struct Meter { pub total: i32 }
pub struct Hidden { count: i32 }
fn inner(a: i32) -> i32 { a + 1 }
pub fn plain_wrapper(a: i32) -> i32 { inner(a) }
fn scaled(a: i32, k: i32) -> i32 { a * k }
pub fn rust_fixed(a: i32) -> i32 { scaled(a, 2) }
pub fn boundary_facade(a: i32) -> i32 { inner(a) }
pub fn xpkg_test_only_wrapper(a: i32) -> i32 { inner(a) }
pub fn same_pkg_tests_wrapper(a: i32) -> i32 { inner(a) }
pub fn same_pkg_example_wrapper(a: i32) -> i32 { inner(a) }
#[actix_web::get("/routed")]
pub async fn routed_wrapper(a: i32) -> i32 { inner(a) }
#[inline]
pub fn inline_wrapper(a: i32) -> i32 { inner(a) }
#[cfg(not(test))]
pub fn cfg_wrapper(a: i32) -> i32 { inner(a) }
impl fmt::Display for Meter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write_total(self, f) }
}
fn write_total(m: &Meter, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", m.total) }
pub fn bump_hidden(h: &mut Hidden) { h.count += 1; }
mod scoped { pub struct Restricted { pub(super) count: i32, pub(crate) total: i32 } }
pub fn outside(r: &mut scoped::Restricted) { r.count += 1; r.total += 1; }
mod signals {
    pub struct Signals { publisher: i32, pub (super) spaced: i32, pub/* gap */ open: i32 }
    pub fn bump_own(s: &mut Signals) { s.publisher += 1; }
}
pub fn poke(s: &mut signals::Signals) { s.spaced += 1; s.open += 1; }
mod nest {
    pub mod deep {
        pub struct Inner { pub(super) tight: i32, pub (super) gap: i32, pub(/* c */ super) noted: i32, pub(in crate::nest) path: i32, pub(crate) wide: i32 }
    }
    pub struct Outer { pub inner: deep::Inner }
    pub fn write(o: &mut Outer) { o.inner.tight += 1; o.inner.gap += 1; o.inner.noted += 1; o.inner.path += 1; o.inner.wide += 1; }
}
"#,
    );
    ws.write(
        "crates/lib/tests/wrapper.rs",
        "#[test]\nfn caller_in_tests() { assert_eq!(lib::same_pkg_tests_wrapper(1), 2); }\n",
    );
    ws.write(
        "crates/lib/examples/demo.rs",
        "fn main() { let _ = lib::same_pkg_example_wrapper(1); }\n",
    );
    ws.write(
        "crates/app/src/main.rs",
        "use lib::Meter;\nfn main() { let _ = lib::boundary_facade(1); }\nfn bump(m: &mut Meter) { m.total += 1; }\nfn lib_adapter(a: i32) -> i32 { lib::boundary_facade(a) }\n#[test]\nfn only_a_test() { let _ = lib::xpkg_test_only_wrapper(1); }\n",
    );
    ws.write(
        "crates/lib/Cargo.toml",
        "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n[dependencies]\nactix-web = \"4\"\n",
    );
    ws.write("requirements.txt", "fastapi\n");
    ws.write(
        "service.py",
        "from functools import lru_cache\nfrom fastapi import FastAPI\napp = FastAPI()\ndef py_inner(n):\n    return n + 1\n@app.get('/items')\ndef py_routed(n):\n    return py_inner(n)\ndef py_plain(n):\n    return py_inner(n)\n@lru_cache\ndef py_decorated(n):\n    return py_inner(n)\ndef py_helper(n, bias=1):\n    return n + bias\ndef py_forward_default(n):\n    return py_helper(n)\ndef py_fixed(n):\n    return py_helper(n, 2)\n",
    );
    ws.write(
        "crates/app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nlib = { path = \"../lib\" }\n",
    );
    ws.write(
        "package.json",
        r#"{"name":"one-package","version":"1.0.0"}"#,
    );
    ws.write(
        "web_src/impl.ts",
        "function inner(n: number): number { return n + 1; }\nexport function thinWrapper(n: number): number { return inner(n); }\nfunction logged(_target: object, _key: string): void {}\nexport class Svc { @logged decoratedWrapper(n: number): number { return inner(n); } }\nexport class Cell { public explicit: number = 0; implicit: number = 0; }\nexport function writeExternal(c: Cell): void { c.implicit += 1; c.explicit += 1; }\n",
    );
    ws.write(
        "web_lib/caller.ts",
        "import { thinWrapper } from '../web_src/impl';\nexport function dispatch(): number { return thinWrapper(1); }\n",
    );
    ws.write(
        "packages/leaf/package.json",
        r#"{"name":"leaf","version":"1.0.0","exports":"./index.ts"}"#,
    );
    ws.write(
        "packages/leaf/index.ts",
        "function inner(n: number): number { return n + 1; }\nexport function realBoundary(n: number): number { return inner(n); }\n",
    );
    ws.write(
        "packages/client/package.json",
        r#"{"name":"client","version":"1.0.0","dependencies":{"leaf":"workspace:*"}}"#,
    );
    ws.write(
        "packages/client/main.ts",
        "import { realBoundary } from '../leaf/index';\nexport function dispatch(): number { return realBoundary(1); }\nexport function leafAdapter(n: number): number { return realBoundary(n); }\n",
    );
    ws.build();
    let conn = ws.open();
    let lint = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &page(100, 0, None),
        },
        None,
    )
    .unwrap();
    let hit = |rule: &str, needle: &str| {
        lint["items"].as_array().unwrap().iter().any(|v| {
            v["rule_id"] == rule && v["message"].as_str().is_some_and(|m| m.contains(needle))
        })
    };
    let pt = "arch.design_depth.pass_through";
    let fl = "arch.design_depth.field_leak";
    for (rule, needle, reported) in [
        (pt, "plain_wrapper", true),
        (pt, "xpkg_test_only_wrapper", true),
        (pt, "same_pkg_tests_wrapper", true),
        (pt, "same_pkg_example_wrapper", true),
        (pt, "thinWrapper", true),
        (pt, "boundary_facade", false),
        (pt, "realBoundary", false),
        // A declared entrypoint (any category) is exempt in Rust and Python; the same shape
        // without one, and compiler or plain decorators, are not.
        (pt, "routed_wrapper", false),
        (pt, "py_routed", false),
        (pt, "py_plain", true),
        (pt, "inline_wrapper", true),
        (pt, "cfg_wrapper", true),
        (pt, "py_decorated", true),
        (pt, "decoratedWrapper", true),
        // A wrapper adapting a callee of another manifest package is exempt in Rust and
        // TypeScript; same-package wrappers (`plain_wrapper`, `thinWrapper`) are not.
        (pt, "lib_adapter", false),
        (pt, "leafAdapter", false),
        (pt, ".fmt'", false),
        // Forwarding into a delegate's omitted default fixes nothing; passing an explicit value does.
        (pt, "py_forward_default", true),
        (pt, "py_fixed", false),
        (pt, "rust_fixed", false),
        (fl, "Cell.explicit", true),
        (fl, "Cell.implicit", true),
        (fl, "Meter.total", true),
        (fl, "Restricted.count", true),
        (fl, "Restricted.total", true),
        (fl, "Signals.spaced", true),
        (fl, "Signals.open", true),
        (fl, "Signals.publisher", false),
        (fl, "Hidden.count", false),
        (fl, "Inner.tight", true),
        (fl, "Inner.gap", true),
        (fl, "Inner.noted", true),
        (fl, "Inner.path", true),
        (fl, "Inner.wide", true),
    ] {
        assert_eq!(hit(rule, needle), reported, "{rule} {needle}: {lint}");
    }
    for (name, entrypoint) in [
        ("routed_wrapper", Some("http_route")),
        ("py_routed", Some("http_route")),
        ("py_plain", None),
        ("inline_wrapper", None),
        ("cfg_wrapper", None),
        ("py_decorated", None),
    ] {
        let persisted: Option<String> = conn
            .query_row(
                "SELECT json_extract(details,'$.entrypoint') FROM nodes WHERE name=?1",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(persisted.as_deref(), entrypoint, "entrypoint of {name}");
    }
    for (field, persisted, restriction, writes) in [
        ("Signals.publisher", Some(false), None, 1),
        ("Signals.spaced", None, Some("super"), 1),
        ("Signals.open", Some(true), None, 1),
        ("Inner.tight", None, Some("super"), 1),
        ("Inner.gap", None, Some("super"), 1),
        ("Inner.noted", None, Some("super"), 1),
        ("Inner.path", None, Some("in crate::nest"), 1),
        ("Inner.wide", None, Some("crate"), 1),
    ] {
        let facts: (Option<bool>, Option<String>, i64) = conn
            .query_row(
                "SELECT json_extract(f.details, '$.is_public'), \
                 json_extract(f.details, '$.restricted_visibility'), \
                 (SELECT count(*) FROM edge_occurrences e \
                  WHERE e.dst_hash = f.node_hash AND e.kind = 'mutates') \
                 FROM nodes f WHERE f.kind = 'field' AND f.qualname LIKE '%.' || ?1",
                [field],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            facts,
            (persisted, restriction.map(str::to_owned), writes),
            "persisted visibility and Mutates edges of {field}"
        );
    }
}

#[cfg(feature = "lang-python")]
#[test]
fn settings_overrides_and_disabled_repository_rules_reach_lint_catalog_and_eval() {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;
    use acdd_index::db::lint::{eval_rules, rule_catalog, RuleEvalRequest};

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    let mut nested = String::from("def nested(items):\n    total = 0\n");
    for i in 0..7 {
        nested.push_str(&format!("{}if items:\n", "    ".repeat(i + 1)));
    }
    nested.push_str(&format!(
        "{}total += 1\n    return total\n",
        "    ".repeat(8)
    ));
    ws.write("app/nested.py", &nested);
    ws.write("app/forbidden.py", "def f():\n    forbidden()\n");
    ws.build();
    let conn = ws.open();

    let reader = acdd_index::db::CodeMapReader::open(&ws.db(), ws.root()).unwrap();
    let cognitive = "syntax.cognitive_complexity_exceeded";
    let repo_rule = |enabled: bool| {
        format!("rules:\n  - id: ARCH-NO-FORBIDDEN\n    enabled: {enabled}\n    kind: ast_pattern\n    from: {{ paths: [\"app/**\"], languages: [\"python\"] }}\n    ast_pattern: \"forbidden()\"\n    examples:\n      fail:\n        - path: app/x.py\n          code: \"forbidden()\\n\"\n")
    };
    let raised = format!("settings:\n  {cognitive}:\n    max_cognitive_complexity: 40\n");
    let off = format!("settings:\n  {cognitive}:\n    enabled: false\n");
    // (label, lint yaml, cognitive finding expected, repository rule finding expected)
    let cases = [
        ("defaults", repo_rule(true), true, true),
        (
            "limit_raised",
            format!("{raised}{}", repo_rule(true)),
            false,
            true,
        ),
        (
            "rule_disabled",
            format!("{off}{}", repo_rule(true)),
            false,
            true,
        ),
        ("repository_rule_disabled", repo_rule(false), true, false),
    ];
    for (label, yaml, cognitive_expected, repo_expected) in cases {
        let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
        let res = run_lint_with_diff(
            &conn,
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(&[LintCategory::Syntax, LintCategory::Arch]),
                rule_ids: None,
                minimum_severity: None,
                architecture: Some(&arch),
                workspace_root: Some(ws.root()),
                page: &page(100, 0, None),
            },
            None,
        )
        .unwrap();
        let reported = |id: &str| {
            res["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["rule_id"] == id)
        };
        assert_eq!(reported(cognitive), cognitive_expected, "{label}: {res}");
        assert_eq!(
            reported("ARCH-NO-FORBIDDEN"),
            repo_expected,
            "{label}: {res}"
        );

        let catalog = rule_catalog(Some(&reader), Some(&arch), None, None, None).unwrap();
        let active = |id: &str| catalog.rules.iter().any(|r| r.id == id);
        let disabled = |id: &str| catalog.disabled_rules.iter().any(|d| d.id == id);
        assert_eq!(
            active(cognitive),
            cognitive_expected || label == "limit_raised",
            "{label}"
        );
        assert_eq!(disabled(cognitive), label == "rule_disabled", "{label}");
        assert_eq!(active("ARCH-NO-FORBIDDEN"), repo_expected, "{label}");
        assert_eq!(disabled("ARCH-NO-FORBIDDEN"), !repo_expected, "{label}");

        let eval = eval_rules(&RuleEvalRequest {
            reader: None,
            architecture: Some(&arch),
            rule_ids: Some(&repository_rule_ids(&arch)),
            link_fn: acdd_index::linker::link_compact_with_typed_registry,
        })
        .unwrap();
        assert_eq!(
            eval["summary"]["rules_evaluated"],
            u64::from(repo_expected),
            "{label}: {eval}"
        );
        assert_eq!(eval["summary"]["errors"], 0, "{label}: {eval}");
        // The built-in rule's embedded examples follow its resolved settings; a disabled rule has none evaluated.
        let cognitive_eval = eval_rules(&RuleEvalRequest {
            reader: None,
            architecture: Some(&arch),
            rule_ids: Some(&[cognitive.to_owned()]),
            link_fn: acdd_index::linker::link_compact_with_typed_registry,
        })
        .unwrap();
        assert_eq!(
            cognitive_eval["summary"]["errors"], 0,
            "{label}: {cognitive_eval}"
        );
        assert_eq!(
            cognitive_eval["summary"]["rules_evaluated"],
            u64::from(label != "rule_disabled"),
            "{label}: {cognitive_eval}"
        );
    }

    // The catalog shows effective values and the declaring file for overrides, defaults without a source.
    let setting = |yaml: &str, name: &str| {
        let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
        let catalog = rule_catalog(None, Some(&arch), None, None, None).unwrap();
        let entry = catalog.rules.iter().find(|r| r.id == cognitive).unwrap();
        entry
            .settings
            .iter()
            .find(|s| s.name == name)
            .map(|s| (s.value.clone(), s.source.clone()))
    };
    assert_eq!(
        setting("", "max_cognitive_complexity"),
        Some((json!(20), None))
    );
    assert_eq!(
        setting(&raised, "max_cognitive_complexity"),
        Some((json!(40), Some("t.yaml".to_owned())))
    );
}

#[test]
fn selector_fact_predicates_validate_fail_closed_and_select_through_real_producers_matrix() {
    use acdd_core::config::lint_file::{architecture_from_lint_yaml, validate_lint_file_yaml};
    use acdd_core::contracts::facts::{
        EdgeKind, EntrypointCategory, NodeDetailKey, NodeKind, TestRole, Visibility,
    };
    use acdd_index::db::lint::{eval_rules, RuleEvalRequest};

    let rule = |top: &str, from: &str| {
        format!("rules:\n  - id: R1\n    kind: forbid_dependency\n    {top}\n    from: {{ {from} }}\n    to: {{ symbols: [\"callee\"] }}\n")
    };
    // 1. Unknown values fail closed, listing the valid ones, through every ingress that owns selector parsing.
    let vocabularies: [(&str, Vec<&str>); 6] = [
        (
            "node_kinds",
            NodeKind::ALL.iter().map(|v| v.as_str()).collect(),
        ),
        (
            "visibility",
            Visibility::ALL.iter().map(|v| v.as_str()).collect(),
        ),
        (
            "test_roles",
            TestRole::ALL.iter().map(|v| v.as_str()).collect(),
        ),
        (
            "entrypoint_categories",
            EntrypointCategory::ALL.iter().map(|v| v.as_str()).collect(),
        ),
        (
            "details_keys",
            NodeDetailKey::ALL.iter().map(|v| v.as_str()).collect(),
        ),
        (
            "edge_kinds",
            EdgeKind::ALL.iter().map(|v| v.as_str()).collect(),
        ),
    ];
    let ws = Workspace::new();
    for (key, valid) in &vocabularies {
        let yaml = if *key == "edge_kinds" {
            rule("edge_kinds: [bogus_value]", "paths: [\"src/**\"]")
        } else {
            rule("", &format!("paths: [\"src/**\"], {key}: [bogus_value]"))
        };
        let errors = [
            architecture_from_lint_yaml(&[("t.yaml", &yaml)])
                .unwrap_err()
                .to_string(),
            validate_lint_file_yaml("t.yaml", &yaml)
                .unwrap_err()
                .to_string(),
        ];
        for message in errors {
            assert!(message.contains("bogus_value"), "{key}: {message}");
            assert!(
                valid.iter().all(|name| message.contains(name)),
                "{key}: {message}"
            );
        }
        assert!(validate_lint_file_yaml("t.yaml", &rule("", "paths: [\"src/**\"]")).is_ok());
    }
    // A selector with only the new predicates is a valid, non-empty selector.
    for (key, valid) in &vocabularies[..5] {
        let yaml = rule("", &format!("{key}: [{}]", valid[0]));
        validate_lint_file_yaml("t.yaml", &yaml).unwrap();
    }
    // Wire names are case-sensitive, and an empty list is no positive criterion.
    for from in ["details_keys: [Async]", "details_keys: []"] {
        validate_lint_file_yaml("t.yaml", &rule("", from)).unwrap_err();
    }
    // acdd-rule documentation blocks decode through the same selector type.
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("src/app.py", "def callee():\n    return 1\n");
    ws.write(
        "docs/rules.md",
        "# Rules\n\n```acdd-rule\nid: DOC-BAD\nkind: forbid_dependency\nfrom: { node_kinds: [bogus_value] }\nto: { symbols: [callee] }\n```\n\n```acdd-rule\nid: DOC-BAD-KEY\nkind: forbid_dependency\nfrom: { details_keys: [bogus_key] }\nto: { symbols: [callee] }\n```\n",
    );
    ws.build();
    let conn = ws.open();
    let lint = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Docs]),
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &page(50, 0, None),
        },
        None,
    )
    .unwrap();
    let message = lint["items"].to_string();
    assert!(
        message.contains("docs.stored_error")
            && message.contains("bogus_value")
            && message.contains("bogus_key")
            && message.contains("`function`"),
        "{message}"
    );

    // 2. Each predicate selects exactly the intended facts emitted by the real producers.
    let py = "def callee():\n    return 1\n\ndef _hidden():\n    return callee()\n\ndef shown():\n    return callee()\n\nclass K:\n    def m(self):\n        return callee()\n";
    let py_no_class = py.split("\nclass K").next().unwrap();
    let py_public_only = "def callee():\n    return 1\n\ndef shown():\n    return callee()\n";
    let py_private_only = "def callee():\n    return 1\n\ndef _hidden():\n    return callee()\n";
    let tests_helper = "def callee():\n    return 1\n\ndef helper():\n    return callee()\n";
    let tests_case = "def callee():\n    return 1\n\ndef test_case_fn():\n    return callee()\n";
    let rust_main = "fn helper() {}\nfn main() { helper(); }\nfn other() { helper(); }\n";
    let rust_other = "fn helper() {}\nfn main() {}\nfn other() { helper(); }\n";
    let fastapi_plain = "from fastapi import FastAPI\napp = FastAPI()\n\ndef helper():\n    return 1\n\ndef hello():\n    return helper()\n";
    let fastapi_registered = fastapi_plain.replace("def hello", "@app.get(\"/hello\")\ndef hello");
    let fastapi_registered = fastapi_registered.as_str();
    let py_async = "def callee():\n    return 1\n\nasync def shown():\n    return callee()\n";
    let rust_decorated = "fn helper() {}\n#[inline]\nfn m() { helper(); }\n";
    let rust_plain = "fn helper() {}\nfn m() { helper(); }\n";
    let rust_semantic = "fn helper() {}\nfn m(x: u32) { let x = 2; helper(); }\n";
    let rust_wild = "fn helper() {}\nfn m(_: i32) { helper(); }\n";
    // (selector, path, fail source, pass source): the pass source differs only in the selected fact.
    let rows = [
        ("node_kinds: [method]", "src/app.py", py, py_no_class),
        (
            "visibility: [private]",
            "src/app.py",
            py_private_only,
            py_public_only,
        ),
        (
            "visibility: [public]",
            "src/app.py",
            py_public_only,
            py_private_only,
        ),
        (
            "test_roles: [test_helper]",
            "tests/test_app.py",
            tests_helper,
            tests_case,
        ),
        (
            "test_roles: [test_case]",
            "tests/test_app.py",
            tests_case,
            tests_helper,
        ),
        (
            "entrypoint_categories: [main]",
            "src/main.rs",
            rust_main,
            rust_other,
        ),
        // Registration-derived category: the persisted index projects it from the `handles` edge.
        (
            "entrypoint_categories: [http_route]",
            "src/app.py",
            fastapi_registered,
            fastapi_plain,
        ),
        // Persisted details keys: present keys match, stripped values (`async: false`) and absent keys do not.
        ("details_keys: [async]", "src/app.py", py_async, py_no_class),
        (
            "details_keys: [decorators, async]",
            "src/lib.rs",
            rust_decorated,
            rust_plain,
        ),
        (
            "details_keys: [entrypoint]",
            "src/main.rs",
            rust_main,
            rust_other,
        ),
        // Typed semantic keys persist with the node, so each selects a typed, shadowing caller.
        (
            "details_keys: [bindings]",
            "src/lib.rs",
            rust_semantic,
            rust_wild,
        ),
        (
            "details_keys: [rebindings]",
            "src/lib.rs",
            rust_semantic,
            rust_wild,
        ),
        (
            "details_keys: [param_types]",
            "src/lib.rs",
            rust_wild,
            rust_plain,
        ),
    ];
    let mut yaml = String::from("rules:\n");
    for (i, (selector, path, fail, pass)) in rows.iter().enumerate() {
        let indent = |code: &str| {
            code.lines()
                .map(|l| format!("            {l}\n"))
                .collect::<String>()
        };
        yaml.push_str(&format!("  - id: SEL-{i}\n    kind: forbid_dependency\n    include_tests: true\n    from: {{ paths: [\"src/**\", \"tests/**\"], {selector} }}\n    to: {{ symbols: [\"callee\", \"helper\"] }}\n    examples:\n      fail:\n        - path: {path}\n          code: |\n{}      pass:\n        - path: {path}\n          code: |\n{}", indent(fail), indent(pass)));
    }
    yaml.push_str("  - id: SEL-EXT\n    kind: forbid_dependency\n    from: { paths: [\"src/**\"], node_kinds: [method] }\n    to: { external_symbols: [\"std::fs\"] }\n    examples:\n      fail:\n        - path: src/io.rs\n          code: \"struct S;\\nimpl S { fn m(&self) { let _ = std::fs::read(\\\"a\\\"); } }\\n\"\n      pass:\n        - path: src/io.rs\n          code: \"fn f() { let _ = std::fs::read(\\\"a\\\"); }\\n\"\n");
    // must_implement applies the whole target selector: an unresolved trait satisfies a name-only target, never one with details_keys.
    let unresolved_impl = "pub struct Candidate;\nimpl Needed for Candidate {}\n";
    for (id, target, side) in [
        ("MI-NAME", "symbols: [Needed]", "pass"),
        (
            "MI-KEYS",
            "symbols: [Needed], details_keys: [async]",
            "fail",
        ),
    ] {
        yaml.push_str(&format!("  - id: {id}\n    kind: must_implement\n    from: {{ paths: [\"src/**\"] }}\n    to: {{ {target} }}\n    examples:\n      {side}:\n        - path: src/lib.rs\n          code: {unresolved_impl:?}\n"));
    }
    // Both qualified spellings select the same module-qualified target through SymbolSelector.
    let qualified = "mod api { pub fn Foo() {} }\npub fn caller() { api::Foo(); }\n";
    for (id, symbol) in [("SYM-DOT", "api.Foo"), ("SYM-PATH", "api::Foo")] {
        yaml.push_str(&format!("  - id: {id}\n    kind: forbid_dependency\n    from: {{ paths: [\"src/**\"] }}\n    to: {{ symbols: [\"{symbol}\"] }}\n    examples:\n      fail:\n        - path: src/suffix.rs\n          code: {qualified:?}\n"));
    }
    // doc_integrity honors node facts: a document file has no function node, so that selector claims nothing.
    let doc = "# Arch\n> - INV-UNENFORCED-EVAL: rule without executable backing.\n";
    for (id, selector, side) in [
        ("SEL-DOC-DOCUMENT", "node_kinds: [document]", "fail"),
        ("SEL-DOC-FUNCTION", "node_kinds: [function]", "pass"),
        ("SEL-DOC-KEYS", "details_keys: [async]", "pass"),
    ] {
        yaml.push_str(&format!("  - id: {id}\n    severity: error\n    kind: doc_integrity\n    from: {{ paths: [\"docs/**\"], {selector} }}\n    examples:\n      {side}:\n        - path: docs/arch.md\n          code: {doc:?}\n"));
    }
    let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
    let eval = eval_rules(&RuleEvalRequest {
        reader: None,
        architecture: Some(&arch),
        rule_ids: Some(&repository_rule_ids(&arch)),
        link_fn: acdd_index::linker::link_compact_with_typed_registry,
    })
    .unwrap();
    assert_eq!(
        eval["summary"]["fixtures_total"],
        2 * rows.len() + 9,
        "{eval:#}"
    );
    assert_eq!(
        eval["summary"]["fixtures_passed"],
        2 * rows.len() + 9,
        "{eval:#}"
    );
}

/// Stored `nodes.details` with a blank (null, "", [], {}) typed semantic value never selects `details_keys`; a
/// populated control does. The real extractors cannot emit these raw values, so the rows are written to storage.
#[test]
fn persisted_lint_ignores_blank_typed_semantic_values_in_stored_details() {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;
    let blanks = [
        ("raw_null", "null"),
        ("raw_empty_str", "\"\""),
        ("raw_empty_list", "[]"),
        ("raw_empty_map", "{}"),
    ];
    let control = r#"{"bindings":["v"],"rebindings":["v"],"param_types":{"x":"u32"}}"#;
    let callees: Vec<String> = blanks
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .chain(["raw_value".to_owned()])
        .collect();
    let raw = callees
        .iter()
        .map(|name| format!("pub fn {name}() {{}}\n"))
        .collect::<String>();
    let user = callees
        .iter()
        .map(|name| format!("    crate::raw::{name}();\n"))
        .collect::<String>();
    let ws = Workspace::with_files(&[
        ("src/lib.rs", "pub mod raw;\npub mod user;\n"),
        ("src/raw.rs", raw.as_str()),
        (
            "src/user.rs",
            format!("pub fn user() {{\n{user}}}\n").as_str(),
        ),
    ]);
    ws.build();
    let conn = rusqlite::Connection::open(ws.db()).unwrap();
    for (name, blank) in blanks {
        let details =
            format!(r#"{{"bindings":{blank},"rebindings":{blank},"param_types":{blank}}}"#);
        conn.execute(
            "UPDATE nodes SET details=?1 WHERE name=?2",
            [details.as_str(), name],
        )
        .unwrap();
    }
    conn.execute(
        "UPDATE nodes SET details=?1 WHERE name='raw_value'",
        [control],
    )
    .unwrap();
    let mut yaml = String::from("rules:\n");
    for key in ["bindings", "rebindings", "param_types"] {
        for name in &callees {
            yaml.push_str(&format!("  - id: RAW-{key}-{name}\n    kind: forbid_dependency\n    from: {{ paths: [\"src/user.rs\"] }}\n    to: {{ symbols: [{name}], details_keys: [{key}] }}\n"));
        }
    }
    let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
    let lint = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&arch),
            workspace_root: Some(ws.root()),
            page: &page(100, 0, None),
        },
        None,
    )
    .unwrap();
    let hits: BTreeSet<&str> = lint["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["rule_id"].as_str())
        .filter(|id| id.starts_with("RAW-"))
        .collect();
    let expected: BTreeSet<String> = ["bindings", "rebindings", "param_types"]
        .iter()
        .map(|key| format!("RAW-{key}-raw_value"))
        .collect();
    assert_eq!(
        hits,
        expected.iter().map(String::as_str).collect::<BTreeSet<_>>(),
        "{lint:#}"
    );
}

#[cfg(all(
    feature = "lang-rust",
    feature = "lang-python",
    feature = "lang-typescript"
))]
#[test]
fn ast_pattern_combinators_and_node_scope_match_exact_spans_across_languages_matrix() {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;
    use acdd_index::db::lint::{eval_rules, RuleEvalRequest};

    let call = |line: u64, text: &str| (line, text.to_owned());
    let (any, bar, foo) = ("['foo($$$)', 'bar($$$)']", "'bar($$$)'", "'foo($$$)'");
    // (rule id, combinator, expected (line, matched text)) over `foo(); bar()` and `foo(bar())`.
    let combinators = [
        (
            "ANY",
            "{ any_of: ['foo($$$)', 'bar($$$)', 'foo($$$)'] }".to_owned(),
            vec![
                call(1, "foo()"),
                call(1, "bar()"),
                call(2, "foo(bar())"),
                call(2, "bar()"),
            ],
        ),
        (
            "NOT",
            format!("{{ any_of: {any}, not: {bar} }}"),
            vec![call(1, "foo()"), call(2, "foo(bar())")],
        ),
        (
            "INSIDE",
            format!("{{ pattern: {bar}, inside: {foo} }}"),
            vec![call(2, "bar()")],
        ),
        (
            "HAS",
            format!("{{ pattern: {foo}, has: {bar} }}"),
            vec![call(2, "foo(bar())")],
        ),
        (
            "ALL",
            format!("{{ any_of: {any}, not: {bar}, has: {bar} }}"),
            vec![call(2, "foo(bar())")],
        ),
        (
            "NESTED",
            format!("{{ pattern: {bar}, inside: {{ pattern: {foo}, has: {bar} }} }}"),
            vec![call(2, "bar()")],
        ),
    ];
    let langs = [
        ("rust", "rs", "fn a() { foo(); bar(); }\nfn b() { foo(bar()); }\n", "fn target() {\n    foo();\n}\nfn other() {\n    foo();\n}\n#[cfg(test)]\nmod tests {\n    fn target() {\n        foo();\n    }\n}\n"),
        ("python", "py", "def a(): foo(); bar()\ndef b(): foo(bar())\n", "def target():\n    foo()\ndef other():\n    foo()\n"),
        ("typescript", "ts", "function a() { foo(); bar(); }\nfunction b() { foo(bar()); }\n", "function target() {\n  foo();\n}\nfunction other() {\n  foo();\n}\n"),
    ];
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    let mut yaml = String::from("rules:\n");
    for (lang, ext, combo_src, scoped_src) in langs {
        let (p, s) = match lang {
            "rust" => ("fn ", "() { foo(); }"),
            "python" => ("def ", "(): foo()"),
            _ => ("function ", "() { foo(); }"),
        };
        let (fail, pass) = (format!("{p}target{s}\n"), format!("{p}other{s}\n"));
        ws.write(format!("src/combo_{ext}/m.{ext}"), combo_src);
        ws.write(format!("src/scoped_{ext}/m.{ext}"), scoped_src);
        for (name, pattern, _) in &combinators {
            yaml.push_str(&format!("  - id: {name}-{lang}\n    kind: ast_pattern\n    from: {{ paths: [\"src/combo_{ext}/**\"], languages: [\"{lang}\"] }}\n    ast_pattern: {pattern}\n"));
        }
        let scoped_ids = if lang == "rust" {
            vec![("SCOPED", false), ("TESTS", true)]
        } else {
            vec![("SCOPED", false)]
        };
        for (id, include_tests) in scoped_ids {
            yaml.push_str(&format!("  - id: {id}-{lang}\n    kind: ast_pattern\n    include_tests: {include_tests}\n    from: {{ paths: [\"src/scoped_{ext}/**\"], languages: [\"{lang}\"], symbols: [target], node_kinds: [function] }}\n    ast_pattern: 'foo($$$)'\n    examples:\n      fail:\n        - path: src/scoped_{ext}/x.{ext}\n          code: {fail:?}\n      pass:\n        - path: src/scoped_{ext}/y.{ext}\n          code: {pass:?}\n"));
        }
    }
    ws.write(
        "src/scoped_rs/multi.rs",
        "fn target() {} fn other() { foo(\n1); }\n",
    );
    ws.write(".acdd/lint/t.yaml", &yaml);
    ws.build();
    let conn = ws.open();
    let res = run_lint_with_diff(
        &conn,
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
            workspace_root: Some(ws.root()),
            page: &page(100, 0, None),
        },
        None,
    )
    .unwrap();
    let hits = |rule: &str| -> Vec<(u64, String)> {
        let text = |m: &str| m.split('`').nth(1).unwrap_or_default().to_owned();
        let mut found: Vec<_> = res["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["rule_id"] == rule)
            .map(|v| {
                (
                    v["line"].as_u64().unwrap(),
                    text(v["message"].as_str().unwrap()),
                )
            })
            .collect();
        found.sort();
        found
    };
    for (lang, ..) in langs {
        for (name, _, want) in &combinators {
            let mut want = want.clone();
            want.sort();
            assert_eq!(hits(&format!("{name}-{lang}")), want, "{name}-{lang}");
        }
        assert_eq!(
            hits(&format!("SCOPED-{lang}")),
            vec![call(2, "foo()")],
            "{lang}: {res}"
        );
    }
    assert_eq!(
        hits("TESTS-rust"),
        vec![call(2, "foo()"), call(10, "foo()")],
        "{res}"
    );

    let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
    let eval = eval_rules(&RuleEvalRequest {
        reader: None,
        architecture: Some(&arch),
        rule_ids: Some(&repository_rule_ids(&arch)),
        link_fn: acdd_index::linker::link_compact_with_typed_registry,
    })
    .unwrap();
    assert_eq!(eval["summary"]["fixtures_total"], 8, "{eval}");
    assert_eq!(eval["summary"]["errors"], 0, "{eval}");
}

#[cfg(feature = "lang-rust")]
#[test]
fn ast_pattern_strict_limits_fail_closed_on_every_leaf_and_plain_strings_keep_catalog_shape() {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;
    use acdd_index::db::lint::rule_catalog;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        "src/big.rs",
        &format!("fn big() {{\n{}    g();\n}}\n", "    f();\n".repeat(10_001)),
    );
    ws.build();
    let conn = ws.open();
    // (label, ast_pattern, strict lint must fail closed naming the rule and file)
    let cases = [
        ("plain_string", "'g($$$)'", false),
        ("plain_leaf_limit", "'f($$$)'", true),
        (
            "not_leaf_limit",
            "{ pattern: 'g($$$)', not: 'f($$$)' }",
            true,
        ),
        (
            "inside_leaf_limit",
            "{ pattern: 'g($$$)', inside: 'f($$$)' }",
            true,
        ),
        (
            "has_leaf_limit",
            "{ pattern: 'g($$$)', has: 'f($$$)' }",
            true,
        ),
        (
            "any_of_leaf_limit",
            "{ any_of: ['g($$$)', 'f($$$)'] }",
            true,
        ),
        ("uncompilable_leaf", "{ any_of: ['g($$$)', '((('] }", true),
    ];
    for (label, pattern, fails) in cases {
        let yaml = format!("rules:\n  - id: R-{label}\n    kind: ast_pattern\n    from: {{ paths: [\"src/**\"], languages: [rust] }}\n    ast_pattern: {pattern}\n");
        let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
        let outcome = run_lint_with_diff(
            &conn,
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(&[LintCategory::Arch]),
                rule_ids: None,
                minimum_severity: None,
                architecture: Some(&arch),
                workspace_root: Some(ws.root()),
                page: &page(100, 0, None),
            },
            None,
        );
        assert_eq!(outcome.is_err(), fails, "{label}: {outcome:?}");
        if fails {
            let err = outcome.unwrap_err().to_string();
            assert!(
                err.contains(&format!("R-{label}")) && err.contains("src/big.rs"),
                "{label}: {err}"
            );
        }
        let catalog = rule_catalog(None, Some(&arch), None, None, None).unwrap();
        let shown = &catalog
            .rules
            .iter()
            .find(|r| r.id == format!("R-{label}"))
            .unwrap()
            .selectors;
        let expected = serde_yaml::from_str::<serde_json::Value>(pattern).unwrap();
        assert_eq!(shown.as_ref().unwrap()["ast_pattern"], expected, "{label}");
    }
}

#[cfg(feature = "lang-typescript")]
#[test]
fn ast_pattern_strict_grammar_compile_failure_names_rule_and_file() {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("src/a.ts", "foo(1);\n");
    ws.write("src/b.tsx", "foo(1);\n");
    ws.build();
    let yaml = "rules:\n  - id: TS-BAD\n    kind: ast_pattern\n    from: { paths: [\"src/*\"], languages: [typescript] }\n    ast_pattern: { any_of: ['foo($$$)', '<Foo>bar'] }\n";
    let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
    let err = run_lint_with_diff(
        &ws.open(),
        &LintRequest {
            target: None,
            paths: None,
            categories: Some(&[LintCategory::Arch]),
            rule_ids: None,
            minimum_severity: None,
            architecture: Some(&arch),
            workspace_root: Some(ws.root()),
            page: &page(100, 0, None),
        },
        None,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("TS-BAD") && err.contains("src/b.tsx"), "{err}");
}

#[test]
fn malformed_ast_pattern_shapes_report_rule_id_and_field_in_lint_files_and_acdd_rule_blocks() {
    use acdd_core::config::lint_file::validate_lint_file_yaml;

    let deep_path = format!(
        "ast_pattern{} nests combinators deeper than 16 levels",
        ".not".repeat(16)
    );
    let deep = (0..16).fold("{ pattern: x }".to_owned(), |inner, _| {
        format!("{{ pattern: x, not: {inner} }}")
    });
    // (ast_pattern YAML, diagnostic fragment, exact lint-file and fenced-block messages for the parser-level row, which names no rule id)
    let rows = vec![
        (
            "42",
            "ast_pattern must be a pattern string or an object",
            None,
        ),
        (
            "{ pattern: 7 }",
            "ast_pattern.pattern must be a string",
            None,
        ),
        (
            "{ any_of: 'foo()' }",
            "ast_pattern.any_of must be a list",
            None,
        ),
        (
            "{ pattern: 'foo()', not: 42 }",
            "ast_pattern.not must be a pattern string or an object",
            None,
        ),
        (
            "{ any_of: ['a'], pattern: null }",
            "ast_pattern.pattern must not be null",
            None,
        ),
        (
            "{ pattern: 'a', any_of: null }",
            "ast_pattern.any_of must not be null",
            None,
        ),
        (
            "{ pattern: 'a', not: null }",
            "ast_pattern.not must not be null",
            None,
        ),
        (
            "{ pattern: 'a', inside: null }",
            "ast_pattern.inside must not be null",
            None,
        ),
        (
            "{ any_of: ['a', { pattern: 'b', has: null }] }",
            "ast_pattern.any_of[1].has must not be null",
            None,
        ),
        ("'   '", "ast_pattern must not be an empty pattern", None),
        (
            "{ any_of: ['foo()', { pattern: 'bar()', not: { pattern: '  ' } }] }",
            "ast_pattern.any_of[1].not.pattern must not be empty",
            None,
        ),
        (
            "{ any_of: ['foo()', { pattern: 'bar()', not: { any_of: [] } }] }",
            "ast_pattern.any_of[1].not.any_of must not be empty",
            None,
        ),
        (
            "{ any_of: ['foo()', { has: 'bar()' }] }",
            "ast_pattern.any_of[1] requires 'pattern' or a non-empty 'any_of'",
            None,
        ),
        (
            "{ pattern: 'a', any_of: ['b'] }",
            "ast_pattern sets both 'pattern' and 'any_of'",
            None,
        ),
        (
            "{ pattern: 'foo()', inside: { bogus: 'bar()' } }",
            "ast_pattern.inside.bogus is an unknown field",
            None,
        ),
        (
            "{ pattern: 'foo()', inside: { ? [bogus, nested] : 'bar()' } }",
            "ast_pattern.inside keys must be strings",
            None,
        ),
        (
            "{ pattern: 'foo()', inside: { !key pattern: 'bar()' } }",
            "ast_pattern.inside keys must be strings",
            None,
        ),
        (
            "{ pattern: 'foo()', inside: !pattern 'bar()' }",
            "ast_pattern.inside must be a pattern string or an object",
            None,
        ),
        (deep.as_str(), deep_path.as_str(), None),
        (
            "{ pattern: 'foo()', inside: { pattern: 'bar()', pattern: 'baz()' } }",
            "ast_pattern.inside: duplicate entry with key \"pattern\" at line",
            Some((
                "invalid lint file 't.yaml': rules[0].ast_pattern.inside: duplicate entry with key \"pattern\" at line 5 column 46",
                "invalid acdd-rule YAML: ast_pattern.inside: duplicate entry with key \"pattern\" at line 4 column 42",
            )),
        ),
    ];
    let zones = BTreeSet::new();
    for (pattern, expected, exact) in rows {
        let yaml = format!("rules:\n  - id: R-SHAPE\n    kind: ast_pattern\n    from: {{ paths: [\"src/**\"] }}\n    ast_pattern: {pattern}\n");
        let lint_err = validate_lint_file_yaml("t.yaml", &yaml)
            .unwrap_err()
            .to_string();
        let doc = format!("# Rules\n\n```acdd-rule\nid: R-SHAPE\nkind: ast_pattern\nfrom: {{ paths: [\"src/**\"] }}\nast_pattern: {pattern}\n```\n");
        let extracted =
            docs::extract_with_details_with_zones("docs/r.md", &doc, 0.0, &[], Some(&zones))
                .unwrap();
        let block_errors = &extracted[0].1["arch_rule_errors"];
        let block_err = block_errors
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["message"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            lint_err.contains(expected),
            "lint file {pattern}: {lint_err}"
        );
        assert!(
            block_err.contains(expected),
            "acdd-rule {pattern}: {block_err}"
        );
        match exact {
            // Parser-level rejection happens before the rule id exists: exact source locations.
            Some((lint_location, block_location)) => {
                assert!(lint_err.contains(lint_location), "{lint_err}");
                assert!(block_err.contains(block_location), "{block_err}");
                assert_eq!(block_errors[0]["line"], 3, "{block_err}");
            }
            None => {
                assert!(lint_err.contains("rule 'R-SHAPE'"), "{lint_err}");
                assert!(block_err.contains("rule 'R-SHAPE'"), "{block_err}");
            }
        }
    }
}

/// Evaluates the examples of the rules `ids` declared in `yaml` without a code map.
fn eval_declared(yaml: &str, ids: &[&str]) -> Value {
    let arch =
        acdd_core::config::lint_file::architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
    let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
    acdd_index::db::lint::eval_rules(&acdd_index::db::lint::RuleEvalRequest {
        reader: None,
        architecture: Some(&arch),
        rule_ids: Some(&ids),
        link_fn: acdd_index::linker::link_compact_with_typed_registry,
    })
    .unwrap()
}

/// Every built-in rule has exactly one evaluator in the registry: a declared example of each runs on the in-memory
/// fixture index, and the examples of each rule family fail, pass, and skip as declared.
#[cfg(feature = "lang-python")]
#[test]
fn declared_builtin_examples_run_through_one_registry_for_every_rule_and_family_matrix() {
    use acdd_core::lint::BuiltinRuleId;

    for &id in BuiltinRuleId::ALL {
        let options = match id {
            BuiltinRuleId::SyntaxFileProdLinesExceeded => {
                "    enabled: true\n    max_file_prod_lines: 100\n"
            }
            BuiltinRuleId::DeadTailsUnusedPublicApi => "    enabled: true\n",
            _ => "",
        };
        let yaml = format!("settings:\n  {id}:\n{options}    examples:\n      pass:\n        - {{ path: app/ok.py, code: \"x = 1\\n\" }}\n");
        let eval = eval_declared(&yaml, &[id.as_str()]);
        assert_eq!(eval["summary"]["errors"], 0, "{id}: {eval}");
        assert!(
            eval["items"].as_array().unwrap().iter().any(|item| {
                item["rule_id"] == id.as_str() && item["paths"] == json!(["app/ok.py"])
            }),
            "{id}: {eval}"
        );
    }

    let file = |path: &str, code: &str| json!({ "path": path, "code": code });
    let clone = |name: &str| {
        format!("def {name}(x):\n    a = x + 1\n    b = a * 2\n    c = b - 3\n    d = c / 4\n    e = d + 5\n    return e\n")
    };
    let shared_block = |name: &str, own: &str| {
        format!("def {name}(v):\n    {own}    a = v + 1\n    b = a * 2\n    c = b - 3\n    d = c / 4\n    e = d + 5\n    f = e % 6\n    return f\n")
    };
    let tests = [
        file("tests/test_a.py", "class Record:\n    pass\n"),
        file("tests/test_b.py", "class Record:\n    pass\n"),
    ];
    let assertion = |code: &str| {
        json!({
            "files": [file("tests/test_a.py", code)],
            "baseline_files": [file("tests/test_a.py", "def test_a():\n    assert 1 == 1\n")],
        })
    };
    // (rule, fail, pass, skip) examples per rule family: graph, dead tails, clones, diff baseline, docs, syntax.
    let families = [
        (
            "cycles.scc",
            vec![
                json!({ "files": [file("app/a.py", "from app.b import pb\ndef pa():\n    return pb()\n"), file("app/b.py", "from app.a import pa\ndef pb():\n    return pa()\n")] }),
            ],
            vec![
                json!({ "files": [file("app/a.py", "from app.b import pb\ndef pa():\n    return pb()\n"), file("app/b.py", "def pb():\n    return 1\n")] }),
            ],
            vec![],
        ),
        (
            "dead_tails.unreachable",
            vec![
                json!({ "files": [file("app/m.py", "def unused_helper():\n    x = 1\n    y = 2\n    return x + y\n")] }),
            ],
            vec![],
            vec![],
        ),
        (
            "duplicates.exact",
            vec![
                json!({ "files": [file("app/a.py", &clone("one")), file("app/b.py", &clone("two"))] }),
            ],
            vec![json!({ "files": [file("app/a.py", &clone("one"))] })],
            vec![],
        ),
        (
            "duplicates.block",
            vec![
                json!({ "files": [file("app/a.py", &shared_block("one", "x = 1\n    y = 2\n")), file("app/b.py", &shared_block("two", "p = 'q'\n    r = 's'\n"))] }),
            ],
            vec![
                json!({ "files": [file("app/a.py", &shared_block("one", "x = 1\n    y = 2\n"))] }),
            ],
            vec![],
        ),
        (
            "syntax.weakened_assertion",
            vec![assertion("def test_a():\n    pass\n")],
            vec![assertion("def test_a():\n    assert 1 == 1\n")],
            vec![],
        ),
        (
            "docs.duplicate_invariant",
            vec![
                json!({ "files": [file("docs/a.md", "# A\n- INV-ONE: first.\n"), file("docs/b.md", "# B\n- INV-ONE: second.\n")] }),
            ],
            vec![json!({ "files": [file("docs/a.md", "# A\n- INV-ONE: first.\n")] })],
            vec![],
        ),
        (
            "syntax.parse",
            vec![
                json!({ "files": [file("src/lib.rs", "pub mod ok;\npub fn f( {\n"), file("src/ok.rs", "pub fn g() {}\n")] }),
                json!({ "files": [file("app/a.py", "def f(:\n    pass\nclass\n")] }),
            ],
            vec![json!({ "files": [file("app/a.py", "def f():\n    pass\n")] })],
            vec![],
        ),
        (
            "docs.stored_error",
            vec![
                json!({ "files": [file("docs/a.md", "# A\n\n```acdd-rule\nid: BAD-SELECTOR\nkind: forbid_dependency\nfrom: { paths: [\"src/**\"], node_kinds: [not_a_kind] }\nto: { paths: [\"lib/**\"] }\n```\n"), file("docs/b.md", "# B\n")] }),
                json!({ "files": [file("docs/a.md", "---\ntitle: [unclosed\n---\n# A\n")] }),
            ],
            vec![json!({ "files": [file("docs/a.md", "# A\n")] })],
            vec![],
        ),
        (
            "dead_tails.dangling_call",
            vec![
                json!({ "files": [file("src/lib.rs", "pub mod m;\nuse crate::gone::thing;\npub fn f() {\n    thing();\n}\n"), file("src/m.rs", "pub fn g() {}\n")] }),
            ],
            vec![json!({ "files": [file("src/lib.rs", "pub fn f() {\n}\n")] })],
            vec![],
        ),
        (
            "syntax.intra_crate_type_homonym",
            vec![
                json!({ "files": [file("app/a.py", "class Record:\n    pass\n"), file("app/b.py", "class Record:\n    pass\n")] }),
            ],
            vec![
                json!({ "files": [file("app/a.py", "class Left:\n    pass\n"), file("app/b.py", "class Right:\n    pass\n")] }),
            ],
            vec![json!({ "files": tests })],
        ),
    ];
    for (rule, fail, pass, skip) in families {
        let declared = json!({ "settings": { rule: { "examples": { "fail": fail, "pass": pass, "skip": skip } } } });
        let eval = eval_declared(&serde_yaml::to_string(&declared).unwrap(), &[rule]);
        let expected = fail.len() + pass.len() + skip.len();
        assert_eq!(
            eval["summary"]["fixtures_total"], expected,
            "{rule}: {eval}"
        );
        assert_eq!(eval["summary"]["errors"], 0, "{rule}: {eval}");
        let fired = |expectation: &str| {
            let items = eval["items"].as_array().unwrap();
            items
                .iter()
                .filter(|i| i["expected"] == expectation && i["actual"] == "fail")
                .count()
        };
        assert_eq!(
            (fired("fail"), fired("pass"), fired("skip")),
            (fail.len(), 0, 0),
            "{rule}"
        );
        // Facts the in-memory index needs from the error, document, and dependency producers: an indexed live lint of
        // the same multi-file sources reports the same findings eval counts for the first fail example.
        let parity = [
            "syntax.parse",
            "docs.stored_error",
            "dead_tails.dangling_call",
        ];
        if !parity.contains(&rule) {
            continue;
        }
        let ws = Workspace::new();
        ws.write("acdd.yaml", "roots: [.]\n");
        let files = fail[0]["files"].as_array().unwrap();
        for f in files {
            ws.write(f["path"].as_str().unwrap(), f["code"].as_str().unwrap());
        }
        ws.build();
        let live = run_lint_with_diff(
            &ws.open(),
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(LintCategory::ALL),
                rule_ids: Some(&[rule.to_owned()]),
                minimum_severity: None,
                architecture: None,
                workspace_root: Some(ws.root()),
                page: &page(100, 0, None),
            },
            None,
        )
        .unwrap();
        let live_paths: BTreeSet<&str> = (live["items"].as_array().unwrap().iter())
            .map(|i| i["path"].as_str().unwrap())
            .collect();
        let first_fail = &eval["items"][0];
        assert!(
            files.len() >= 2 && first_fail["expected"] == "fail",
            "{rule}: {eval}"
        );
        assert_eq!(
            live["total"], first_fail["violations_count"],
            "{rule}: {live}"
        );
        assert!(
            !live_paths.is_empty()
                && live_paths
                    .iter()
                    .all(|p| files.iter().any(|f| f["path"] == *p)),
            "{rule}: {live}"
        );
    }
}

/// Examples declared for an unknown rule id, or with a fixture path that fails normalization, fail validation and
/// loading; the eval itself fails closed on a path that never went through validation.
#[test]
fn builtin_examples_fail_closed_on_unknown_rule_ids_and_unnormalizable_fixture_paths_matrix() {
    use acdd_core::config::lint_file::{architecture_from_lint_yaml, validate_lint_file_yaml};
    use acdd_core::lint::{RuleExampleFixture, RuleExamples, RuleOverride};

    let pass = |fixture: &str| {
        format!("settings:\n  cycles.scc:\n    examples:\n      pass:\n        - {fixture}\n")
    };
    let ok = "{ path: app/a.py, code: \"x = 1\\n\" }";
    assert!(validate_lint_file_yaml("t.yaml", &pass(ok)).is_ok());
    let rows = [
        ("unknown built-in id", "settings:\n  not.a.rule:\n    examples:\n      pass:\n        - { path: app/a.py, code: \"x = 1\\n\" }\n".to_owned(), "is not a built-in rule id"),
        ("repository rule id", "settings:\n  ARCH-ONE:\n    examples:\n      pass:\n        - { path: app/a.py, code: \"x = 1\\n\" }\n".to_owned(), "repository rules"),
        ("parent path", pass("{ path: ../escape.py, code: \"x = 1\\n\" }"), "invalid workspace-relative path"),
        ("absolute path", pass("{ path: /abs/a.py, code: \"x = 1\\n\" }"), "invalid workspace-relative path"),
        ("empty path", pass("{ path: \"\", code: \"x = 1\\n\" }"), "invalid workspace-relative path"),
        ("multi-file path", pass("{ files: [{ path: ../a.py, code: \"x = 1\\n\" }] }"), "invalid workspace-relative path"),
        ("baseline path", pass("{ path: app/a.py, code: \"x = 1\\n\", baseline_files: [{ path: /b.py, code: \"x = 1\\n\" }] }"), "baseline_files"),
        ("unknown option", "settings:\n  cycles.scc:\n    example: {}\n".to_owned(), "valid keys: enabled, severity, invariant, examples"),
        ("empty examples", "settings:\n  cycles.scc:\n    examples: {}\n".to_owned(), "at least one fail, pass, or skip"),
    ];
    for (label, yaml, expected) in rows {
        for err in [
            validate_lint_file_yaml("t.yaml", &yaml)
                .unwrap_err()
                .to_string(),
            architecture_from_lint_yaml(&[("t.yaml", &yaml)])
                .unwrap_err()
                .to_string(),
        ] {
            assert!(err.contains(expected), "{label}: {err}");
        }
    }

    let mut arch = acdd_core::lint::ArchitectureConfig::default();
    arch.settings.insert(
        "cycles.scc".to_owned(),
        RuleOverride {
            examples: Some(RuleExamples {
                pass: vec![RuleExampleFixture {
                    path: Some("../escape.py".to_owned()),
                    code: Some("x = 1\n".to_owned()),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            source: "t.yaml".to_owned(),
            ..Default::default()
        },
    );
    let err = acdd_index::db::lint::eval_rules(&acdd_index::db::lint::RuleEvalRequest {
        reader: None,
        architecture: Some(&arch),
        rule_ids: Some(&["cycles.scc".to_owned()]),
        link_fn: acdd_index::linker::link_compact_with_typed_registry,
    })
    .unwrap_err();
    assert!(
        err.to_string().contains("not a workspace-relative path"),
        "{err:#}"
    );
}

/// Embedded examples are built from the resolved settings, or reported as not applicable, so an accepted option
/// value never turns one into a false eval failure.
#[cfg(feature = "lang-python")]
#[test]
fn embedded_examples_follow_resolved_settings_or_report_not_applicable_matrix() {
    // (rule, settings lines, applicable)
    let rows = [
        (
            "syntax.cognitive_complexity_exceeded",
            "max_cognitive_complexity: 999\n    max_cognitive_complexity_ceiling: 1000",
            true,
        ),
        (
            "syntax.cognitive_complexity_exceeded",
            "max_cognitive_complexity: 1000",
            true,
        ),
        (
            "arch.design_depth.field_leak",
            "guarded_types: [Invoice]",
            true,
        ),
        (
            "arch.design_depth.field_leak",
            "guarded_types: [app/]",
            false,
        ),
        // Rust keywords a Python fixture accepts as a class name: the Rust fixture cannot declare the type.
        ("arch.design_depth.field_leak", "guarded_types: [fn]", false),
        (
            "arch.design_depth.field_leak",
            "guarded_types: [self]",
            false,
        ),
        ("arch.design_depth.wide_directory", "max_entries: 1", true),
        ("arch.design_depth.wide_directory", "max_entries: 17", true),
        (
            "arch.design_depth.wide_directory",
            "max_entries: 1000000",
            false,
        ),
        (
            "arch.design_depth.shallow_module",
            "min_external_fns: 1",
            true,
        ),
        (
            "arch.design_depth.shallow_module",
            "min_external_fns: 9",
            true,
        ),
        (
            "arch.design_depth.shallow_module",
            "min_external_fns: 1000000",
            false,
        ),
        ("arch.design_depth.tangle", "max_members: 2", true),
        ("arch.design_depth.pass_through", "max_lines: 3", true),
        ("arch.design_depth.pass_through", "max_lines: 1", false),
    ];
    for (rule, options, applicable) in rows {
        let yaml = format!("zones:\n  core: [\"src/**\"]\nsettings:\n  {rule}:\n    {options}\n");
        let eval = eval_declared(&yaml, &[rule]);
        let summary = &eval["summary"];
        assert_eq!(summary["errors"], 0, "{rule} {options}: {eval}");
        assert_eq!(
            summary["fixtures_total"].as_u64().unwrap() > 0,
            applicable,
            "{rule} {options}: {eval}"
        );
        assert_eq!(
            summary["fixtures_not_applicable"],
            u64::from(!applicable),
            "{rule} {options}: {eval}"
        );
    }
}

/// Without a code map, eval runs the same enabled embedded examples the catalog lists; a disabled built-in rule is
/// not evaluated; embedded rule loading carries no fixtures.
#[cfg(feature = "lang-python")]
#[test]
fn eval_without_a_code_map_runs_the_embedded_examples_the_catalog_lists_and_skips_disabled_rules() {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;
    use acdd_index::db::lint::{eval_rules, rule_catalog, RuleEvalRequest};

    let ids = |value: &Value, key: &str, field: &str| -> BTreeSet<String> {
        value[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i[field].as_str().unwrap().to_owned())
            .collect()
    };
    let run = |arch: &acdd_core::lint::ArchitectureConfig, reader| {
        eval_rules(&RuleEvalRequest {
            reader,
            architecture: Some(arch),
            rule_ids: None,
            link_fn: acdd_index::linker::link_compact_with_typed_registry,
        })
        .unwrap()
    };
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("app/a.py", "def a():\n    return 1\n");
    ws.build();
    let reader = acdd_index::db::CodeMapReader::open(&ws.db(), ws.root()).unwrap();
    for (label, yaml, disabled) in [
        ("defaults", "", None),
        (
            "disabled",
            "settings:\n  arch.design_depth.tangle:\n    enabled: false\n",
            Some("arch.design_depth.tangle"),
        ),
    ] {
        let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
        let catalog =
            serde_json::to_value(rule_catalog(None, Some(&arch), None, None, None).unwrap())
                .unwrap();
        let embedded: BTreeSet<String> = catalog["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == "builtin")
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect();
        for (mode, eval) in [
            ("no db", run(&arch, None)),
            ("db", run(&arch, Some(&reader))),
        ] {
            assert_eq!(eval["summary"]["errors"], 0, "{label} {mode}: {eval}");
            assert_eq!(ids(&eval, "items", "rule_id"), embedded, "{label} {mode}");
        }
        // A disabled rule is in neither the catalog nor the eval; an enabled one is in both.
        assert_eq!(
            embedded.contains("arch.design_depth.tangle"),
            disabled.is_none(),
            "{label}"
        );
    }
}

/// The registry applies each built-in rule's resolved `severity` and `invariant` once: findings carry the declared
/// default invariant (matching the catalog), an override replaces it, and a disabled rule reports nothing.
#[cfg(feature = "lang-python")]
#[test]
fn registry_applies_declared_and_overridden_settings_to_live_findings_of_every_family() {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;
    use acdd_core::lint::RuleDecl;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        "app/a.py",
        "from app.b import pb\ndef pa():\n    return pb()\n",
    );
    ws.write(
        "app/b.py",
        "from app.a import pa\ndef pb():\n    return pa()\n",
    );
    let clone = |name: &str| {
        format!("def {name}(x):\n    a = x + 1\n    b = a * 2\n    c = b - 3\n    d = c / 4\n    e = d + 5\n    return e\n")
    };
    ws.write("lib/one.py", &clone("one"));
    ws.write("lib/two.py", &clone("two"));
    ws.build();
    let conn = ws.open();
    let lint = |yaml: &str| {
        let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
        let res = run_lint_with_diff(
            &conn,
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(&[
                    LintCategory::Cycles,
                    LintCategory::DeadTails,
                    LintCategory::Duplicates,
                    LintCategory::Syntax,
                ]),
                rule_ids: None,
                minimum_severity: None,
                architecture: Some(&arch),
                workspace_root: Some(ws.root()),
                page: &page(100, 0, None),
            },
            None,
        )
        .unwrap();
        res["items"].as_array().unwrap().clone()
    };
    let findings = lint("");
    let of = |items: &[Value], prefix: &str| -> Vec<Value> {
        items
            .iter()
            .filter(|i| i["rule_id"].as_str().unwrap().starts_with(prefix))
            .cloned()
            .collect()
    };
    for prefix in ["cycles.", "duplicates.", "dead_tails."] {
        let found = of(&findings, prefix);
        assert!(
            !found.is_empty() || prefix == "dead_tails.",
            "{prefix}: {findings:?}"
        );
        for item in found {
            let decl = RuleDecl::find(item["rule_id"].as_str().unwrap()).unwrap();
            assert_eq!(item["invariant"].as_str(), decl.invariant, "{item}");
        }
    }

    let overridden = lint("settings:\n  cycles.scc:\n    severity: error\n    invariant: INV-OVERRIDE\n  duplicates.exact:\n    enabled: false\n");
    let cycles = of(&overridden, "cycles.");
    assert!(
        !cycles.is_empty()
            && cycles
                .iter()
                .all(|i| i["severity"] == "error" && i["invariant"] == "INV-OVERRIDE"),
        "{cycles:?}"
    );
    assert!(
        of(&overridden, "duplicates.exact").is_empty(),
        "{overridden:?}"
    );
    assert!(
        !of(&findings, "duplicates.exact").is_empty(),
        "{findings:?}"
    );
}

/// The repository's own lint files declare passing `fail` / `pass` / `skip` examples for the rules LS-005 refined.
#[cfg(feature = "lang-python")]
#[cfg(feature = "lang-rust")]
#[test]
fn repository_lint_files_declare_passing_examples_for_homonym_and_shallow_module() {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".acdd/lint");
    let mut files: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "yaml") && !path.ends_with("allow.yaml")
        })
        .map(|path| {
            (
                format!(".acdd/lint/{}", path.file_name().unwrap().to_string_lossy()),
                std::fs::read_to_string(&path).unwrap(),
            )
        })
        .collect();
    files.sort();
    let sources: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, y)| (p.as_str(), y.as_str()))
        .collect();
    let arch = architecture_from_lint_yaml(&sources).unwrap();
    for rule in [
        "syntax.intra_crate_type_homonym",
        "arch.design_depth.shallow_module",
    ] {
        let eval = acdd_index::db::lint::eval_rules(&acdd_index::db::lint::RuleEvalRequest {
            reader: None,
            architecture: Some(&arch),
            rule_ids: Some(&[rule.to_owned()]),
            link_fn: acdd_index::linker::link_compact_with_typed_registry,
        })
        .unwrap();
        let declared = arch
            .settings
            .get(rule)
            .and_then(|o| o.examples.as_ref())
            .unwrap();
        assert!(
            !declared.fail.is_empty() && !declared.pass.is_empty() && !declared.skip.is_empty(),
            "{rule}"
        );
        assert_eq!(eval["summary"]["errors"], 0, "{rule}: {eval}");
        assert!(
            crate::common::assertions::json_usize(&eval["summary"]["fixtures_total"])
                >= declared.fail.len() + declared.pass.len() + declared.skip.len(),
            "{rule}: {eval}"
        );
    }
}

/// Persisted `doc_integrity` rules claim a document finding only when their selector matches: a function-only
/// selector leaves the finding under its built-in `docs.*` rule, a path-only selector claims it under the rule id.
#[test]
fn persisted_doc_integrity_selectors_claim_document_findings_only_when_they_match() {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        "docs/arch.md",
        "# Arch\n> - INV-UNENFORCED-PERSISTED: rule without executable backing.\n",
    );
    ws.build();
    let conn = ws.open();
    let lint = |from: &str| {
        let yaml = format!("rules:\n  - id: SEL-DOC\n    severity: error\n    kind: doc_integrity\n    from: {{ paths: [\"docs/**\"]{from} }}\n");
        let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
        let res = run_lint_with_diff(
            &conn,
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(&[LintCategory::Arch, LintCategory::Docs]),
                rule_ids: None,
                minimum_severity: None,
                architecture: Some(&arch),
                workspace_root: Some(ws.root()),
                page: &page(100, 0, None),
            },
            None,
        )
        .unwrap();
        let rule_ids: Vec<String> = res["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["path"] == "docs/arch.md")
            .map(|i| i["rule_id"].as_str().unwrap().to_owned())
            .collect();
        rule_ids
    };
    assert_eq!(lint(", node_kinds: [function]"), ["docs.orphan_invariant"]);
    assert_eq!(lint(""), ["SEL-DOC"]);
}

/// Duplicate groups tied on size, locations, and name order `exact` before `block` (the `MatchType` declaration order).
#[cfg(feature = "lang-python")]
#[test]
fn tied_exact_and_block_duplicate_groups_order_exact_first() {
    // Identical 8-line functions (exact group) and functions sharing only an 8-line block (block group), all
    // named `clash`: both groups hold 8 duplicated lines over two locations, and the block files sort first by path.
    let exact = "def clash(x):\n    a = x + 1\n    b = a * 2\n    c = b - 3\n    d = c / 4\n    e = d + 5\n    f = e % 6\n    return f\n";
    let block = |own: &str, tail: &str| {
        format!("def clash(y):\n    {own}    t1 = y + 10\n    t2 = t1 * 20\n    t3 = t2 - 30\n    t4 = t3 / 40\n    t5 = t4 + 50\n    t6 = t5 % 60\n    t7 = t6 ** 70\n    t8 = t7 // 80\n    {tail}")
    };
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("c/m.py", exact);
    ws.write("d/m.py", exact);
    ws.write("a/m.py", &block("p = 1\n", "return t8\n"));
    ws.write("b/m.py", &block("r = 'u'\n", "return t8 + 1\n"));
    ws.build();
    let conn = ws.open();
    let res = duplicates_paged(&conn, None, None, None, Some(5), &page(100, 0, None)).unwrap();
    let items = res["items"].as_array().unwrap();
    let tied: Vec<(&str, u64, u64)> = items
        .iter()
        .map(|g| {
            (
                g["match_type"].as_str().unwrap(),
                g["duplicated_lines"].as_u64().unwrap(),
                g["duplicate_count"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(tied, [("exact", 8, 2), ("block", 8, 2)], "{res}");
}

/// A disabled rule never reports: with one member of a shared pass disabled, the enabled members still report and
/// the disabled member's findings are dropped.
#[cfg(feature = "lang-python")]
#[test]
fn shared_family_passes_run_only_for_enabled_member_rules() {
    let file = |path: &str, code: &str| json!({ "path": path, "code": code });
    let block = |own: &str| {
        format!("def clash(y):\n    {own}    t1 = y + 10\n    t2 = t1 * 20\n    t3 = t2 - 30\n    t4 = t3 / 40\n    t5 = t4 + 50\n    t6 = t5 % 60\n    return t6\n")
    };
    let clone = "def one(x):\n    a = x + 1\n    b = a * 2\n    c = b - 3\n    d = c / 4\n    e = d + 5\n    return e\n";
    // (enabled member with a fail example, disabled sibling with a fail example it would satisfy)
    let rows = [
        (
            (
                "duplicates.exact",
                json!({ "files": [file("a/m.py", clone), file("b/m.py", clone)] }),
            ),
            (
                "duplicates.block",
                json!({ "files": [file("a/m.py", &block("p = 1\n")), file("b/m.py", &block("q = 'r'\n"))] }),
            ),
        ),
        (
            (
                "dead_tails.unreachable",
                json!({ "files": [file("app/m.py", "def unused_helper():\n    x = 1\n    y = 2\n    return x + y\n")] }),
            ),
            (
                "dead_tails.phantom_tested",
                json!({ "files": [file("app/m.py", "def only_tested():\n    x = 1\n    y = 2\n    return x + y\n"), file("tests/test_m.py", "from app.m import only_tested\ndef test_it():\n    assert only_tested() == 3\n")] }),
            ),
        ),
        (
            (
                "docs.duplicate_invariant",
                json!({ "files": [file("docs/a.md", "# A\n- INV-ONE: first.\n"), file("docs/b.md", "# B\n- INV-ONE: second.\n")] }),
            ),
            (
                "docs.orphan_invariant",
                json!({ "files": [file("docs/a.md", "# A\n- INV-LONELY: nothing enforces it.\n")] }),
            ),
        ),
    ];
    for ((enabled, enabled_fixture), (disabled, disabled_fixture)) in rows {
        let declared = json!({ "settings": {
            enabled: { "examples": { "fail": [enabled_fixture] } },
            disabled: { "enabled": false, "examples": { "fail": [disabled_fixture] } },
        } });
        let eval = eval_declared(
            &serde_yaml::to_string(&declared).unwrap(),
            &[enabled, disabled],
        );
        assert_eq!(eval["summary"]["errors"], 0, "{enabled}: {eval}");
        let reported: Vec<&str> = eval["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["rule_id"].as_str().unwrap())
            .collect();
        assert_eq!(reported, [enabled], "{disabled} must not report: {eval}");
    }
}

/// A family pass whose members are all disabled does not run: with the table the pass reads dropped, a run succeeds
/// when every member is disabled and fails while one is enabled.
#[cfg(feature = "lang-python")]
#[test]
fn family_passes_with_every_member_disabled_do_not_run() {
    use acdd_core::config::lint_file::architecture_from_lint_yaml;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("app/a.py", "def f():\n    return 1\n");
    ws.write("docs/a.md", "# A\n- INV-ONE: first.\n");
    ws.build();
    // (category, family members, table the family pass reads)
    for (category, members, table) in [
        (
            LintCategory::DeadTails,
            &[
                "unreachable",
                "phantom_tested",
                "dangling_call",
                "unused_public_api",
            ][..],
            "dependencies",
        ),
        (
            LintCategory::Docs,
            &[
                "stored_error",
                "broken_symbol_claim",
                "stale_symbol_range",
                "duplicate_invariant",
                "orphan_invariant",
            ][..],
            "errors",
        ),
    ] {
        let conn = rusqlite::Connection::open(ws.db()).unwrap();
        conn.execute_batch(&format!("DROP TABLE {table}")).unwrap();
        let lint = |yaml: &str| {
            let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
            run_lint_with_diff(
                &conn,
                &LintRequest {
                    target: None,
                    paths: None,
                    categories: Some(&[category]),
                    rule_ids: None,
                    minimum_severity: None,
                    architecture: Some(&arch),
                    workspace_root: Some(ws.root()),
                    page: &page(100, 0, None),
                },
                None,
            )
        };
        let prefix = category.as_str();
        let off = |ids: &[&str]| -> String {
            let off: Vec<String> = (ids.iter())
                .map(|m| format!("  {prefix}.{m}:\n    enabled: false\n"))
                .collect();
            format!("settings:\n{}", off.concat())
        };
        assert!(lint("").is_err(), "{prefix} family reads {table}");
        assert!(
            lint(&off(&members[1..])).is_err(),
            "{prefix} with one member reads {table}"
        );
        let disabled = lint(&off(members));
        assert!(
            disabled.is_ok(),
            "{prefix} family disabled: {:?}",
            disabled.err()
        );
    }
}
