//! Multi-framework convention corpus (`AC-5`, `INV-CONVENTION-KEEPS-DEFECTS`).
//! Every row asserts exact `(rule_id, symbol)` findings: declared conventions emit 0
//! findings and at least one retained defect in the same framework stays reported.

use super::*;
use acdd_code::lint_contract::LintCategory;
use acdd_code::spectrum::lint::{run_lint_with_diff, LintRequest};
use acdd_core::response::{QueryOptions, ResponsePolicy};
use std::collections::BTreeSet;

fn lint_findings(workspace: &Workspace, rule_ids: &[String]) -> BTreeSet<(String, String)> {
    let conn = workspace.open();
    let cats = [
        LintCategory::Arch,
        LintCategory::DeadTails,
        LintCategory::Syntax,
    ];
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(100), 0, None, None)
        .expect("query options");
    let request = LintRequest {
        target: None,
        paths: None,
        categories: Some(&cats),
        rule_ids: Some(rule_ids),
        minimum_severity: None,
        architecture: None,
        workspace_root: Some(workspace.root()),
        page: &page,
    };
    let report = run_lint_with_diff(&conn, &request, None).expect("run lint");
    report["items"]
        .as_array()
        .expect("items array")
        .iter()
        .map(|v| {
            (
                v["rule_id"].as_str().unwrap_or_default().to_owned(),
                v["symbol"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

struct CorpusCase {
    name: &'static str,
    rules: &'static [&'static str],
    files: &'static [(&'static str, &'static str)],
    expected: &'static [(&'static str, &'static str)],
}

const PY_REQ: &str = "django\npydantic\nsqlalchemy\nsqlmodel\nattrs\nmsgspec\ncelery\nflask\nfastapi\nstarlette\ntyper\nclick\ntextual\nalembic\n";
const NEXT_PKG: &str = "{\"dependencies\":{\"next\":\"15.0.0\"}}";
const STORYBOOK_PKG: &str = "{\"dependencies\":{\"@storybook/react\":\"8.0.0\"}}";
const PLAIN_PKG: &str = "{\"dependencies\":{}}";

const FIELD_LEAK: &[&str] = &["arch.design_depth.field_leak"];
const DEAD_UNREACH: &[&str] = &["dead_tails.unreachable"];
const TEST_NOPATH: &[&str] = &["syntax.test_without_production_path"];

const CORPUS: &[CorpusCase] = &[
    CorpusCase {
        name: "django_drf_overrides_and_retained_dead",
        rules: DEAD_UNREACH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/views.py",
                "from rest_framework.views import APIView\nclass ItemView(APIView):\n    def get(self, req):\n        return req\n    def unused_helper(self):\n        return 1\n",
            ),
        ],
        expected: &[("dead_tails.unreachable", "app.views.ItemView.unused_helper")],
    },
    CorpusCase {
        name: "django_model_carrier_and_plain_leak",
        rules: FIELD_LEAK,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/models.py",
                "from django.db import models\nclass Order(models.Model):\n    status = 'new'\nclass PlainBox:\n    count = 0\ndef mutate(o: Order, p: PlainBox):\n    o.status = 'paid'\n    p.count = 1\n",
            ),
        ],
        expected: &[(
            "arch.design_depth.field_leak",
            "field:app/models.py:5:app.models.PlainBox.count",
        )],
    },
    CorpusCase {
        name: "django_test_driver_and_plain_test",
        rules: TEST_NOPATH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/cmd.py",
                "from django.urls import path\ndef index():\n    return 1\nurlpatterns = [path('x/', index)]\n",
            ),
            (
                "tests/test_cmd.py",
                "from django.core.management import call_command\ndef test_driven():\n    call_command('cmd')\ndef test_orphan():\n    assert 1 == 1\n",
            ),
        ],
        expected: &[(
            "syntax.test_without_production_path",
            "tests.test_cmd.test_orphan",
        )],
    },
    CorpusCase {
        name: "pydantic_carrier_and_decorator",
        rules: FIELD_LEAK,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/dto.py",
                "from pydantic import BaseModel\nfrom pydantic.dataclasses import dataclass\nclass UserDto(BaseModel):\n    name = ''\n@dataclass\nclass Point:\n    x = 0\nclass PlainState:\n    flag = False\ndef touch(u: UserDto, pt: Point, s: PlainState):\n    u.name = 'a'\n    pt.x = 1\n    s.flag = True\n",
            ),
        ],
        expected: &[(
            "arch.design_depth.field_leak",
            "field:app/dto.py:9:app.dto.PlainState.flag",
        )],
    },
    CorpusCase {
        name: "sqlalchemy_carrier_and_plain_leak",
        rules: FIELD_LEAK,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/db.py",
                "from sqlalchemy.orm import DeclarativeBase\nclass Row(DeclarativeBase):\n    label = ''\nclass Bag:\n    label = ''\ndef touch(r: Row, b: Bag):\n    r.label = 'x'\n    b.label = 'y'\n",
            ),
        ],
        expected: &[(
            "arch.design_depth.field_leak",
            "field:app/db.py:5:app.db.Bag.label",
        )],
    },
    CorpusCase {
        name: "sqlmodel_carrier_and_plain_leak",
        rules: FIELD_LEAK,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/db.py",
                "from sqlmodel import SQLModel\nclass Hero(SQLModel):\n    name = ''\nclass Bag:\n    name = ''\ndef touch(h: Hero, b: Bag):\n    h.name = 'x'\n    b.name = 'y'\n",
            ),
        ],
        expected: &[(
            "arch.design_depth.field_leak",
            "field:app/db.py:5:app.db.Bag.name",
        )],
    },
    CorpusCase {
        name: "attrs_carrier_and_plain_leak",
        rules: FIELD_LEAK,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/data.py",
                "import attrs\n@attrs.define\nclass Cfg:\n    host = ''\nclass Bag:\n    host = ''\ndef touch(c: Cfg, b: Bag):\n    c.host = 'h'\n    b.host = 'h'\n",
            ),
        ],
        expected: &[(
            "arch.design_depth.field_leak",
            "field:app/data.py:6:app.data.Bag.host",
        )],
    },
    CorpusCase {
        name: "msgspec_carrier_and_plain_leak",
        rules: FIELD_LEAK,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/msg.py",
                "import msgspec\nclass Event(msgspec.Struct):\n    kind = ''\nclass Bag:\n    kind = ''\ndef touch(e: Event, b: Bag):\n    e.kind = 'k'\n    b.kind = 'k'\n",
            ),
        ],
        expected: &[(
            "arch.design_depth.field_leak",
            "field:app/msg.py:5:app.msg.Bag.kind",
        )],
    },
    CorpusCase {
        name: "celery_task_override_and_dead_helper",
        rules: DEAD_UNREACH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/tasks.py",
                "from celery import Task\nclass SendTask(Task):\n    def run(self):\n        return 1\n    def dead_helper(self):\n        return 2\n",
            ),
        ],
        expected: &[("dead_tails.unreachable", "app.tasks.SendTask.dead_helper")],
    },
    CorpusCase {
        name: "flask_driver_and_plain_test",
        rules: TEST_NOPATH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/web.py",
                "from flask import Flask\napp = Flask(__name__)\n@app.get('/ping')\ndef ping():\n    return 'ok'\n",
            ),
            (
                "tests/test_web.py",
                "from flask.testing import FlaskClient\ndef test_ping():\n    c = FlaskClient(None)\n    c.get('/ping')\ndef test_plain():\n    assert 1 == 1\n",
            ),
        ],
        expected: &[(
            "syntax.test_without_production_path",
            "tests.test_web.test_plain",
        )],
    },
    CorpusCase {
        name: "fastapi_driver_and_plain_test",
        rules: TEST_NOPATH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/api.py",
                "from fastapi import FastAPI\napp = FastAPI()\n@app.get('/ok')\ndef ok():\n    return {'ok': True}\n",
            ),
            (
                "tests/test_api.py",
                "from fastapi.testclient import TestClient\ndef test_ok():\n    c = TestClient(None)\n    c.get('/ok')\ndef test_plain():\n    assert 1 == 1\n",
            ),
        ],
        expected: &[(
            "syntax.test_without_production_path",
            "tests.test_api.test_plain",
        )],
    },
    CorpusCase {
        name: "starlette_middleware_override_and_dead",
        rules: DEAD_UNREACH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/mw.py",
                "from starlette.middleware.base import BaseHTTPMiddleware\nclass Mw(BaseHTTPMiddleware):\n    def dispatch(self, req, call_next):\n        return call_next(req)\n    def unused(self):\n        return 0\n",
            ),
        ],
        expected: &[("dead_tails.unreachable", "app.mw.Mw.unused")],
    },
    CorpusCase {
        name: "typer_callback_and_driver",
        rules: TEST_NOPATH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/cli.py",
                "import typer\napp = typer.Typer()\n@app.callback()\ndef main():\n    return 0\n",
            ),
            (
                "tests/test_cli.py",
                "from typer.testing import CliRunner\ndef test_cli():\n    r = CliRunner()\n    r.invoke(None, [])\ndef test_plain():\n    assert 1 == 1\n",
            ),
        ],
        expected: &[(
            "syntax.test_without_production_path",
            "tests.test_cli.test_plain",
        )],
    },
    CorpusCase {
        name: "click_group_and_driver",
        rules: TEST_NOPATH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/cli.py",
                "import click\n@click.group()\ndef cli():\n    return 0\n",
            ),
            (
                "tests/test_cli.py",
                "from click.testing import CliRunner\ndef test_cli():\n    r = CliRunner()\n    r.invoke(None, [])\ndef test_plain():\n    assert 1 == 1\n",
            ),
        ],
        expected: &[(
            "syntax.test_without_production_path",
            "tests.test_cli.test_plain",
        )],
    },
    CorpusCase {
        name: "textual_overrides_and_dead_helper",
        rules: DEAD_UNREACH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/ui.py",
                "from textual.app import App\nclass Ui(App):\n    def compose(self):\n        return []\n    def action_save(self):\n        return 1\n    def dead_helper(self):\n        return 2\n",
            ),
        ],
        expected: &[("dead_tails.unreachable", "app.ui.Ui.dead_helper")],
    },
    CorpusCase {
        name: "alembic_exports_and_dead_helper",
        rules: DEAD_UNREACH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/migrations.py",
                "def upgrade():\n    return 1\ndef downgrade():\n    return 2\ndef dead_helper():\n    return 3\n",
            ),
        ],
        expected: &[("dead_tails.unreachable", "app.migrations.dead_helper")],
    },
    CorpusCase {
        name: "gridviewspec_host_overrides_and_dead",
        rules: DEAD_UNREACH,
        files: &[
            (
                "app/host.py",
                "from grid_view_spec.backends.django.host import DjangoGridViewHost\nclass Host(DjangoGridViewHost):\n    def translate(self, k):\n        return k\n    def unused_host_helper(self):\n        return 0\n",
            ),
        ],
        expected: &[(
            "dead_tails.unreachable",
            "app.host.Host.unused_host_helper",
        )],
    },
    CorpusCase {
        name: "django_admin_action_and_dead_helper",
        rules: DEAD_UNREACH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/admin.py",
                "from django.contrib import admin\n@admin.action(description='Mark active')\ndef mark_active(modeladmin, request, queryset):\n    return queryset\ndef unused_admin_helper():\n    return 0\n",
            ),
        ],
        expected: &[("dead_tails.unreachable", "app.admin.unused_admin_helper")],
    },
    CorpusCase {
        name: "django_test_model_subclass_orm_reach",
        rules: TEST_NOPATH,
        files: &[
            ("requirements.txt", PY_REQ),
            (
                "app/models.py",
                "from django.db import models\nclass BaseEntry(models.Model):\n    note = ''\n",
            ),
            (
                "tests/kapp/models.py",
                "from django.db import models\nfrom app.models import BaseEntry\nclass KernelEntry(BaseEntry):\n    extra = ''\nclass TestOnlyModel(models.Model):\n    extra = ''\n",
            ),
            (
                "tests/test_kernel.py",
                "from tests.kapp.models import KernelEntry, TestOnlyModel\ndef test_reaches_prod_base():\n    KernelEntry.objects.create(note='ok')\ndef test_only_model_stays_reported():\n    TestOnlyModel.objects.create(extra='x')\n",
            ),
        ],
        expected: &[(
            "syntax.test_without_production_path",
            "tests.test_kernel.test_only_model_stays_reported",
        )],
    },
    CorpusCase {
        name: "nextjs_exports_active",
        rules: DEAD_UNREACH,
        files: &[
            ("package.json", NEXT_PKG),
            (
                "app/page.ts",
                "export default function Page() { return 0; }\nexport function generateMetadata() { return {}; }\nexport function GET() { return 1; }\nexport function unusedNextHelper() { return 2; }\n",
            ),
        ],
        expected: &[("dead_tails.unreachable", "app.page.unusedNextHelper")],
    },
    CorpusCase {
        name: "nextjs_exports_inactive_without_package",
        rules: DEAD_UNREACH,
        files: &[
            ("package.json", PLAIN_PKG),
            (
                "app/page.ts",
                "export default function Page() { return 0; }\nexport function generateMetadata() { return {}; }\nexport function unusedNextHelper() { return 2; }\n",
            ),
        ],
        expected: &[
            ("dead_tails.unreachable", "app.page.Page"),
            ("dead_tails.unreachable", "app.page.generateMetadata"),
            ("dead_tails.unreachable", "app.page.unusedNextHelper"),
        ],
    },
    CorpusCase {
        name: "storybook_exports_active",
        rules: DEAD_UNREACH,
        files: &[
            ("package.json", STORYBOOK_PKG),
            (
                "app/Button.stories.ts",
                "export default function ButtonMeta() { return {}; }\nexport function deadStoryHelper() { return 1; }\n",
            ),
        ],
        expected: &[(
            "dead_tails.unreachable",
            "app.Button.stories.deadStoryHelper",
        )],
    },
    CorpusCase {
        name: "storybook_exports_inactive_without_package",
        rules: DEAD_UNREACH,
        files: &[
            ("package.json", PLAIN_PKG),
            (
                "app/Button.stories.ts",
                "export default function ButtonMeta() { return {}; }\nexport function deadStoryHelper() { return 1; }\n",
            ),
        ],
        expected: &[
            ("dead_tails.unreachable", "app.Button.stories.ButtonMeta"),
            (
                "dead_tails.unreachable",
                "app.Button.stories.deadStoryHelper",
            ),
        ],
    },
    CorpusCase {
        name: "local_django_override_disabled",
        rules: FIELD_LEAK,
        files: &[
            ("requirements.txt", PY_REQ),
            (".acdd/frameworks/django.toml", "enabled = false\n"),
            (
                "app/models.py",
                "from django.db import models\nclass Order(models.Model):\n    status = 'new'\ndef mutate(o: Order):\n    o.status = 'paid'\n",
            ),
        ],
        expected: &[(
            "arch.design_depth.field_leak",
            "field:app/models.py:3:app.models.Order.status",
        )],
    },
];

#[cfg(all(feature = "lang-python", feature = "lang-typescript"))]
#[test]
fn multi_framework_convention_corpus_keeps_defects() {
    let mut failures = Vec::new();
    for case in CORPUS {
        let mut all_files = vec![("acdd.yaml", "roots: [app, tests]\n")];
        all_files.extend_from_slice(case.files);
        let workspace = FrameworkHarness::published(&all_files);
        let rule_ids: Vec<String> = case.rules.iter().map(|s| (*s).to_owned()).collect();
        let actual = lint_findings(&workspace, &rule_ids);
        let expected: BTreeSet<(String, String)> = case
            .expected
            .iter()
            .map(|(r, s)| ((*r).to_owned(), (*s).to_owned()))
            .collect();
        if actual != expected {
            failures.push(format!(
                "{}: actual={actual:?} expected={expected:?}",
                case.name
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "corpus mismatches:\n{}",
        failures.join("\n")
    );
}
