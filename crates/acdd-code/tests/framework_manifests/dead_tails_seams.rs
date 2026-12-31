use super::*;
use acdd_code::lint_contract::LintCategory;
use acdd_code::spectrum::lint::{run_lint_with_diff, LintRequest};
use acdd_core::response::{QueryOptions, ResponsePolicy};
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
            "roots: [src, app, fixtures]\ndocs: [docs, archive]\n",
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

#[test]
fn convention_rules_and_public_surface_matrix() {
    let workspace = FrameworkHarness::published(&[
        ("acdd.yaml", "roots: [pkg, app, tests]\ndocs: [docs]\n"),
        (
            "pyproject.toml",
            "[project]\nname = 'conv'\ndependencies = ['django>=5', 'pydantic>=2', 'sqlalchemy>=2']\n",
        ),
        (
            ".acdd/frameworks/custom_drivers.toml",
            concat!(
                "test_drivers = [{ pattern = 'call_command' }, { pattern = 'shadowed_cmd' }, { pattern = 'CliRunner.invoke' }, { pattern = 'OtherDriver.trigger' }]\n",
                "data_carrier_decorators = ['attrs.define']\n",
                "exported_entrypoints = [{ name = 'handler', activation = [{ kind = 'package', name = 'django' }] }]\n\n",
                "[[syntax_rules]]\n",
                "id = 'admin-action'\n",
                "language = 'python'\n",
                "activation = [{ kind = 'package', name = 'django' }]\n",
                "operation = { kind = 'decorated_registration', modules = ['django.contrib.admin'], constructor = 'action', member = 'action', name_keyword = 'description', provider = 'django.contrib.admin', imported_decorator = true, category = 'cli_command' }\n",
            ),
        ),
        (
            "pkg/api.py",
            "def public_api():\n    return 1\n\ndef _private_helper():\n    return 2\n",
        ),
        (
            "app/models.py",
            concat!(
                "from django.db import models as dm\n",
                "from pydantic import BaseModel as PBM\n",
                "from sqlalchemy.orm import DeclarativeBase as SDB\n\n",
                "class AbstractDjango(dm.Model):\n",
                "    pass\n\n",
                "class DjangoRow(AbstractDjango):\n",
                "    total: int = 0\n\n",
                "class AbstractPydantic(PBM):\n",
                "    pass\n\n",
                "class PydanticRow(AbstractPydantic):\n",
                "    total: int = 0\n\n",
                "class AbstractSa(SDB):\n",
                "    pass\n\n",
                "class SaRow(AbstractSa):\n",
                "    total: int = 0\n\n",
                "class PlainBox:\n",
                "    total: int = 0\n\n",
                "class PlainBase:\n",
                "    def plain_method(self):\n",
                "        return 1\n\n",
                "class PlainKid(PlainBase):\n",
                "    pass\n\n",
                "class Graph:\n",
                "    def invoke(self, x):\n",
                "        return x\n\n",
                "def shadowed_cmd():\n",
                "    return 1\n\n",
                "def mutate_all(d: DjangoRow, p: PydanticRow, s: SaRow, b: PlainBox):\n",
                "    d.total = 1\n",
                "    p.total = 1\n",
                "    s.total = 1\n",
                "    b.total = 1\n",
            ),
        ),
        (
            "app/attrs_models.py",
            concat!(
                "from attrs import define\n",
                "import attrs as a\n\n",
                "@define\n",
                "class AttrsDirect:\n",
                "    total: int = 0\n\n",
                "@a.define\n",
                "class AttrsAlias:\n",
                "    total: int = 0\n\n",
                "def mutate_attrs(x: AttrsDirect, y: AttrsAlias):\n",
                "    x.total = 1\n",
                "    y.total = 1\n",
            ),
        ),
        (
            "app/fake_attrs.py",
            concat!(
                "def define(c):\n",
                "    return c\n\n",
                "@define\n",
                "class FakeLocalAttrs:\n",
                "    total: int = 0\n\n",
                "def mutate_fake(x: FakeLocalAttrs):\n",
                "    x.total = 1\n",
            ),
        ),
        (
            "app/ep_a.py",
            concat!(
                "def handler(a, b):\n",
                "    return a + b\n\n",
                "def _handler():\n",
                "    return 0\n\n",
                "def dup_fn(a, b):\n",
                "    return a + b\n",
            ),
        ),
        (
            "app/ep_b.py",
            concat!(
                "def handler(a, b):\n",
                "    return a * b\n\n",
                "def dup_fn(a, b):\n",
                "    return a * b\n",
            ),
        ),
        (
            "app/cmd1.py",
            "from django.core.management.base import BaseCommand\nclass Command(BaseCommand):\n    def handle(self):\n        return 1\n",
        ),
        (
            "app/cmd2.py",
            "from django.core.management.base import BaseCommand\nclass Command(BaseCommand):\n    def handle(self):\n        return 2\n",
        ),
        (
            "app/mig1.py",
            "from django.db.migrations import Migration as DM\nclass Migration(DM):\n    pass\n",
        ),
        (
            "app/mig2.py",
            "from django.db.migrations import Migration as DM\nclass Migration(DM):\n    pass\n",
        ),
        ("app/fake1.py", "class Command:\n    pass\n"),
        ("app/fake2.py", "class Command:\n    pass\n"),
        (
            "app/cmd.py",
            "from django.core.management.base import BaseCommand\nclass SyncCmd(BaseCommand):\n    def handle(self):\n        return 1\n",
        ),
        (
            "docs/invariants.md",
            concat!(
                "# Invariants\n\n",
                "- INV-RULE-BOUND: [`public_api`](../pkg/api.py)\n",
                "- INV-UNRELATED: [`_private_helper`](../pkg/api.py)\n",
                "- INV-ORM-REACH: [`DjangoRow`](../app/models.py)\n\n",
                "```acdd-rule\n",
                "id: INV-RULE-BOUND-CHECK\n",
                "invariant: INV-RULE-BOUND\n",
                "severity: warn\n",
                "kind: forbid_dependency\n",
                "from:\n",
                "  paths: [pkg/]\n",
                "to:\n",
                "  paths: [never_exists/]\n",
                "```\n",
            ),
        ),
        (
            "app/admin_pos.py",
            concat!(
                "from django.contrib import admin\n\n",
                "@admin.action(description='Mark active')\n",
                "def mark_active(modeladmin, request, queryset):\n",
                "    return queryset\n",
            ),
        ),
        (
            "app/admin_shadow.py",
            concat!(
                "from django.contrib import admin\n",
                "admin = object()\n\n",
                "@admin.action(description='Shadowed')\n",
                "def mark_shadowed(modeladmin, request, queryset):\n",
                "    return queryset\n",
            ),
        ),
        (
            "tests/test_conv.py",
            concat!(
                "from django.core.management import call_command\n",
                "from click.testing import CliRunner\n",
                "from app import models\n",
                "from app.models import DjangoRow, DjangoRow as AliasedRow, PlainKid\n\n",
                "def test_via_driver():\n",
                "    call_command('sync')\n\n",
                "def test_cli_runner():\n",
                "    CliRunner().invoke('sync')\n\n",
                "def test_cli_runner_var():\n",
                "    runner = CliRunner()\n",
                "    runner.invoke('sync')\n\n",
                "def test_unrelated_invoke(graph):\n",
                "    graph.trigger('x')\n\n",
                "def test_bare_tail_call(graph):\n",
                "    graph.call_command('sync')\n\n",
                "def test_shadowed_driver():\n",
                "    shadowed_cmd()\n\n",
                "def test_orm_reach():\n",
                "    DjangoRow.objects.create(total=1)\n\n",
                "def test_orm_module_reach():\n",
                "    models.DjangoRow.objects.create(total=1)\n\n",
                "def test_orm_alias_reach():\n",
                "    AliasedRow.objects.create(total=1)\n\n",
                "def test_inherited_reach():\n",
                "    PlainKid().plain_method()\n\n",
                "def test_raw_cursor(cursor):\n",
                "    cursor.execute('SELECT 1')\n",
            ),
        ),
        (
            "tests/test_unimported.py",
            concat!(
                "from stripe import DjangoRow\n\n",
                "def test_unimported_driver():\n",
                "    CliRunner.invoke('sync')\n\n",
                "def test_foreign_orm():\n",
                "    DjangoRow.objects.create(total=1)\n",
            ),
        ),
    ]);

    let conn = workspace.open();
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(100), 0, None, None)
        .expect("query options");

    // 1. Default lint (public_surface_roots unset): strict dead_tails keeps public_api dead.
    let dead_default = dead_tail_symbols(&workspace);
    assert!(
        dead_default.iter().any(|s| s.ends_with("public_api")),
        "default strict mode must report uncalled public_api: {dead_default:?}"
    );
    assert!(
        dead_default.iter().any(|s| s.ends_with("_private_helper")),
        "default strict mode must report uncalled _private_helper: {dead_default:?}"
    );

    // 2. Full-category lint with public_surface_roots = [pkg]: public_api rooted (no debug_assert panic!),
    //    _private_helper still reported, docs_lint runs cleanly with shared Liveness.
    let arch: acdd_code::lint_contract::ArchitectureConfig =
        serde_json::from_value(serde_json::json!({
            "settings": {
                "dead_tails.unreachable": {
                    "options": { "public_surface_roots": ["pkg"] },
                    "source": "test"
                }
            }
        }))
        .expect("arch config");
    let request = LintRequest {
        target: None,
        paths: None,
        categories: Some(LintCategory::ALL),
        rule_ids: None,
        minimum_severity: None,
        architecture: Some(&arch),
        workspace_root: Some(workspace.root()),
        page: &page,
    };
    let report =
        run_lint_with_diff(&conn, &request, None).expect("full lint with public_surface_roots");
    let items = report["items"].as_array().expect("items");
    let by_rule = |rule: &str| -> Vec<&serde_json::Value> {
        items
            .iter()
            .filter(|v| v["rule_id"].as_str() == Some(rule))
            .collect()
    };

    // public_surface_roots
    let unreachable: Vec<&str> = by_rule("dead_tails.unreachable")
        .into_iter()
        .filter_map(|v| v["symbol"].as_str())
        .collect();
    assert!(
        !unreachable.iter().any(|s| s.ends_with("public_api")),
        "public_surface_roots must root public_api: {unreachable:?}"
    );
    assert!(
        unreachable.iter().any(|s| s.ends_with("_private_helper")),
        "public_surface_roots must NOT root _private_helper: {unreachable:?}"
    );

    // acdd query dead_tails ignores lint public_surface_roots setting
    let query_dt = acdd_code::spectrum::traversal::query_with_path_options(
        &conn,
        "dead_tails",
        None,
        None,
        &acdd_code::spectrum::traversal::GraphQueryOptions {
            depth: 0,
            direction: Default::default(),
            coverage: Default::default(),
            lint: None,
            page: &page,
        },
    )
    .expect("dead_tails_paged");
    let query_dead = query_dt["dead_tails"]["items"]
        .as_array()
        .expect("dt items");
    assert!(
        query_dead
            .iter()
            .any(|v| { v["name"].as_str() == Some("public_api") }),
        "dead_tails_paged must ignore lint public_surface_roots: {query_dead:?}"
    );

    // exported_entrypoints: public top-level handler rooted, private _handler dead
    assert!(
        !unreachable
            .iter()
            .any(|s| s.ends_with(".handler") || *s == "handler"),
        "exported_entrypoints must root public handler: {unreachable:?}"
    );
    assert!(
        unreachable.iter().any(|s| s.ends_with("_handler")),
        "exported_entrypoints must NOT root private _handler: {unreachable:?}"
    );

    // field_leak: intermediate abstract models and import-proven @attrs.define give 0;
    // PlainBox and unimported local @define FakeLocalAttrs give 2.
    let leaks = by_rule("arch.design_depth.field_leak");
    let leak_msgs: Vec<&str> = leaks.iter().filter_map(|v| v["message"].as_str()).collect();
    assert_eq!(
        leaks.len(),
        2,
        "only PlainBox and FakeLocalAttrs must leak, got: {leaks:?}"
    );
    assert!(
        leak_msgs.iter().any(|m| m.contains("PlainBox")),
        "expected PlainBox leak, got: {leak_msgs:?}"
    );
    assert!(
        leak_msgs.iter().any(|m| m.contains("FakeLocalAttrs")),
        "unimported local @define FakeLocalAttrs must leak, got: {leak_msgs:?}"
    );

    // intra_crate_type_homonym: proven Migration & BaseCommand Command skipped, unproven Command reported
    let homonyms = by_rule("syntax.intra_crate_type_homonym");
    assert!(
        !homonyms
            .iter()
            .any(|v| v["message"].as_str().unwrap_or("").contains("'Migration'")),
        "proven Django Migration must not be reported as homonym: {homonyms:?}"
    );
    let cmd_homonyms: Vec<&&serde_json::Value> = homonyms
        .iter()
        .filter(|v| v["message"].as_str().unwrap_or("").contains("'Command'"))
        .collect();
    assert!(
        !cmd_homonyms.is_empty(),
        "unproven local Command classes must still be reported: {homonyms:?}"
    );
    assert!(
        !cmd_homonyms
            .iter()
            .any(|v| v.to_string().contains("app/cmd1.py") || v.to_string().contains("app/cmd2.py")),
        "proven BaseCommand Command classes must not appear in homonym finding: {cmd_homonyms:?}"
    );

    // signature_homonym: exported_entrypoints handler exempt, unexempt dup_fn reported
    let sig_homonyms: Vec<&str> = by_rule("duplicates.signature_homonym")
        .into_iter()
        .filter_map(|v| v["message"].as_str())
        .collect();
    assert!(
        !sig_homonyms.iter().any(|m| m.contains("handler")),
        "exported entrypoint handler must be signature_homonym exempt: {sig_homonyms:?}"
    );
    assert!(
        sig_homonyms.iter().any(|m| m.contains("dup_fn")),
        "unexempt duplicate dup_fn must be reported: {sig_homonyms:?}"
    );

    assert!(
        !unreachable.iter().any(|s| s.ends_with("mark_active")),
        "persisted @admin.action handler mark_active must be rooted: {unreachable:?}"
    );
    assert!(
        unreachable.iter().any(|s| s.ends_with("mark_shadowed")),
        "shadowed admin = object() @admin.action handler must remain dead: {unreachable:?}"
    );

    // test_drivers, ORM reach, inherited reach, shadowing
    let unreached_tests: Vec<&str> = by_rule("syntax.test_without_production_path")
        .into_iter()
        .filter_map(|v| v["message"].as_str())
        .collect();
    assert!(
        !unreached_tests
            .iter()
            .any(|m| m.contains("test_via_driver")),
        "test_drivers call_command must clear test_without_production_path: {unreached_tests:?}"
    );
    assert!(
        !unreached_tests.iter().any(|m| m.contains("test_cli_runner(")),
        "proven CliRunner().invoke must clear test_without_production_path (unrelated Graph.invoke must not shadow): {unreached_tests:?}"
    );
    assert!(
        !unreached_tests
            .iter()
            .any(|m| m.contains("test_cli_runner_var")),
        "variable-bound runner = CliRunner(); runner.invoke must clear test_without_production_path: {unreached_tests:?}"
    );
    assert!(
        unreached_tests
            .iter()
            .any(|m| m.contains("test_bare_tail_call")),
        "bare-tail graph.call_command must remain flagged by test_without_production_path: {unreached_tests:?}"
    );
    assert!(
        unreached_tests
            .iter()
            .any(|m| m.contains("test_unrelated_invoke")),
        "arbitrary graph.trigger must NOT match OtherDriver.trigger: {unreached_tests:?}"
    );
    assert!(
        !unreached_tests.iter().any(|m| m.contains("test_orm_reach")),
        "ORM class-receiver DjangoRow.objects.create must clear test_without_production_path: {unreached_tests:?}"
    );
    assert!(
        !unreached_tests
            .iter()
            .any(|m| m.contains("test_orm_module_reach")),
        "ORM module-qualified models.DjangoRow.objects.create must clear test_without_production_path: {unreached_tests:?}"
    );
    assert!(
        !unreached_tests
            .iter()
            .any(|m| m.contains("test_orm_alias_reach")),
        "ORM aliased AliasedRow.objects.create must clear test_without_production_path: {unreached_tests:?}"
    );
    assert!(
        unreached_tests
            .iter()
            .any(|m| m.contains("test_foreign_orm")),
        "foreign from stripe import DjangoRow must NOT credit app.models.DjangoRow: {unreached_tests:?}"
    );
    assert!(
        !unreached_tests
            .iter()
            .any(|m| m.contains("test_inherited_reach")),
        "inherited workspace method call must clear test_without_production_path: {unreached_tests:?}"
    );
    assert!(
        unreached_tests
            .iter()
            .any(|m| m.contains("test_raw_cursor")),
        "raw cursor test must remain flagged by test_without_production_path: {unreached_tests:?}"
    );

    // docs.invariant_without_test_reach: exact acdd-rule ID exempts only INV-RULE-BOUND;
    // ORM class-receiver call clears INV-ORM-REACH.
    let inv_unreached: Vec<&str> = by_rule("docs.invariant_without_test_reach")
        .into_iter()
        .filter_map(|v| v["invariant"].as_str())
        .collect();
    assert!(
        !inv_unreached.contains(&"INV-RULE-BOUND"),
        "exact acdd-rule ID must exempt INV-RULE-BOUND: {inv_unreached:?}"
    );
    assert!(
        !inv_unreached.contains(&"INV-ORM-REACH"),
        "ORM class-receiver call must clear INV-ORM-REACH: {inv_unreached:?}"
    );
    assert!(
        inv_unreached.contains(&"INV-UNRELATED"),
        "unrelated acdd-rule must NOT exempt INV-UNRELATED: {inv_unreached:?}"
    );

    assert_negative_driver_isolation(&page);
}

fn assert_negative_driver_isolation(page: &QueryOptions) {
    // Isolated negative probe: shadowed driver and unimported CliRunner.invoke must draw NO
    // reach edges to workspace entrypoints (proving both in docs.invariant_without_test_reach).
    let neg_ws = FrameworkHarness::published(&[
        ("acdd.yaml", "roots: [app, tests]\ndocs: [docs]\n"),
        (
            "pyproject.toml",
            "[project]\nname = 'neg'\ndependencies = ['django>=5']\n",
        ),
        (
            ".acdd/frameworks/neg_drivers.toml",
            concat!(
                "test_drivers = [{ pattern = 'shadowed_cmd' }, { pattern = 'CliRunner.invoke' }]\n",
                "exported_entrypoints = [{ name = 'handler', activation = [{ kind = 'package', name = 'django' }] }]\n",
            ),
        ),
        (
            "app/mod.py",
            "def handler():\n    return 1\n\ndef shadowed_cmd():\n    return 2\n",
        ),
        (
            "docs/invariants.md",
            "# Invariants\n\n- INV-NO-DRIVER-REACH: [`handler`](../app/mod.py)\n",
        ),
        (
            "tests/test_neg.py",
            "def test_shadowed_driver():\n    shadowed_cmd()\n\ndef test_unimported_driver():\n    CliRunner.invoke('sync')\n",
        ),
    ]);
    let neg_conn = neg_ws.open();
    let neg_cats = [LintCategory::Docs];
    let neg_req = LintRequest {
        target: None,
        paths: None,
        categories: Some(&neg_cats),
        rule_ids: None,
        minimum_severity: None,
        architecture: None,
        workspace_root: Some(neg_ws.root()),
        page,
    };
    let neg_report = run_lint_with_diff(&neg_conn, &neg_req, None).expect("neg docs lint");
    let neg_inv: Vec<&str> = neg_report["items"]
        .as_array()
        .expect("neg items")
        .iter()
        .filter(|v| v["rule_id"].as_str() == Some("docs.invariant_without_test_reach"))
        .filter_map(|v| v["invariant"].as_str())
        .collect();
    assert!(
        neg_inv.contains(&"INV-NO-DRIVER-REACH"),
        "shadowed_cmd and unimported CliRunner.invoke must NOT credit handler reach: {neg_inv:?}"
    );
}
