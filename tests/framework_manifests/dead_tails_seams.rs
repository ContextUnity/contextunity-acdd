use super::*;
use acdd_core::lint::LintCategory;
use acdd_core::response::{QueryOptions, ResponsePolicy};
use acdd_index::db::lint::{run_lint_with_diff, LintRequest};
use std::collections::BTreeSet;

fn dead_tail_symbols(workspace: &Workspace) -> BTreeSet<String> {
    let conn = workspace.open();
    let cats = [LintCategory::DeadTails];
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(100), 0, None, None)
        .expect("query options");
    let request = LintRequest {
        target: None,
        paths: None,
        categories: Some(&cats),
        rule_ids: None,
        minimum_severity: None,
        architecture: None,
        workspace_root: Some(workspace.root()),
        page: &page,
    };
    let report = run_lint_with_diff(&conn, &request, None).expect("run dead_tails lint");
    report["items"]
        .as_array()
        .expect("items array")
        .iter()
        .filter(|v| v["category"].as_str() == Some("dead_tails"))
        .filter_map(|v| v["symbol"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn dead_tails_declarative_manifests_exports_planned_seams_and_python_callables() {
    let workspace = FrameworkHarness::published(&[
        (
            "acdd.yaml",
            "roots: [src, app, fixtures]\ndoc_roots: [docs, archive]\n",
        ),
        (
            ".acdd/frameworks/custom.toml",
            "subclass_entrypoints = [\"CustomPlugin\"]\ntest_context_paths = [\"fixtures/helpers\"]\n",
        ),
        (
            "package.json",
            "{\"name\": \"demo\", \"main\": \"./src/index.ts\", \"exports\": {\".\": \"./src/index.ts\"}}\n",
        ),
        (
            "src/index.ts",
            "export function publicEntry(): number { return 1; }\nfunction _privateHelper(): number { return 2; }\n",
        ),
        (
            "app/plugin.py",
            r#"
class CustomPlugin:
    pass

class MyPlugin(CustomPlugin):
    def on_start(self) -> int:
        return 1

class Settings:
    def __init__(self):
        self._val = 0

    @property
    def val(self) -> int:
        return self._val

    @val.setter
    def val(self, v: int) -> None:
        self._val = v

def _dead_helper() -> int:
    fn = lambda x: x + 1
    return fn(1)

def planned_seam_fn() -> int:
    return 42

def completed_only_fn() -> int:
    return 7

def archived_only_fn() -> int:
    return 9
"#,
        ),
        (
            "fixtures/helpers/util.py",
            "def fixture_helper() -> int:\n    return 5\n",
        ),
        (
            "docs/milestones/PLANNED-1.md",
            "---\nid: PLANNED-1\ntitle: Planned\ndoc_type: contract\nstatus: planned\n---\n\n# Planned\n\nTarget `planned_seam_fn`.\n",
        ),
        (
            "docs/milestones/DONE-1.md",
            "---\nid: DONE-1\ntitle: Done\ndoc_type: contract\nstatus: completed\n---\n\n# Done\n\nTarget `completed_only_fn`.\n",
        ),
        (
            "archive/OLD-1.md",
            "---\nid: OLD-1\ntitle: Old\ndoc_type: contract\nstatus: planned\n---\n\n# Old\n\nTarget `archived_only_fn`.\n",
        ),
    ]);

    let dead = dead_tail_symbols(&workspace);
    assert!(
        !dead.iter().any(|s| s.ends_with("publicEntry")),
        "package.json entrypoint export must stay live: {dead:?}"
    );
    assert!(
        dead.iter().any(|s| s.ends_with("_privateHelper")),
        "unreferenced private helper in entrypoint file must fail: {dead:?}"
    );
    assert!(
        !dead.iter().any(|s| s.ends_with("on_start")),
        "declarative subclass_entrypoints method must stay live: {dead:?}"
    );
    assert!(
        !dead.iter().any(|s| s.ends_with("fixture_helper")),
        "declarative test_context_paths callable must be treated as test context: {dead:?}"
    );
    assert!(
        !dead.iter().any(|s| s.ends_with("val")),
        "@property and @val.setter must not be flagged as dead_tail: {dead:?}"
    );
    assert!(
        !dead.iter().any(|s| s.ends_with("planned_seam_fn")),
        "status: planned spec referenced_symbols must not be flagged as dead_tail: {dead:?}"
    );
    assert!(
        dead.iter().any(|s| s.ends_with("_dead_helper")),
        "unreferenced private helper must still fail: {dead:?}"
    );
    assert!(
        dead.iter().any(|s| s.ends_with("completed_only_fn")),
        "completed spec reference must not suppress dead_tail: {dead:?}"
    );
    assert!(
        dead.iter().any(|s| s.ends_with("archived_only_fn")),
        "archived spec reference must not suppress dead_tail: {dead:?}"
    );
}

#[test]
fn dead_tails_disabled_framework_manifest_suppresses_rules() {
    let workspace = FrameworkHarness::published(&[
        ("acdd.yaml", "roots: [app, fixtures]\n"),
        (
            ".acdd/frameworks/custom.toml",
            "enabled = false\nsubclass_entrypoints = [\"CustomPlugin\"]\ntest_context_paths = [\"fixtures/helpers\"]\n",
        ),
        (
            "app/plugin.py",
            "class CustomPlugin:\n    pass\nclass MyPlugin(CustomPlugin):\n    def on_start(self) -> int:\n        return 1\n",
        ),
        (
            "fixtures/helpers/util.py",
            "def fixture_helper() -> int:\n    return 5\n",
        ),
    ]);

    let dead = dead_tail_symbols(&workspace);
    assert!(
        dead.iter().any(|s| s.ends_with("on_start")),
        "enabled = false must suppress subclass_entrypoints: {dead:?}"
    );
    assert!(
        dead.iter().any(|s| s.ends_with("fixture_helper")),
        "enabled = false must suppress test_context_paths: {dead:?}"
    );
}
