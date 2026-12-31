//! Visibility tiers, outer dead roots, implicit entrypoints, and lexical-scope Rust imports over persisted builds.

use super::harness::{fixture_workspace, query_strings};

/// `(rule, symbol)` of every finding the `rules` report, symbols reduced to the path below the package.
fn findings(
    files: &[(&str, &str)],
    rules: &[&str],
) -> (Vec<(String, String)>, rusqlite::Connection) {
    let workspace = fixture_workspace(files);
    let connection = workspace.build_and_open();
    let page = acdd_core::response::QueryOptions {
        limit: 100,
        offset: 0,
        detail: acdd_core::response::Detail::Compact,
        generation: None,
    };
    let rules: Vec<String> = rules.iter().map(|rule| (*rule).to_owned()).collect();
    let lint = acdd_code::spectrum::lint::run_lint_with_diff(
        &connection,
        &acdd_code::spectrum::lint::LintRequest {
            target: None,
            paths: None,
            categories: Some(&[
                acdd_code::lint_contract::LintCategory::Arch,
                acdd_code::lint_contract::LintCategory::DeadTails,
            ]),
            rule_ids: Some(&rules),
            minimum_severity: Some(acdd_code::lint_contract::LintSeverity::Warn),
            architecture: None,
            workspace_root: Some(workspace.root()),
            page: &page,
        },
        None,
    )
    .unwrap();
    let mut found: Vec<_> = lint["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let rule = item["rule_id"].as_str().unwrap();
            let symbol = item["symbol"]
                .as_str()
                .or_else(|| item["target"].as_str())
                .unwrap_or_default();
            (rule.to_owned(), symbol.to_owned())
        })
        .collect();
    found.sort();
    (found, connection)
}

fn owned(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(rule, symbol)| ((*rule).to_owned(), (*symbol).to_owned()))
        .collect()
}

#[cfg(feature = "lang-python")]
#[test]
fn file_and_barrel_visibility_counts_uses_and_not_imports() {
    const OVER_WIDE: &str = "arch.design_depth.over_wide_visibility";
    let (found, _) = findings(
        &[
            ("acdd.yaml", "roots: [.]\n"),
            ("pkg/__init__.py", "from pkg.lib import barreled, reexported\n"),
            (
                "pkg/lib.py",
                "def local_only():\n    pass\n\ndef imported_only():\n    pass\n\ndef used():\n    local_only()\n    imported_only()\n\ndef reexported():\n    pass\n\ndef barreled():\n    pass\n\ndef dead_used():\n    pass\n\nreexported()\nbarreled()\ndead_used()\n",
            ),
            (
                "pkg/user.py",
                "from pkg import barreled\nfrom pkg.lib import dead_used, imported_only, used\n\ndef _orphan():\n    dead_used()\n\ndef main():\n    used()\n    barreled()\n\nif __name__ == \"__main__\":\n    main()\n",
            ),
        ],
        &[OVER_WIDE],
    );
    // A sibling file's call counts, also through a barrel; an unused import, barrel re-export, or
    // call from unreachable code does not.
    assert_eq!(
        found,
        owned(&[
            (OVER_WIDE, "pkg.lib.dead_used"),
            (OVER_WIDE, "pkg.lib.imported_only"),
            (OVER_WIDE, "pkg.lib.local_only"),
            (OVER_WIDE, "pkg.lib.reexported"),
        ])
    );
}

#[cfg(feature = "lang-python")]
#[test]
fn dead_tails_report_outer_roots_and_credit_implicit_entrypoints() {
    const DEAD: &str = "dead_tails.unreachable";
    const PHANTOM: &str = "dead_tails.phantom_tested";
    let main = r#"import importlib.util
import logging
from typing import Generic, Protocol, TypeVar, overload

from pkg.config import Config


def register(fn):
    return fn


@register
def decorated():
    pass


class Handler(logging.Handler):
    def emit(self, record):
        pass

    def _private(self):
        pass


class Box(Generic[TypeVar("T")]):
    def boxed(self):
        pass


def aliased():
    pass


def subscripted():
    pass


def factory():
    def closure():
        pass

    return closure


HANDLER = aliased
LOOKUP = {"a": subscripted}


class Port(Protocol):
    def send(self) -> None: ...


@overload
def convert(value: int) -> int: ...
def convert(value):
    return value


def outer_tested():
    def inner():
        def innermost():
            pass
        innermost()
    inner()


def outer_unused():
    def nested():
        pass


def from_table():
    pass


TABLE = {"k": from_table}


def export_rows():
    pass


def tuple_local():
    pass


def local_default():
    pass


class RowAdmin:
    actions = [export_rows]
    extra = (tuple_local,)
    name = Column(default=local_default)

def main():
    Config.model_validate({})
    convert(1)
    spec = importlib.util.spec_from_file_location("plugin", "pkg/plugin.py")
    module = importlib.util.module_from_spec(spec)
    module.activate()
    HANDLER()
    LOOKUP["a"]()
    factory()()


if __name__ == "__main__":
    main()
"#;
    let (found, connection) = findings(
        &[
            ("acdd.yaml", "roots: [.]\n"),
            ("pkg/__init__.py", ""),
            (
                "pkg/config.py",
                "from pydantic import BaseModel\n\nclass Config(BaseModel):\n    name: str = \"\"\n",
            ),
            ("pkg/cli.py", "import typer\n\napp = typer.Typer()\n"),
            (
                "tests/test_cli.py",
                "from typer.testing import CliRunner\n\nfrom pkg.cli import app\n\ndef test_cli():\n    CliRunner().invoke(app)\n",
            ),
            ("pkg/plugin.py", "def activate():\n    pass\n"),
            // Homonyms of the credited names stay dead.
            (
                "pkg/other.py",
                "def activate():\n    pass\n\ndef export_rows():\n    pass\n\ndef from_table():\n    pass\n",
            ),
            ("pkg/tool.py", "def run_tool():\n    pass\n"),
            (
                "tests/test_tool.py",
                "from importlib.util import module_from_spec, spec_from_file_location\nfrom pathlib import Path\n\nSCRIPT = Path(__file__).parents[1] / \"pkg\" / \"tool.py\"\n\ndef test_tool():\n    spec = spec_from_file_location(\"tool\", SCRIPT)\n    mod = module_from_spec(spec)\n    mod.run_tool()\n",
            ),
            ("pkg/main.py", main),
            (
                "tests/test_main.py",
                "from pkg.main import outer_tested\n\ndef test_outer():\n    outer_tested()\n",
            ),
        ],
        &[DEAD, PHANTOM],
    );
    assert_eq!(
        found,
        owned(&[
            (PHANTOM, "pkg.main.outer_tested"),
            (PHANTOM, "pkg.tool.run_tool"),
            (DEAD, "pkg.main.Box.boxed"),
            (DEAD, "pkg.main.Handler._private"),
            (DEAD, "pkg.main.outer_unused"),
            (DEAD, "pkg.other.activate"),
            (DEAD, "pkg.other.export_rows"),
            (DEAD, "pkg.other.from_table"),
        ])
    );
    assert_eq!(
        query_strings(
            &connection,
            "SELECT s.name FROM edges e
             JOIN nodes s ON s.node_hash = e.src_hash JOIN nodes t ON t.node_hash = e.dst_hash
             WHERE e.kind = 'references' AND t.qualname = 'pkg.config.Config'",
            [],
        ),
        ["main"]
    );
    assert_eq!(
        query_strings(
            &connection,
            "SELECT s.name FROM edges e
             JOIN nodes s ON s.node_hash = e.src_hash JOIN nodes t ON t.node_hash = e.dst_hash
             WHERE e.kind = 'references' AND t.qualname = 'pkg.cli.app'",
            [],
        ),
        ["test_cli"]
    );
}

#[cfg(feature = "lang-rust")]
#[test]
fn rust_use_paths_headed_by_a_lexically_bound_name_resolve() {
    const UNRESOLVED: &str = "arch.unresolved_import";
    let (found, _) = findings(
        &[
            ("acdd.yaml", "roots: [.]\n"),
            (
                "Cargo.toml",
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("src/lib.rs", "pub mod kinds;\npub mod user;\n"),
            ("src/kinds.rs", "pub enum Kind {\n    A,\n    B,\n}\n"),
            (
                "src/user.rs",
                "use crate::kinds::Kind;\nuse Kind::{A, B};\nuse crate::kinds;\nuse kinds::Kind as Again;\n\nenum Local {\n    C,\n}\nuse Local::C;\nuse Local as Renamed;\n\nuse absent::Missing;\n",
            ),
        ],
        &[UNRESOLVED],
    );
    assert_eq!(found, owned(&[(UNRESOLVED, "absent::Missing")]));
}

#[cfg(all(
    feature = "lang-typescript",
    feature = "lang-python",
    feature = "lang-proto"
))]
#[test]
fn callable_role_and_file_barrel_visibility_matrix() {
    const DEAD: &str = "dead_tails.unreachable";
    const UNUSED_API: &str = "dead_tails.unused_public_api";
    const HOMONYM: &str = "syntax.intra_crate_type_homonym";
    let workspace = fixture_workspace(&[
        ("acdd.yaml", "roots: [.]\n"),
        (
            ".acdd/lint/rules.yaml",
            "settings:\n  dead_tails.unused_public_api:\n    enabled: true\n",
        ),
        (
            "protos/svc.proto",
            "syntax = \"proto3\";\npackage acme;\nmessage Req {}\nmessage Resp {}\nservice Auth {\n  rpc Login(Req) returns (Resp);\n}\n",
        ),
        (
            "web/a.ts",
            "export interface Props { a: string; }\ninterface Local { x: number; }\nexport type UnusedType = { id: string };\nexport type UsedType = { ok: boolean };\ninterface Port { send(x: string): string; }\nclass Mid implements Port {}\nfunction fmt(x: string): string { return x; }\nexport class Leaf extends Mid { send(x: string): string { return fmt(x); } }\n",
        ),
        (
            "web/b.ts",
            "import type { UsedType } from './a';\ninterface Props { b: number; }\nexport { Props };\ninterface Local { y: string; }\nexport function check(u: UsedType): boolean { return u.ok; }\n",
        ),
        (
            "py/mod_a.py",
            "__all__ = ['_Exported']\nclass _Exported:\n    pass\nclass Hidden:\n    pass\n",
        ),
        (
            "py/mod_b.py",
            "__all__ = ['_Exported']\nclass _Exported:\n    pass\nclass Hidden:\n    pass\n",
        ),
        (
            "py/dyn_a.py",
            "__all__ = ['Base']\n__all__.extend(['ViaExtend'])\n__all__.append('ViaAppend')\n__all__[:] = ['ViaSub']\n__all__, _z = ['ViaTup'], 1\nif True:\n    __all__ += ['ViaIf']\nclass Base:\n    pass\nclass ViaExtend:\n    pass\nclass ViaAppend:\n    pass\nclass ViaIf:\n    pass\nclass ViaSub:\n    pass\nclass ViaTup:\n    pass\nclass _B:\n    pass\n",
        ),
        (
            "py/dyn_b.py",
            "from other import __all__\nclass Base:\n    pass\nclass ViaExtend:\n    pass\nclass ViaAppend:\n    pass\nclass ViaIf:\n    pass\nclass ViaSub:\n    pass\nclass ViaTup:\n    pass\nclass _B:\n    pass\n",
        ),
    ]);
    let conn = workspace.build_and_open();
    let page = acdd_core::response::QueryOptions {
        limit: 100,
        offset: 0,
        detail: acdd_core::response::Detail::Compact,
        generation: None,
    };
    let adapter = acdd_core::config::load_adapter(workspace.root(), None).unwrap();
    let arch = crate::common::lint_of(workspace.root(), &adapter);
    let rules = vec![
        DEAD.to_owned(),
        UNUSED_API.to_owned(),
        HOMONYM.to_owned(),
        "arch.design_depth.pass_through".to_owned(),
    ];
    let report = acdd_code::spectrum::lint::run_lint_with_diff(
        &conn,
        &acdd_code::spectrum::lint::LintRequest {
            target: None,
            paths: None,
            categories: Some(&[
                acdd_code::lint_contract::LintCategory::Arch,
                acdd_code::lint_contract::LintCategory::DeadTails,
                acdd_code::lint_contract::LintCategory::Syntax,
            ]),
            rule_ids: Some(&rules),
            minimum_severity: Some(acdd_code::lint_contract::LintSeverity::Warn),
            architecture: Some(&arch),
            workspace_root: Some(workspace.root()),
            page: &page,
        },
        None,
    )
    .unwrap();
    let items = report["items"].as_array().unwrap();
    let has = |rule: &str, needle: &str| {
        items.iter().any(|v| {
            v["rule_id"] == rule
                && (v["message"].as_str().is_some_and(|m| m.contains(needle))
                    || v["symbol"].as_str().is_some_and(|s| s.contains(needle)))
        })
    };
    assert!(
        !has(DEAD, "Login"),
        ".proto rpc must be ContractDeclaration: {items:#?}"
    );
    assert!(
        has(HOMONYM, "'Props'"),
        "exported TS interface homonym must report: {items:#?}"
    );
    assert!(
        !has(HOMONYM, "'Local'"),
        "non-exported TS interface must stay silent: {items:#?}"
    );
    assert!(
        has(UNUSED_API, "UnusedType"),
        "unused TS export type must be tracked: {items:#?}"
    );
    assert!(
        !has(UNUSED_API, "UsedType"),
        "used TS export type must stay clean: {items:#?}"
    );
    assert!(
        has(HOMONYM, "'_Exported'"),
        "Python _-class in static __all__ is public: {items:#?}"
    );
    assert!(
        !has(HOMONYM, "'Hidden'"),
        "Python class omitted from static __all__ is private: {items:#?}"
    );
    for (name, msg) in [
        ("'Base'", "dynamic __all__"),
        ("'ViaExtend'", "__all__.extend"),
        ("'ViaAppend'", "__all__.append"),
        ("'ViaIf'", "nested __all__ +="),
        ("'ViaSub'", "subscript __all__[:]"),
        ("'ViaTup'", "tuple target __all__"),
    ] {
        assert!(has(HOMONYM, name), "{msg} must fail open: {items:#?}");
    }
    assert!(
        !has(HOMONYM, "'_B'"),
        "dynamic __all__ must keep _-prefix private: {items:#?}"
    );
    assert!(
        !has(DEAD, "Leaf.send"),
        "transitive interface impl must be rooted: {items:#?}"
    );
    assert!(
        !has("arch.design_depth.pass_through", "Leaf.send"),
        "transitive interface impl must be pass_through-exempt: {items:#?}"
    );
}
