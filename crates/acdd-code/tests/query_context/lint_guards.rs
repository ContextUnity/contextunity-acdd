//! Structural lint precision guards: each row pairs an exempted shape with the sibling that must still report.

use super::*;
use acdd_code::lint_contract::LintCategory;
use acdd_code::spectrum::lint::{run_lint_with_diff, LintRequest};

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
    let report =
        serde_json::to_value(run_lint_with_diff(&ws.open(), &request, None).unwrap()).unwrap();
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

#[cfg(all(feature = "lang-typescript", feature = "lang-json"))]
#[test]
fn minified_bundles_and_config_data_fact_budgets_enforce_degradation_and_parity() {
    use acdd_core::contracts::limits::ingestion::CONFIG_DATA_MAX_NON_MODULE_NODES;
    let json_with_keys = |count: usize| {
        let mut body = String::from("{\n");
        for i in 0..count {
            let comma = if i + 1 == count { "" } else { "," };
            body.push_str(&format!("  \"k{i}\": \"v{i}\"{comma}\n"));
        }
        body.push_str("}\n");
        body
    };
    let dense_js = "a=1;b=2;c=3;".repeat(250);
    let exact_json = json_with_keys(CONFIG_DATA_MAX_NON_MODULE_NODES);
    let over_json = json_with_keys(10_000);
    let gen_over_json = json_with_keys(CONFIG_DATA_MAX_NON_MODULE_NODES + 1);

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [vendor, locales]\n");
    ws.write("vendor/three.min.js", "export const v = 1;\n");
    ws.write("vendor/dense.js", &dense_js);
    ws.write("locales/exact.json", &exact_json);
    ws.write("locales/en.json", &over_json);
    ws.write("locales/gen.generated.json", &gen_over_json);

    let items = lint_items(&ws, &[LintCategory::Syntax]);
    let conn = ws.open();
    let roles = common::sqlite::query_strings(
        &conn,
        "SELECT path || '|' || file_role || '|' || generated FROM files ORDER BY path",
        [],
    );
    assert_eq!(
        roles,
        [
            "locales/en.json|production|0",
            "locales/exact.json|production|0",
            "locales/gen.generated.json|generated|1",
            "vendor/dense.js|generated|1",
            "vendor/three.min.js|generated|1",
        ]
    );
    let counts = common::sqlite::query_strings(
        &conn,
        "SELECT p.path || '|' || n.kind || '|' || count(*) FROM nodes n \
         JOIN path_dictionary p ON p.path_id = n.path_id \
         WHERE p.path LIKE 'locales/%' GROUP BY p.path, n.kind ORDER BY p.path, n.kind",
        [],
    );
    assert_eq!(
        counts,
        [
            "locales/en.json|module|1",
            &format!("locales/exact.json|field|{CONFIG_DATA_MAX_NON_MODULE_NODES}"),
            "locales/exact.json|module|1",
            "locales/gen.generated.json|module|1",
        ]
    );
    let budget_paths: Vec<&str> = items
        .iter()
        .filter(|v| v["rule_id"] == "syntax.fact_budget_exceeded")
        .filter_map(|v| v["path"].as_str())
        .collect();
    assert_eq!(budget_paths, ["locales/en.json"], "{items:#?}");

    // Incremental delta on minified bundle + over-budget JSON matches a fresh cold build output_root.
    acdd_code::store::commitments::verify(&conn).expect("cold seal matches");
    let cold_root: String = conn
        .query_row(
            "SELECT value FROM metadata WHERE key = 'output_root'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    drop(conn);
    let delta = ws.delta(&["vendor/dense.js", "locales/en.json"]);
    assert!(delta.get("changed_files").is_some(), "{delta}");
    let delta_conn = ws.open();
    acdd_code::store::commitments::verify(&delta_conn).expect("delta seal matches");
    let delta_root: String = delta_conn
        .query_row(
            "SELECT value FROM metadata WHERE key = 'output_root'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(delta_root, cold_root);

    // Explicit file_roles.production override restores Production for three.min.js.
    ws.write(
        "acdd.yaml",
        "roots: [vendor, locales]\nfile_roles:\n  production: [vendor/three.min.js]\n",
    );
    ws.build();
    let overridden = common::sqlite::query_strings(
        &ws.open(),
        "SELECT file_role || '|' || generated FROM files WHERE path = 'vendor/three.min.js'",
        [],
    );
    assert_eq!(overridden, ["production|0"]);
}

#[test]
fn non_config_data_module_fact_limit_reports_module_value_flow_message() {
    let ws = Workspace::new();
    ws.write("src/big.rs", "pub fn ok() -> usize { 1 }\n");
    ws.build();
    let conn = rusqlite::Connection::open(ws.db()).unwrap();
    conn.execute(
        "UPDATE nodes SET details = '{\"fact_limit_exceeded\":true}' WHERE kind = 'module'",
        [],
    )
    .unwrap();
    let report = serde_json::to_value(
        run_lint_with_diff(
            &conn,
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(&[LintCategory::Syntax]),
                rule_ids: Some(&["syntax.fact_budget_exceeded".to_owned()]),
                minimum_severity: None,
                architecture: None,
                workspace_root: Some(ws.root()),
                page: &options(50),
            },
            None,
        )
        .unwrap(),
    )
    .unwrap();
    let msgs: Vec<&str> = report["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["message"].as_str())
        .collect();
    assert!(
        msgs.iter().any(|m| m.contains("exceeded ValueFlow")),
        "{msgs:?}"
    );
    assert!(!msgs.iter().any(|m| m.contains("CONFIG_DATA")), "{msgs:?}");
}

#[test]
fn production_paths_reverse_bfs_parity_matrix() {
    let ws = Workspace::new();
    ws.write(
        "src/lib.rs",
        "pub fn prod_fn() -> i32 { 1 }\n\
         pub fn helper_a() -> i32 { helper_b() }\n\
         pub fn helper_b() -> i32 { helper_a() }\n",
    );
    ws.write(
        "tests/t.rs",
        "fn helper_test() -> i32 { helper_test_b() }\n\
         fn helper_test_b() -> i32 { helper_test() }\n\
         #[test] fn direct_prod() { let _ = crate::prod_fn(); }\n\
         #[test] fn cycle_only() { let _ = helper_test(); }\n\
         #[test] fn calls_possible() { let _ = 1; }\n\
         #[test] fn missing_dst() { let _ = 2; }\n\
         #[test] fn self_loop_possible() { let _ = 3; }\n\
         #[test] fn possible_calls_unknown() { let _ = 4; }\n",
    );
    ws.build();
    let conn = rusqlite::Connection::open(ws.db()).unwrap();
    let node_hash = |name: &str| -> i64 {
        conn.query_row(
            "SELECT node_hash FROM nodes WHERE name = ?1 LIMIT 1",
            [name],
            |r| r.get(0),
        )
        .unwrap()
    };
    let path_id: i64 = conn
        .query_row(
            "SELECT path_id FROM path_dictionary WHERE path = 'tests/t.rs'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let conf_id = |name: &str| -> i64 {
        conn.execute(
            "INSERT OR IGNORE INTO coverage_evidence(evidence) VALUES(?1)",
            [name],
        )
        .unwrap();
        conn.query_row(
            "SELECT evidence_id FROM coverage_evidence WHERE evidence = ?1",
            [name],
            |r| r.get(0),
        )
        .unwrap()
    };
    let exact = conf_id("exact");
    let possible = conf_id("possible");
    let prod_h = node_hash("prod_fn");
    let calls_poss_h = node_hash("calls_possible");
    let missing_dst_h = node_hash("missing_dst");
    let self_loop_h = node_hash("self_loop_possible");
    let poss_calls_h = node_hash("possible_calls_unknown");
    conn.execute_batch(&format!(
        "INSERT INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count) VALUES
           ({calls_poss_h},'calls',{prod_h},{path_id},5,{exact},{possible},1),
           ({missing_dst_h},'calls',-999999,{path_id},6,{exact},{exact},1),
           ({self_loop_h},'possible_calls',{self_loop_h},{path_id},7,{possible},{possible},1),
           ({poss_calls_h},'possible_calls',{prod_h},{path_id},8,{possible},{possible},1);"
    ))
    .unwrap();
    let report = serde_json::to_value(
        run_lint_with_diff(
            &conn,
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(&[LintCategory::Syntax]),
                rule_ids: Some(&["syntax.test_without_production_path".to_owned()]),
                minimum_severity: None,
                architecture: None,
                workspace_root: Some(ws.root()),
                page: &options(50),
            },
            None,
        )
        .unwrap(),
    )
    .unwrap();
    let mut flagged: Vec<&str> = report["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["symbol"].as_str())
        .collect();
    flagged.sort_unstable();
    assert_eq!(
        flagged,
        [
            "tests.t.calls_possible",
            "tests.t.cycle_only",
            "tests.t.missing_dst",
            "tests.t.self_loop_possible",
        ],
        "reverse BFS must match Liveness edge semantics: {report:#?}"
    );
}

#[test]
fn role_filtered_lint_skips_generated_and_doc_sources() {
    let ws = Workspace::new();
    ws.write("src/real.rs", "pub fn ok() -> i32 { 1 }\n");
    ws.write(
        "src/gen.generated.rs",
        "pub fn gen_bad() { let _ = std::fs::read(\"x\"); }\n",
    );
    ws.write("docs/guide.md", "# Guide\n\nSome prose.\n");
    ws.build();
    let conn = ws.open();
    let report = serde_json::to_value(
        run_lint_with_diff(
            &conn,
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(&[LintCategory::Syntax]),
                rule_ids: None,
                minimum_severity: None,
                architecture: None,
                workspace_root: Some(ws.root()),
                page: &options(50),
            },
            None,
        )
        .unwrap(),
    )
    .unwrap();
    let paths: Vec<&str> = report["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["path"].as_str())
        .collect();
    assert!(
        paths
            .iter()
            .all(|p| !p.ends_with(".generated.rs") && !p.ends_with(".md")),
        "lint must skip generated and documentation files: {paths:?}"
    );
}
