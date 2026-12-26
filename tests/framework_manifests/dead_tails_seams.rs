use super::*;
use acdd_core::response::{QueryOptions, ResponsePolicy};
use acdd_index::db::lint::{run_lint_with_diff, LintRequest};
use acdd_lint::LintCategory;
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

#[cfg(feature = "lang-python")]
#[test]
fn proven_base_overrides_and_ancestry_matrix() {
    let workspace = FrameworkHarness::published(&[
        ("acdd.yaml", "roots: [src]\n"),
        (
            "pyproject.toml",
            "[project]\nname = 'sample'\ndependencies = ['django>=5']\n",
        ),
        (
            ".acdd/frameworks/custom_orm.toml",
            r#"
[[class_hierarchy_receivers]]
bases = ["django.db.models.Model"]
members = []
overrides = ["save", "clean_*"]
"#,
        ),
        (
            "src/base.py",
            "import django.db.models as m\n\nclass TenantModel(m.Model):\n    pass\n",
        ),
        (
            "src/models.py",
            concat!(
                "import logging\n",
                "from base import TenantModel\n\n",
                "class Order(TenantModel):\n",
                "    def save(self):\n",
                "        pass\n",
                "    def clean_status(self):\n",
                "        pass\n",
                "    def clean(self):\n",
                "        pass\n",
                "    def unused_helper(self):\n",
                "        pass\n\n",
                "class Model:\n",
                "    pass\n\n",
                "class Fake(Model):\n",
                "    def save(self):\n",
                "        pass\n\n",
                "class CycA(CycB):\n",
                "    pass\n\n",
                "class CycB(CycA):\n",
                "    pass\n\n",
                "class MyHandler(logging.Handler):\n",
                "    def emit(self, record):\n",
                "        pass\n",
            ),
        ),
        (
            "src/dotted.py",
            concat!(
                "import django.db.models\n",
                "import other_lib\n\n",
                "class OrderDotted(django.db.models.Model):\n",
                "    def save(self):\n",
                "        pass\n",
                "    def clean(self):\n",
                "        pass\n\n",
                "class FakeDotted(django.Model):\n",
                "    def emit(self):\n",
                "        pass\n\n",
                "class CollidingExternal(other_lib.Model):\n",
                "    def emit(self):\n",
                "        pass\n",
            ),
        ),
        (
            "src/shadow.py",
            concat!(
                "from django.db.models import Model\n",
                "from django.contrib.auth.admin import UserAdmin\n",
                "from other_lib import ForwardBase\n\n",
                "class UserAdmin(UserAdmin):\n",
                "    def custom_hook(self):\n",
                "        pass\n\n",
                "class Impl(ForwardBase):\n",
                "    def emit(self):\n",
                "        pass\n\n",
                "class ForwardBase:\n",
                "    pass\n\n",
                "class Model:\n",
                "    pass\n\n",
                "class FakeShadow(Model):\n",
                "    def save(self):\n",
                "        pass\n",
            ),
        ),
    ]);
    let dead = dead_tail_symbols(&workspace);
    let dead_list = |needle: &str| dead.iter().any(|s| s.ends_with(needle));
    assert!(
        !dead_list("Order.save"),
        "proven transitive aliased Order.save must be rooted: {dead:?}"
    );
    assert!(
        !dead_list("Order.clean_status"),
        "wildcard clean_* must root Order.clean_status: {dead:?}"
    );
    assert!(
        dead_list("Order.clean"),
        "wildcard clean_* must NOT root Order.clean: {dead:?}"
    );
    assert!(
        dead_list("Order.unused_helper"),
        "unmatched Order.unused_helper must remain dead: {dead:?}"
    );
    assert!(
        dead_list("Fake.save"),
        "local unimported shadow class Model must NOT match django.db.models.Model: {dead:?}"
    );
    assert!(
        !dead_list("MyHandler.emit"),
        "unmodeled external base open-override MyHandler.emit must stay rooted: {dead:?}"
    );
    assert!(
        !dead_list("OrderDotted.save"),
        "unaliased dotted import OrderDotted.save must be rooted: {dead:?}"
    );
    assert!(
        dead_list("OrderDotted.clean"),
        "unaliased dotted import OrderDotted.clean must remain dead (modeled base): {dead:?}"
    );
    assert!(
        !dead_list("FakeDotted.emit"),
        "invalid django.Model after import django.db.models must NOT match modeled base (open-override emit stays rooted): {dead:?}"
    );
    assert!(
        !dead_list("CollidingExternal.emit"),
        "colliding bare-name unmodeled other_lib.Model.emit must stay rooted: {dead:?}"
    );
    assert!(
        dead_list("FakeShadow.save"),
        "same-file class Model shadowing import must NOT match django.db.models.Model: {dead:?}"
    );
    assert!(
        !dead_list("UserAdmin.custom_hook"),
        "self-named subclass UserAdmin(UserAdmin) must stay proven external: {dead:?}"
    );
    assert!(
        !dead_list("Impl.emit"),
        "forward-defined local ForwardBase must not shadow imported base on Impl(ForwardBase): {dead:?}"
    );

    let disabled_ws = FrameworkHarness::published(&[
        ("acdd.yaml", "roots: [src]\n"),
        (
            "pyproject.toml",
            "[project]\nname = 'sample'\ndependencies = ['django>=5']\n",
        ),
        (".acdd/frameworks/django.toml", "enabled = false\n"),
        (
            "src/models.py",
            "from django.db.models import Model\n\nclass Order(Model):\n    def emit(self):\n        pass\n",
        ),
    ]);
    let disabled_dead = dead_tail_symbols(&disabled_ws);
    assert!(
        !disabled_dead.iter().any(|s| s.ends_with("Order.emit")),
        "enabled = false on django pack must restore open-override Order.emit: {disabled_dead:?}"
    );
}
