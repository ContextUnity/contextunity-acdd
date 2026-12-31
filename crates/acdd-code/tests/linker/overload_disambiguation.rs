#![cfg(all(feature = "lang-python", feature = "lang-typescript"))]

use crate::common::Workspace;
use acdd_code::{ast, store::reader};
use std::collections::BTreeMap;

#[test]
fn implicit_fields_does_not_create_phantom_fields_for_methods() {
    let python = r#"
class Category:
    def move(self, target):
        return target

    def process(self):
        self.move("up")
        self.real_field = 42
        self.move = "override"
"#;

    let facts = ast::extract("category.py", "python", python).unwrap();
    let move_fields: Vec<_> = facts
        .nodes
        .iter()
        .filter(|n| n.kind == acdd_code::models::tags::NodeKind::Field && n.name == "move")
        .collect();
    assert_eq!(
        move_fields.len(),
        0,
        "Method calls or assignments matching method name must NOT create phantom fields"
    );

    let real_field = facts
        .nodes
        .iter()
        .find(|n| n.kind == acdd_code::models::tags::NodeKind::Field && n.name == "real_field");
    assert!(real_field.is_some(), "Real assignment must create a field");
}

#[test]
fn overload_and_stub_node_details_flagged_correctly() {
    let python = r#"
from typing import overload, TYPE_CHECKING

class Service:
    @overload
    def run(self, flag: int) -> int: ...

    @overload
    def run(self, flag: str) -> str:
        pass

    def run(self, flag):
        return flag

if TYPE_CHECKING:
    def type_check_only_helper():
        pass
"#;

    for (path, lang, src, sym) in [
        ("service.py", "python", python, "run"),
        (
            "service.ts",
            "typescript",
            "class TsService {\n    compute(x: number): number;\n    compute(x: string): string;\n    compute(x: any): any {\n        return x;\n    }\n}\n",
            "compute",
        ),
    ] {
        let extracted = ast::extract(path, lang, src).unwrap();
        let overloads: Vec<_> = extracted.nodes.iter().filter(|n| n.name == sym).collect();
        assert_eq!(overloads.len(), 3, "{path}");
        for idx in [0, 1] {
            assert_eq!(overloads[idx].details["is_overload"], true, "{path}[{idx}]");
            assert_eq!(overloads[idx].details["is_stub"], true, "{path}[{idx}]");
        }
        assert!(overloads[2].details.get("is_overload").is_none(), "{path}");
        assert!(overloads[2].details.get("is_stub").is_none(), "{path}");
        if path == "service.py" {
            let helper = extracted
                .nodes
                .iter()
                .find(|n| n.name == "type_check_only_helper")
                .unwrap();
            assert_eq!(helper.details["is_stub"], true);
        }
    }
}

#[test]
fn linker_resolves_calls_to_runtime_implementation_without_ambiguity() {
    let python_service = r#"
from typing import overload

@overload
def compute(x: int) -> int: ...

@overload
def compute(x: str) -> str: ...

def compute(x):
    return x

class Calculator:
    @overload
    def calc(self, x: int) -> int: ...

    @overload
    def calc(self, x: str) -> str: ...

    def calc(self, x):
        return x

    def run(self):
        self.calc(10)

def caller(c: Calculator):
    compute(10)
    c.calc(10)
"#;

    let facts = ast::extract("calc.py", "python", python_service).unwrap();
    let mut all = BTreeMap::new();
    all.insert("calc.py".to_string(), facts);

    let graph = crate::common::link_facts(&all);

    // 1. Direct function call to overloaded function
    let compute_cov = graph
        .coverage
        .iter()
        .find(|c| c.expression == "compute")
        .expect("Must have coverage for compute call");
    assert_eq!(
        compute_cov.status, "resolved",
        "Overloaded function call must resolve to runtime implementation"
    );

    // 2. Method call on self
    let self_calc_cov = graph
        .coverage
        .iter()
        .find(|c| c.expression == "self.calc")
        .expect("Must have coverage for self.calc call");
    assert_eq!(
        self_calc_cov.status, "resolved",
        "self.calc call must resolve to runtime implementation"
    );

    // 3. Method call on typed parameter
    let client_calc_cov = graph
        .coverage
        .iter()
        .find(|c| c.expression == "c.calc")
        .expect("Must have coverage for c.calc call");
    assert_eq!(
        client_calc_cov.status, "resolved",
        "c.calc call on typed receiver must resolve to runtime implementation"
    );
}

#[test]
fn reader_disambiguation_pipeline_resolves_selectors() {
    let workspace = Workspace::new();
    let python = r#"
from typing import overload

class Category:
    @overload
    def move(self, dir: str) -> bool: ...

    def move(self, dir):
        # Full runtime implementation
        print("moving")
        return True

def caller(c: Category):
    c.move("left")
"#;

    workspace.write("cat.py", python);
    workspace.build();
    let conn = workspace.open();

    // Selecting "Category.move" must resolve directly to the runtime method without error
    let node = crate::common::select_node(&conn, "Category.move")
        .expect("Category.move must resolve without ambiguous error");
    assert_eq!(node["name"], "move");
    assert_eq!(node["kind"], "method");
    assert_eq!(
        node["line"], 8,
        "Must resolve to runtime implementation on line 8"
    );

    // Also inspect must succeed
    let page = acdd_core::response::QueryOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        Some(100),
        0,
        None,
        None,
    )
    .unwrap();
    let inspected = reader::inspect_paged_with_path(&conn, "Category.move", None, false, &page)
        .expect("inspect Category.move must succeed");
    assert_eq!(inspected.node.id.as_str(), node["id"].as_str().unwrap());
}
