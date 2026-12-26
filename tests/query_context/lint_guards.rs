//! Structural lint precision guards: each row pairs an exempted shape with the sibling that must still report.

use super::*;
use acdd_index::db::lint::{run_lint_with_diff, LintRequest};
use acdd_lint::LintCategory;

/// Builds `ws` and returns the findings of `categories` under its own lint configuration.
fn lint_items(ws: &Workspace, categories: &[LintCategory]) -> Vec<Value> {
    ws.build();
    let adapter = acdd_core::config::load_adapter(ws.root(), None).unwrap();
    let config = common::lint_of(ws.root(), &adapter);
    let request = LintRequest {
        target: None,
        paths: None,
        categories: Some(categories),
        rule_ids: None,
        minimum_severity: None,
        architecture: Some(&config),
        workspace_root: Some(ws.root()),
        page: &options(100),
    };
    let report = run_lint_with_diff(&ws.open(), &request, None).unwrap();
    report["items"].as_array().unwrap().clone()
}

#[test]
fn structural_lint_guard_matrix() {
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        "pyproject.toml",
        "[project]\nname = \"shop\"\nversion = \"0.1.0\"\n",
    );
    // Nested `Meta` classes are keyed by owner; same-named top-level types still collide.
    // Public `Parent.Inner` homonyms collide; `_Private.Inner` does not.
    for (path, owner) in [("shop/order.py", "Order"), ("shop/invoice.py", "Invoice")] {
        ws.write(
            path,
            &format!(
                "class {owner}:\n    class Meta:\n        ordering = 1\n\n\
                 class Parent:\n    class Inner:\n        pass\n\n\
                 class _Private:\n    class Inner:\n        pass\n\n\
                 class Shared:\n    pass\n"
            ),
        );
    }
    // Mutating a data carrier's field leaks nothing; a domain entity still does.
    ws.write(
        "shop/models.py",
        "from dataclasses import dataclass\nfrom django.db import models\nfrom pydantic import BaseModel\n\n\
         @dataclass\nclass Row:\n    total: int = 0\n\n\
         class Payload(BaseModel):\n    total: int = 0\n\n\
         class Record(models.Model):\n    total: int = 0\n\n\
         class Account:\n    total: int = 0\n",
    );
    ws.write(
        "shop/mutate.py",
        "from shop.models import Account, Payload, Record, Row\n\n\
         def touch(row: Row, payload: Payload, record: Record, account: Account):\n\
         \x20   row.total = 1\n    payload.total = 1\n    record.total = 1\n    account.total = 1\n",
    );
    // A public option tests set by name is library surface; a private one is a test seam. Overrides (incl.
    // transitive multi-hop), dunders, mutations, external calls, and `main` are not pass-through layers;
    // a plain wrapper or `_helper` is, also on a subclass that adds a non-override method.
    ws.write(
        "shop/net.py",
        "import ast\n\
         from html.parser import HTMLParser\n\
         import logging\n\
         from shop.models import Account\n\
         logger = logging.getLogger(__name__)\n\n\
         def fetch(url, timeout=30):\n    return url\n\n\
         def _probe(url, hook=None):\n    return url\n\n\
         def use():\n    return fetch(1), _probe(1)\n\n\
         def inner(x):\n    return x\n\n\
         def plain_wrapper(x):\n    return inner(x)\n\n\
         def typed_wrapper(x: str) -> str:\n    return inner(x)\n\n\
         def _helper_wrapper(x):\n    return inner(x)\n\n\
         def mutating_wrapper(order: Account):\n    order.total = 1\n    return inner(order)\n\n\
         def logging_wrapper(x):\n    logger.info(x)\n    return inner(x)\n\n\
         def feeder(tree, x):\n    tree.feed(x)\n    return inner(x)\n\n\
         def main(x):\n    return inner(x)\n\n\
         class MyParser(HTMLParser):\n    def handle_startendtag(self, tag, attrs):\n        return inner(tag)\n\n\
         class MyVisitor(ast.NodeVisitor):\n    def visit_Name(self, node):\n        return inner(node)\n\n\
         class Base:\n    def teardown(self, x):\n        return x\n\n\
         class Middle(Base):\n    pass\n\n\
         class Leaf(Middle):\n    def teardown(self, x):\n        return inner(x)\n\n\
         class Lone(Middle):\n    def shutdown(self, x):\n        return inner(x)\n\n\
         class Hooked(Base):\n    def __init__(self, x):\n        inner(x)\n\n\
         \x20   def __enter__(self, x):\n        return inner(x)\n\n\
         \x20   def setup(self, x):\n        return inner(x)\n\n\
         \x20   def teardown(self, x):\n        return inner(x)\n\n\
         class DeadBase:\n    def unused(self):\n        return 1\n\n\
         class DeadSub(DeadBase):\n    def unused(self):\n        return 2\n",
    );
    ws.write(
        "tests/test_net.py",
        "import asyncio\nimport time\nfrom shop.net import fetch, _probe\n\n\
         def test_options():\n    assert fetch(1, timeout=1) == _probe(1, hook=2)\n\n\
         async def test_yields():\n    await asyncio.sleep(0)\n    assert use() == 1\n\n\
         def test_waits():\n    time.sleep(1)\n    assert use() == 1\n\n\
         def test_outcomes(result):\n    result.assert_outcomes(passed=1)\n\n\
         def test_fails():\n    pytest.fail('unreachable')\n",
    );
    // Short guard loops, `main`, and PEP 562 module hooks repeat by convention;
    // a short signature pair without a loop does not.
    for path in ["shop/first.py", "shop/second.py"] {
        ws.write(
            path,
            "def __getattr__(name):\n    return name\n\n\
             def __dir__():\n    return []\n\n\
             def guard(items):\n    for item in items:\n        if not item:\n            return False\n\
             \x20   return True\n\ndef main(argv):\n    return argv\n\ndef convert(value):\n    return value\n\n\
             def pick(rows):\n    if not rows:\n        return None\n    if rows[0]:\n        return rows\n    return []\n",
        );
    }
    // Sync helpers are not reuse candidates for async probes.
    let body = |prefix: &str, name: &str, last: &str| {
        format!(
            "{prefix}def {name}(rows):\n    total = 0\n    seen = set()\n    for row in rows:\n        \
             seen.add(row.key)\n    total += len(seen)\n    log(total)\n{last}"
        )
    };
    ws.write(
        "shop/owner.py",
        &body("", "count_rows", "    return total\n"),
    );
    ws.write(
        "shop/probe_async.py",
        &body(
            "async ",
            "count_async",
            "    notify(seen)\n    store(rows)\n    return seen\n",
        ),
    );
    ws.write(
        "shop/probe_sync.py",
        &body(
            "",
            "count_again",
            "    emit(seen)\n    keep(rows)\n    return rows\n",
        ),
    );
    let items = lint_items(
        &ws,
        &[
            LintCategory::Arch,
            LintCategory::Syntax,
            LintCategory::Duplicates,
            LintCategory::DeadTails,
        ],
    );
    let reported = |rule: &str, needle: &str| {
        items.iter().any(|v| {
            v["rule_id"] == rule && v["message"].as_str().is_some_and(|m| m.contains(needle))
        })
    };
    let homonym = "syntax.intra_crate_type_homonym";
    let leak = "arch.design_depth.field_leak";
    let option = "arch.design_depth.test_only_param";
    let wrapper = "arch.design_depth.pass_through";
    let strength = "syntax.test_strength";
    let signature = "duplicates.signature_homonym";
    let hint = "duplicates.reuse_hint";
    let dead = "dead_tails.unreachable";
    for (rule, needle, expected) in [
        (homonym, "'Meta'", false),
        (homonym, ".Meta'", false),
        (homonym, "'Parent.Inner'", true),
        (homonym, "'_Private.Inner'", false),
        (homonym, "type 'Shared'", true),
        (leak, "'Row.total'", false),
        (leak, "'Payload.total'", false),
        (leak, "'Record.total'", false),
        (leak, "'Account.total'", true),
        (option, "'timeout'", false),
        (option, "'hook'", true),
        (wrapper, "plain_wrapper", true),
        (wrapper, "typed_wrapper", true),
        (wrapper, "_helper_wrapper", true),
        (wrapper, "mutating_wrapper", false),
        (wrapper, "logging_wrapper", false),
        (wrapper, "feeder", false),
        (wrapper, "MyParser.handle_startendtag", false),
        (dead, "MyParser.handle_startendtag", false),
        (wrapper, "MyVisitor.visit_Name", false),
        (dead, "MyVisitor.visit_Name", false),
        (wrapper, "shop.net.main", false),
        (wrapper, "Leaf.teardown", false),
        (wrapper, "Lone.shutdown", true),
        (wrapper, "Hooked.__init__", false),
        (wrapper, "Hooked.__enter__", false),
        (wrapper, "Hooked.setup", true),
        (wrapper, "Hooked.teardown", false),
        (dead, "DeadSub.unused", true),
        (
            strength,
            "'tests.test_net.test_yields' uses a wall-clock sleep",
            false,
        ),
        (
            strength,
            "'tests.test_net.test_waits' uses a wall-clock sleep",
            true,
        ),
        (strength, "test_outcomes", false),
        (strength, "test_fails", false),
        (signature, "`guard(items)`", false),
        (signature, "`__getattr__(name)`", false),
        (signature, "`main(argv)`", false),
        (signature, "`convert(value)`", true),
        (signature, "`pick(rows)`", true),
        (hint, "'count_again' resembles 'count_rows'", true),
        (hint, "'count_async' resembles 'count_rows'", false),
    ] {
        assert_eq!(
            reported(rule, needle),
            expected,
            "{rule} {needle}: {items:#?}"
        );
    }
}

#[test]
fn block_duplicates_subsume_contained_windows() {
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    let shared = |count: usize| {
        (0..count)
            .map(|i| format!("    step_{i} = load(rows, {i})\n"))
            .collect::<String>()
    };
    // Padding of a distinct token count per statement keeps the callables too different to match as a whole.
    let padding = |first: usize| {
        (first..first + 20)
            .map(|arity| format!("    pad({})\n", vec!["rows"; arity].join(", ")))
            .collect::<String>()
    };
    // `alpha` and `beta` share a twelve-statement run of which `gamma` holds the first eleven: the window only
    // the pair shares lies over 80% inside the three-way run of another length bucket. `delta` holds the first
    // six, which covers far less than that, so it stays a distinct finding.
    for (name, count, first) in [("alpha", 12, 1), ("beta", 12, 30), ("gamma", 11, 60)] {
        ws.write(
            format!("app/{name}.py"),
            &format!("def {name}(rows):\n{}{}", shared(count), padding(first)),
        );
    }
    ws.write(
        "app/delta.py",
        &format!("def delta(rows):\n{}{}", shared(6), padding(90)),
    );
    let items = lint_items(&ws, &[LintCategory::Duplicates]);
    let mut blocks: Vec<&str> = items
        .iter()
        .filter(|v| v["rule_id"] == "duplicates.block")
        .filter_map(|v| v["message"].as_str())
        .collect();
    blocks.sort_unstable();
    assert_eq!(blocks.len(), 2, "{blocks:#?}");
}
