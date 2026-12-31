use super::*;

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
pub mod facade;
pub mod facade_user;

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
    ws.write(
        "src/facade/mod.rs",
        "mod types;\npub use types::ViaFacade;\npub use types::Bypassed;\n",
    );
    ws.write(
        "src/facade/types.rs",
        "pub struct ViaFacade;\npub struct Bypassed;\n",
    );
    ws.write(
        "src/facade_user.rs",
        "use super::facade::types::Bypassed;\nuse super::facade::ViaFacade;\npub fn consume(_: ViaFacade, _: Bypassed) {}\n",
    );

    ws.build();
    let conn = ws.open();
    let opts = page(100, 0, None);

    let default_disabled = crate::LintQuery::new(&conn, Some(ws.root()), &opts)
        .categories(&[LintCategory::DeadTails])
        .rule_ids(&["dead_tails.unused_public_api".to_owned()])
        .min_severity(LintSeverity::Error)
        .run()
        .unwrap();
    assert!(
        default_disabled["items"].as_array().unwrap().is_empty(),
        "dead_tails.unused_public_api must be opt-in (false by default): {default_disabled:?}"
    );

    let opt_in_arch = acdd_code::lint_contract::lint_file::architecture_from_lint_yaml(&[(
        "t.yaml",
        "settings:\n  dead_tails.unused_public_api:\n    enabled: true\n",
    )])
    .unwrap();
    let res = unused_public_api_report(&ws, &conn, &opt_in_arch);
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
        ("Bypassed", Some("src/facade/mod.rs")),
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
        ("ViaFacade", Some("src/facade/mod.rs")),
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

    let warn_res = crate::LintQuery::new(&conn, Some(ws.root()), &opts)
        .categories(&[LintCategory::DeadTails])
        .min_severity(LintSeverity::Warn)
        .arch(&opt_in_arch)
        .run()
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
  - id: ALLOW-ONLY-FORBID-SERDE
    severity: error
    kind: allow_only_dependencies
    from: { zones: ["domain"] }
    to: { zones: ["api", "domain"] }
    forbid_external_symbols: ["serde"]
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
    let res = crate::LintQuery::new(&conn, Some(ws.root()), &opts)
        .categories(&[LintCategory::Arch])
        .min_severity(LintSeverity::Error)
        .run()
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
    let forbid_hits = |path: &str| {
        items
            .iter()
            .filter(|v| v["rule_id"] == "ALLOW-ONLY-FORBID-SERDE" && v["path"] == path)
            .collect::<Vec<_>>()
    };
    assert!(
        forbid_hits("src/domain/allowed.rs")
            .iter()
            .any(|v| v["message"].as_str().is_some_and(|m| m
                .contains("forbidden external dependency")
                && m.contains("serde"))),
        "forbid_external_symbols must flag serde even though internal edges are allowed: {items:?}"
    );
    assert!(
        forbid_hits("src/domain/disallowed.rs").is_empty(),
        "forbid_external_symbols without a whitelist must not flag unlisted tokio: {items:?}"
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
    let res = crate::LintQuery::new(&conn, Some(ws.root()), &opts)
        .categories(&[
            LintCategory::Docs,
            LintCategory::Syntax,
            LintCategory::Duplicates,
            LintCategory::DeadTails,
            LintCategory::Cycles,
        ])
        .min_severity(LintSeverity::Warn)
        .run()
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
    // The test-role pool reports its own group; a production clone group never gains a test member.
    for (name, owner) in [("test_clone_one", "tests"), ("compute_alpha", "production")] {
        assert!(
            items.iter().any(|v| {
                v["category"] == "duplicates"
                    && v["message"].as_str().is_some_and(|m| {
                        m.contains(&format!(
                            "duplicate of '{name}' (8 lines across 2 locations)"
                        ))
                    })
            }),
            "{owner} clone group of '{name}' must hold exactly its own two members: {items:?}"
        );
    }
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
fn arch_over_wide_visibility_flags_only_in_package_consumed_items_matrix() {
    let ws = Workspace::new();
    ws.write(
        "Cargo.toml",
        "[package]\nname = \"wide-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\nname = \"wide_app\"\npath = \"src/lib.rs\"\n",
    );
    ws.write("src/lib.rs", "pub mod a;\npub mod b;\n");
    ws.write(
        "src/a.rs",
        "pub fn in_pkg_only() -> u32 {\n    1\n}\npub fn used_by_integration_test() -> u32 {\n    2\n}\npub fn no_consumer() -> u32 {\n    3\n}\npub fn used_by_bin() -> u32 {\n    4\n}\npub struct SigDto;\npub fn sig_api() -> SigDto {\n    SigDto\n}\n",
    );
    ws.write(
        "src/b.rs",
        "pub fn run() -> u32 {\n    crate::a::in_pkg_only() + crate::a::used_by_integration_test()\n}\n",
    );
    ws.write(
        "src/main.rs",
        "fn main() {\n    let _ = wide_app::a::used_by_bin();\n}\n",
    );
    ws.write(
        "tests/it.rs",
        "use wide_app::a::{sig_api, used_by_integration_test};\nuse wide_app::b::run;\n#[test]\nfn uses_public_api() {\n    let _ = (run(), used_by_integration_test(), sig_api());\n}\n",
    );
    ws.build();
    let conn = ws.open();
    let res = crate::LintQuery::new(&conn, Some(ws.root()), &page(100, 0, None))
        .categories(&[LintCategory::Arch])
        .rule_ids(&["arch.design_depth.over_wide_visibility".to_owned()])
        .run()
        .unwrap();
    let flagged: Vec<&str> = res["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["symbol"].as_str()?.rsplit('.').next())
        .collect();
    assert_eq!(
        flagged,
        ["in_pkg_only"],
        "only the item consumed solely inside its package is over-wide; zero-consumer items stay with unused_public_api, items used by integration tests, the bin target, or reachable from their signatures stay public: {res:?}"
    );
}

#[test]
fn dead_tails_unused_public_api_is_generic_over_profile_languages() {
    type Row = (
        &'static [(&'static str, &'static str)],
        &'static str,
        &'static str,
    );
    let rows: Vec<Row> = vec![
        #[cfg(feature = "lang-python")]
        (
            &[
                ("pkg_a/api.py", "def used_api():\n    return 1\n\n\ndef unused_api():\n    return 2\n"),
                (
                    "pkg_b/consumer.py",
                    "from pkg_a.api import used_api\n\n\ndef run():\n    return used_api()\n",
                ),
            ],
            "unused_api",
            "used_api",
        ),
        #[cfg(feature = "lang-typescript")]
        (
            &[
                (
                    "lib/api.ts",
                    "export function usedApi(): number { return 1; }\nexport function unusedApi(): number { return 2; }\n",
                ),
                (
                    "app/consumer.ts",
                    "import { usedApi } from \"../lib/api\";\nexport function run(): number { return usedApi(); }\n",
                ),
            ],
            "unusedApi",
            "usedApi",
        ),
        #[cfg(feature = "lang-python")]
        (
            &[
                ("pkg_a/pyproject.toml", "[project]\nname = \"pkg-a\"\nversion = \"0.1.0\"\n"),
                ("pkg_b/pyproject.toml", "[project]\nname = \"pkg-b\"\nversion = \"0.1.0\"\ndependencies = [\"pkg-a\"]\n"),
                ("pkg_a/api.py", "def used_api():\n    return 1\n\n\ndef unused_api():\n    return 2\n"),
                (
                    "pkg_b/consumer.py",
                    "from pkg_a.api import used_api\n\n\ndef run():\n    return used_api()\n",
                ),
            ],
            "unused_api",
            "used_api",
        ),
        #[cfg(feature = "lang-typescript")]
        (
            &[
                ("lib/package.json", "{\"name\":\"pkg-lib\"}"),
                ("app/package.json", "{\"name\":\"pkg-app\",\"dependencies\":{\"pkg-lib\":\"1.0.0\"}}"),
                (
                    "lib/api.ts",
                    "export function usedApi(): number { return 1; }\nexport function unusedApi(): number { return 2; }\n",
                ),
                (
                    "app/consumer.ts",
                    "import { usedApi } from \"../lib/api\";\nexport function run(): number { return usedApi(); }\n",
                ),
            ],
            "unusedApi",
            "usedApi",
        ),
        #[cfg(feature = "lang-go")]
        (
            &[
                ("go.mod", "module example.com/m\n\ngo 1.21\n"),
                ("lib/api.go", "package lib\n\nfunc UsedApi() int { return 1 }\n\nfunc UnusedApi() int { return 2 }\n"),
                (
                    "app/consumer.go",
                    "package app\n\nimport \"example.com/m/lib\"\n\nfunc Run() int { return lib.UsedApi() }\n",
                ),
            ],
            "UnusedApi",
            "UsedApi",
        ),
        #[cfg(feature = "lang-java")]
        (
            &[
                ("lib/Used.java", "package lib;\npublic enum Used { A }\n"),
                ("lib/Unused.java", "package lib;\npublic enum Unused { A }\n"),
                (
                    "app/Consumer.java",
                    "package app;\nimport lib.Used;\npublic class Consumer {\n  public Used run() { return new Used(); }\n}\n",
                ),
            ],
            "Unused",
            "Used",
        ),
    ];
    let arch = acdd_code::lint_contract::lint_file::architecture_from_lint_yaml(&[(
        "t.yaml",
        "settings:\n  dead_tails.unused_public_api:\n    enabled: true\n",
    )])
    .unwrap();
    for (files, flagged, live) in rows {
        let ws = Workspace::with_files(files);
        ws.build();
        let conn = ws.open();
        let res = unused_public_api_report(&ws, &conn, &arch);
        let symbols: Vec<&str> = res["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v["symbol"].as_str())
            .collect();
        let has = |name: &str| symbols.iter().any(|s| s.rsplit('.').next() == Some(name));
        assert!(has(flagged), "{flagged} must be reported: {symbols:?}");
        assert!(
            !has(live),
            "{live} is imported by another package: {symbols:?}"
        );
    }
}

#[test]
fn dead_tails_unreachable_roots_public_callables_for_profile_languages() {
    let rows: &[(&str, &str, &str, &str)] = &[
        #[cfg(feature = "lang-go")]
        (
            "lib/a.go",
            "package lib\n\nfunc Exported() int { return 1 }\n\nvar Value = Exported()\n\nfunc hidden() int { return 2 }\n",
            "hidden",
            "Exported",
        ),
        #[cfg(feature = "lang-java")]
        (
            "lib/A.java",
            "package lib;\npublic class A {\n  public static int exported() { return 1; }\n  static final int VALUE = exported();\n  private int hidden() { return 2; }\n}\n",
            "hidden",
            "exported",
        ),
    ];
    for (path, source, dead, root) in rows {
        let ws = Workspace::with_files(&[(*path, *source)]);
        ws.build();
        let conn = ws.open();
        let res = crate::LintQuery::new(&conn, Some(ws.root()), &page(100, 0, None))
            .categories(&[LintCategory::DeadTails])
            .rule_ids(&["dead_tails.unreachable".to_owned()])
            .run()
            .unwrap();
        let text = res["items"].to_string();
        assert!(text.contains(dead), "{dead} must be unreachable: {text}");
        assert!(!text.contains(root), "{root} is public and rooted: {text}");
    }
}

/// The opt-in `dead_tails.unused_public_api` findings of an indexed workspace.
fn unused_public_api_report(
    ws: &Workspace,
    conn: &rusqlite::Connection,
    arch: &acdd_code::lint_contract::ArchitectureConfig,
) -> serde_json::Value {
    crate::LintQuery::new(conn, Some(ws.root()), &page(100, 0, None))
        .categories(&[LintCategory::DeadTails])
        .rule_ids(&["dead_tails.unused_public_api".to_owned()])
        .min_severity(LintSeverity::Error)
        .arch(arch)
        .run()
        .unwrap()
}
