type ModuleVisibilityCase = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
    &'static str,
);
const MODULE_VISIBILITY_CASES: &[ModuleVisibilityCase] = &[
    (
        "file-item",
        "VIS mod inner;",
        &[("inner.rs", "pub fn work() {}")],
        "use left::inner::work;",
        "work()",
    ),
    (
        "file-module",
        "VIS mod inner;",
        &[("inner.rs", "pub fn work() {}")],
        "use left::inner;",
        "inner::work()",
    ),
    (
        "inline-item",
        "VIS mod inner { pub fn work() {} }",
        &[],
        "use left::inner::work;",
        "work()",
    ),
    (
        "inline-module",
        "VIS mod inner { pub fn work() {} }",
        &[],
        "use left::inner;",
        "inner::work()",
    ),
    (
        "file-reexport",
        "pub mod inner; VIS mod api;",
        &[
            ("inner.rs", "pub fn work() {}"),
            ("api.rs", "pub use crate::inner::work;"),
        ],
        "use left::api::work;",
        "work()",
    ),
    (
        "ancestor-module",
        "VIS mod outer;",
        &[
            ("outer.rs", "pub mod inner;"),
            ("outer/inner.rs", "pub fn work() {}"),
        ],
        "use left::outer::inner::work;",
        "work()",
    ),
    (
        "public-facade",
        "VIS mod inner; pub use crate::inner::work;",
        &[("inner.rs", "pub fn work() {}")],
        "use left::work;",
        "work()",
    ),
];

const OWNER_PATH_CASES: &[(&str, &str, &str)] = &[
    (
        "crates/ordinary/src/probe.rs",
        "crates/ordinary/src/core.rs",
        "crate::core::work",
    ),
    (
        "crates/ordinary/src/probe.rs",
        "crates/ordinary/src/engine.rs",
        "crate::engine::work",
    ),
    ("examples/probe.rs", "examples/core.rs", "crate::core::work"),
    (
        "crates/acdd-index/src/probe.rs",
        "crates/acdd-core/src/config.rs",
        "acdd_core::config::work",
    ),
    (
        "crates/acdd-index/src/probe.rs",
        "crates/acdd-index/src/ast.rs",
        "crate::ast::work",
    ),
    (
        "crates/acdd-state/src/probe.rs",
        "crates/acdd-state/src/store.rs",
        "crate::store::work",
    ),
    (
        "crates/ordinary/src/probe.rs",
        "crates/ordinary/src/db/tasks_store.rs",
        "crate::db::tasks_store::work",
    ),
];

fn two_crate_workspace() -> crate::languages::PersistedWorkspaceHarness {
    let workspace = crate::languages::PersistedWorkspaceHarness::new();
    workspace.write(
        "Cargo.toml",
        "[workspace]\nmembers=['crates/left','crates/right']\n",
    );
    workspace.write(
        "crates/left/Cargo.toml",
        "[package]\nname='left'\nversion='0.1.0'\n",
    );
    workspace.write(
        "crates/right/Cargo.toml",
        "[package]\nname='right'\nversion='0.1.0'\n[dependencies]\nleft={path='../left'}\n",
    );
    workspace
}

use super::coverage;
use crate::languages::harness::ExtractorHarness;

#[test]
fn cargo_policy_controls_statement_return_authority() {
    for (label, manifest, source, expression) in [
        (
            "standard",
            "enabled = false\n",
            "use rusqlite::Connection;\nfn run(conn: Connection) { let mut statement = conn.prepare(\"SELECT 1\").unwrap(); statement.execute([]); }",
            "statement.execute",
        ),
        (
            "whitespace",
            "enabled  =  false\n",
            "use rusqlite::Connection;\nfn run(conn: Connection) { let s = conn.prepare(\"SELECT 1\").unwrap(); s.execute([]); }",
            "s.execute",
        ),
        (
            "no-import",
            "enabled = false\n",
            "fn run(conn: rusqlite::Connection) { let s = conn.prepare(\"SELECT 1\").unwrap(); s.execute([]); }",
            "s.execute",
        ),
    ] {
        let db = crate::languages::harness::index_in_memory(&[
            (".acdd/frameworks/rust-cargo.toml", manifest),
            ("src/lib.rs", source),
        ]);
        let evidence: String = db
            .query_row(
                "SELECT v.evidence FROM resolution_coverage c JOIN coverage_expressions x ON x.expression_id=c.expression_id JOIN coverage_evidence v ON v.evidence_id=c.evidence_id WHERE x.expression=?1",
                [expression],
                |row| row.get(0),
            )
            .unwrap_or_else(|e| panic!("missing {expression}: {e}"));
        assert!(
            !evidence.contains("rusqlite::Statement"),
            "{label}: disabled rust-cargo pack must NOT infer rusqlite::Statement: {evidence}"
        );
    }
    let manifest = r#"enabled = true
replace = true
[[class_hierarchy_receivers]]
bases = ['rusqlite::Connection', 'Connection']
provider = 'rusqlite'
members = ['prepare', 'prepare_cached']
[class_hierarchy_receivers.returns]
prepare_cached = { kind = 'receiver', base = 'rusqlite::Row' }
[[class_hierarchy_receivers]]
bases = ['rusqlite::Row', 'Row']
provider = 'rusqlite'
members = ['get']
"#;
    let source = "use rusqlite::Connection;\nfn f(conn: Connection) { let value = conn.prepare_cached(\"SELECT 1\").unwrap(); value.get(0); }";
    let db = crate::languages::harness::index_in_memory(&[
        (
            "Cargo.toml",
            "[package]\nname='seam-r2'\nversion='0.1.0'\n[dependencies]\nrusqlite='0.31'\n",
        ),
        (".acdd/frameworks/rust-cargo.toml", manifest),
        ("src/lib.rs", source),
    ]);
    let evidence: String = db
        .query_row(
            "SELECT v.evidence FROM resolution_coverage c JOIN coverage_expressions x ON x.expression_id=c.expression_id JOIN coverage_evidence v ON v.evidence_id=c.evidence_id WHERE x.expression='value.get'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        evidence.contains("rusqlite::Row"),
        "effective return policy for prepare_cached -> Row must resolve on value.get: {evidence}"
    );
}
#[test]
fn crate_paths_link_to_their_actual_workspace_owner() {
    for &(owner, target, import) in OWNER_PATH_CASES {
        let source = format!("use {import};\nfn probe() {{ work(); }}\n");
        let workspace = crate::languages::PersistedWorkspaceHarness::new();
        workspace.write(owner, &source);
        workspace.write(target, "pub fn work() {}\n");
        let catalog = ExtractorHarness::linked_with_root(
            "rust",
            &[(owner, source.as_str()), (target, "pub fn work() {}\n")],
            Some(workspace.root()),
        );
        let graph = &catalog.graph;
        let caller = catalog.facts[owner]
            .nodes
            .iter()
            .find(|node| node.name == "probe")
            .unwrap();
        let callee = catalog.facts[target]
            .nodes
            .iter()
            .find(|node| node.name == "work")
            .unwrap();
        assert!(
            graph
                .edges
                .iter()
                .any(|edge| edge.kind == "calls" && edge.src == caller.id && edge.dst == callee.id),
            "{owner}: {import}: {:#?}",
            graph.coverage
        );
    }
    let db = crate::languages::harness::index_in_memory(&[
        (
            "Cargo.toml",
            "[package]\nname='my_root_crate'\nversion='0.1.0'\nedition='2021'\n",
        ),
        (
            "src/main.rs",
            "use my_root_crate::engine::ast; fn run() { ast::extract(\"test.rs\", \"rust\", \"fn main() {}\"); }",
        ),
        ("src/engine/ast.rs", "pub fn extract(_path: &str, _lang: &str, _code: &str) {}"),
        ("src/lib.rs", "pub mod engine;"),
    ]);
    let resolved_cov: String = db
        .query_row(
            "SELECT c.status FROM resolution_coverage c JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE x.expression='ast::extract'",
            [],
            |row| row.get(0),
        )
        .expect("missing coverage for ast::extract with manifest");
    assert_eq!(
        resolved_cov, "resolved",
        "ast::extract with valid manifest and src/lib.rs must resolve locally: {resolved_cov}"
    );
}

#[test]
fn rows_next_obeys_effective_return_policy_after_persistence() {
    for (policy, manifest, expected) in [
        ("default", None, Some("rusqlite::Row")),
        ("disabled", Some("enabled = false\n"), None),
        ("no-return", Some("enabled = true\nreplace = true\n[[class_hierarchy_receivers]]\nbases = ['rusqlite::Rows']\nprovider = 'rusqlite'\nmembers = ['next']\n"), None),
        ("remapped", Some("enabled = true\nreplace = true\n[[class_hierarchy_receivers]]\nbases = ['rusqlite::Rows']\nprovider = 'rusqlite'\nmembers = ['next']\n[class_hierarchy_receivers.returns]\nnext = { kind = 'receiver', base = 'tree_sitter::Node' }\n[[class_hierarchy_receivers]]\nbases = ['tree_sitter::Node']\nprovider = 'tree-sitter'\nmembers = ['kind']\n"), Some("tree_sitter::Node")),
    ] {
        let mut files = vec![
            ("Cargo.toml", "[package]\nname='row-policy'\nversion='0.1.0'\n[dependencies]\nrusqlite='0.31'\ntree-sitter='0.22'\n"),
            ("src/lib.rs", "use rusqlite::{Rows, Row};\nfn assigned(rows: &mut Rows<'_>) { let row = rows.next().unwrap().unwrap(); row.get(0); row.kind(); }\nfn computed(rows: &mut Rows<'_>) { rows.next().unwrap().unwrap().get(0); rows.next().unwrap().unwrap().kind(); }\nfn generic(row: &Row) { let value = row.get(0).unwrap(); value.kind(); }\n"),
        ];
        if let Some(manifest) = manifest {
            files.push((".acdd/frameworks/rust-cargo.toml", manifest));
        }
        let db = crate::languages::harness::index_in_memory(&files);
        for expression in ["row.get", "rows.next().unwrap().unwrap().get"] {
            let evidence: String = db.query_row("SELECT v.evidence FROM resolution_coverage c JOIN coverage_expressions x ON x.expression_id=c.expression_id JOIN coverage_evidence v ON v.evidence_id=c.evidence_id WHERE x.expression=?1", [expression], |row| row.get(0)).unwrap();
            assert_eq!(evidence.contains("rusqlite::Row"), expected == Some("rusqlite::Row"), "{policy}: {expression}: {evidence}");
        }
        if expected == Some("tree_sitter::Node") {
            let status: String = db.query_row("SELECT c.status FROM resolution_coverage c JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE x.expression='row.kind'", [], |row| row.get(0)).unwrap();
            assert_eq!(status, "external", "{policy}");
        }
        let status: String = db.query_row(&format!("SELECT {} FROM resolution_coverage c JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE x.expression='value.kind'", crate::support::outcome_sql("c")), [], |row| row.get(0)).unwrap();
        assert_eq!(status, "unresolved", "{policy}: generic Row.get payload must remain unknown");
    }
}

#[test]
fn visibility_and_public_facades_bound_cross_crate_calls() {
    let base_manifests = [
        (
            "Cargo.toml",
            "[workspace]\nmembers=['crates/left','crates/right']\n",
        ),
        (
            "crates/left/Cargo.toml",
            "[package]\nname='left'\nversion='0.1.0'\n",
        ),
        (
            "crates/right/Cargo.toml",
            "[package]\nname='right'\nversion='0.1.0'\n[dependencies]\nleft={path='../left'}\n",
        ),
    ];
    for (visibility, outer_allowed, root_allowed, external_allowed) in [
        ("pub", true, true, true),
        ("pub(crate)", true, true, false),
        ("pub(super)", true, false, false),
        ("pub(in crate::outer)", true, false, false),
        ("pub(self)", false, false, false),
    ] {
        let api_src = format!("{visibility} use crate::outer::inner::work;\nmod leaf;\n");
        let mut files: Vec<(&str, &str)> = base_manifests.to_vec();
        files.extend([
            (
                "crates/left/src/lib.rs",
                "pub mod outer;\nuse crate::outer::api::work;\nfn root_probe(){ work(); }\n",
            ),
            (
                "crates/left/src/outer/mod.rs",
                "pub mod api;\npub mod inner;\nuse self::api::work;\nfn allowed(){ work(); }\n",
            ),
            ("crates/left/src/outer/inner.rs", "pub fn work() {}\n"),
            ("crates/left/src/outer/api.rs", api_src.as_str()),
            (
                "crates/left/src/outer/api/leaf.rs",
                "use super::work;\nfn nested(){ work(); }\n",
            ),
            (
                "crates/right/src/lib.rs",
                "use left::outer::api::work;\nfn foreign(){ work(); }\n",
            ),
        ]);
        let db = crate::languages::harness::index_in_memory(&files);
        for (caller, allowed) in [
            ("allowed", outer_allowed),
            ("root_probe", root_allowed),
            ("foreign", external_allowed),
            ("nested", true),
        ] {
            let count: i64 = db
                .query_row(
                    "SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE e.kind='calls' AND s.name=?1 AND d.name='work'",
                    [caller],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, i64::from(allowed), "{visibility}: {caller}");
        }
    }
    for visibility in ["pub", "pub(crate)"] {
        for &(case, declarations, providers, foreign_import, foreign_call) in
            MODULE_VISIBILITY_CASES
        {
            let local_call = match case {
                "file-reexport" => "api::work()",
                "ancestor-module" => "work()",
                "public-facade" => "work()",
                _ => "inner::work()",
            };
            let lib_src = format!(
                "{}\nfn local() {{ {local_call}; }}\n",
                declarations.replace("VIS", visibility)
                    + if case == "ancestor-module" {
                        " use crate::outer::inner::work;"
                    } else {
                        ""
                    }
            );
            let right_src = format!("{foreign_import}\nfn foreign() {{ {foreign_call}; }}\n");
            let owned_providers: Vec<(String, &str)> = providers
                .iter()
                .map(|(path, source)| (format!("crates/left/src/{path}"), *source))
                .collect();
            let mut files: Vec<(&str, &str)> = base_manifests.to_vec();
            files.push(("crates/left/src/lib.rs", lib_src.as_str()));
            for (path, source) in &owned_providers {
                files.push((path.as_str(), *source));
            }
            files.push(("crates/right/src/lib.rs", right_src.as_str()));
            let db = crate::languages::harness::index_in_memory(&files);
            for (caller, expected) in [
                ("local", true),
                ("foreign", visibility == "pub" || case == "public-facade"),
            ] {
                let count: i64 = db
                    .query_row(
                        "SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE e.kind='calls' AND s.name=?1 AND d.name='work'",
                        [caller],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(count, i64::from(expected), "{visibility} {case}: {caller}");
            }
        }
    }
}

#[test]
fn explicit_root_is_independent_of_process_cwd() {
    let workspace = two_crate_workspace();
    let unrelated = crate::languages::PersistedWorkspaceHarness::new();
    workspace.write(
        "crates/left/src/lib.rs",
        "pub mod models; pub use models::*; pub fn work() {}\n",
    );
    workspace.write("crates/left/src/models.rs", "pub struct Node { pub visible: String, pub(crate) internal: String, private: String } impl Node { pub fn new() -> Self { Self { visible: String::new(), internal: String::new(), private: String::new() } } pub fn finish(&self) {} }\n");
    workspace.write(
                "crates/right/src/lib.rs",
                "use left::*;\nfn probe(){ work(); let node = Node::new(); node.finish(); }\nfn borrowed(node: &Node) { node.finish(); let _ = &node.visible; let _ = &node.internal; let _ = &node.private; }\n",
            );
    for (index, cwd) in [workspace.root(), unrelated.root()].into_iter().enumerate() {
        let db_path = workspace.path(format!(".acdd/cwd-{index}.sqlite"));
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_acdd"));
        let output = crate::common::isolate_acdd_env(&mut cmd)
            .env(
                "ACDD_EXTRACTION_CACHE_DIR",
                workspace.path(".acdd/extraction-cache"),
            )
            .arg("--root")
            .arg(workspace.root())
            .arg("--db")
            .arg(&db_path)
            .args(["--format", "json", "build"])
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "cwd {cwd:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let db = rusqlite::Connection::open(db_path).unwrap();
        let calls: i64 = db
            .query_row(
                "SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE e.kind='calls' AND s.name='probe' AND d.name='work'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(calls, 1, "explicit-root import resolution at cwd {cwd:?}");
        let methods: i64 = db
            .query_row(
                "SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE e.kind='calls' AND s.name='probe' AND d.name='finish'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            methods, 1,
            "cross-crate imported Node receiver at cwd {cwd:?}"
        );
        let borrowed: i64 = db
            .query_row(
                "SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE e.kind='calls' AND s.name='borrowed' AND d.name='finish'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            borrowed, 1,
            "cross-crate glob parameter identity at cwd {cwd:?}"
        );
        for expression in ["node.visible", "node.internal", "node.private"] {
            let reads: i64 = db.query_row("SELECT count(*) FROM resolution_coverage c JOIN coverage_expressions x USING(expression_id) JOIN path_dictionary p USING(path_id) WHERE p.path='crates/right/src/lib.rs' AND x.expression=?1", [expression], |row| row.get(0)).unwrap();
            assert_eq!(
                reads, 0,
                "ordinary field reads must not expand reference inventory at cwd {cwd:?}: {expression}"
            );
        }
    }
}

#[test]
fn workspace_factories_preserve_return_identity_across_aliases() {
    let conn_helpers = crate::languages::harness::index_in_memory(&[
        (
            "tests/common/mod.rs",
            "#[path = \"workspace.rs\"] mod workspace; pub use workspace::Workspace;",
        ),
        (
            "tests/common/workspace.rs",
            include_str!("../../common/workspace.rs"),
        ),
        ("tests/acdd/mod.rs", "pub(crate) mod support;"),
        (
            "tests/acdd/support.rs",
            "use crate::common::Workspace;\npub(crate) const DEFAULT_SEAM: &str = \"tests/seam.rs\";\npub(crate) fn acdd_workspace(_seam: &str, _body: &str) -> Workspace { Workspace::new() }",
        ),
        (
            "tests/helpers.rs",
            r#"mod common; mod acdd;
use common::Workspace;
use acdd::support::{acdd_workspace, DEFAULT_SEAM};
fn probe() {
    let workspace = Workspace::new();
    workspace.write("a.rs", "");
    workspace.delta(&["a.rs"]);
    workspace.build();
    workspace.open();
    let scoped = acdd_workspace(DEFAULT_SEAM, "");
    scoped.write("a.rs", "");
    scoped.root().join("child");
    let projections = (scoped.root(), &scoped);
    projections.0.join("child");
    projections.1.write("wrapped.rs", "");
}"#,
        ),
    ]);
    for (expression, expected) in [
        ("workspace.write", "resolved"),
        ("workspace.delta", "resolved"),
        ("workspace.build", "resolved"),
        ("workspace.open", "resolved"),
        ("scoped.write", "resolved"),
        ("scoped.root", "resolved"),
        ("scoped.root().join", "external"),
        ("projections.0.join", "external"),
        ("projections.1.write", "resolved"),
    ] {
        let status: String = conn_helpers
            .query_row(
                "SELECT c.status FROM resolution_coverage c JOIN coverage_expressions x USING(expression_id) JOIN path_dictionary p USING(path_id) WHERE p.path='tests/helpers.rs' AND x.expression=?1",
                [expression],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(status, expected, "workspace factory return: {expression}");
    }
    let db = crate::languages::harness::index_in_memory(&[
        (
            "src/lib.rs",
            "use tree_sitter::Node as Syntax; mod a; pub mod support; mod consumer; mod shadow;\n",
        ),
        ("src/a/mod.rs", "use super::Syntax as Tree; mod b;\n"),
        (
            "src/a/b/mod.rs",
            "use super::Tree as Syntax; mod named; mod glob; mod shadow;\n",
        ),
        (
            "src/a/b/named.rs",
            "use super::{Syntax}; fn probe(node: Syntax<'_>) { node.kind(); node.child_by_field_name(\"body\"); node.walk(); }",
        ),
        (
            "src/a/b/glob.rs",
            "use super::*; fn probe(node: Syntax<'_>) { node.kind(); node.child_by_field_name(\"body\"); node.walk(); }",
        ),
        (
            "src/a/b/shadow.rs",
            "use super::*; struct Syntax; fn probe(node: Syntax) { node.kind(); }",
        ),
        ("src/support.rs", "pub struct Root(pub std::path::PathBuf); impl Root { pub fn write(&self) {} } pub struct Store; impl Store { pub fn sync(&mut self) {} } pub struct Milestone; impl Milestone { pub fn task_id(&self) {} } pub fn fixture() -> (Root, Store, Milestone) { panic!() }"),
        (
            "src/consumer.rs",
            "use crate::support::fixture as setup; fn probe() { let (root, mut store, milestone) = setup(); root.write(); root.0.join(\"child\"); store.sync(); milestone.task_id(); }",
        ),
        (
            "src/shadow.rs",
            "use crate::support::fixture; fn negative() { let fixture = || ((), (), ()); let (root, store, milestone) = fixture(); root.write(); store.sync(); milestone.task_id(); }",
        ),
    ]);
    for (path, expression, expected) in [
        ("src/a/b/named.rs", "node.kind", "external"),
        ("src/a/b/named.rs", "node.child_by_field_name", "external"),
        ("src/a/b/named.rs", "node.walk", "external"),
        ("src/a/b/glob.rs", "node.kind", "external"),
        ("src/a/b/glob.rs", "node.walk", "external"),
        ("src/a/b/shadow.rs", "node.kind", "unresolved"),
        ("src/consumer.rs", "root.write", "resolved"),
        ("src/consumer.rs", "root.0.join", "external"),
        ("src/consumer.rs", "store.sync", "resolved"),
        ("src/consumer.rs", "milestone.task_id", "resolved"),
        ("src/shadow.rs", "root.write", "unresolved"),
    ] {
        let status: String = db
            .query_row(
                "SELECT c.status FROM resolution_coverage c JOIN coverage_expressions x USING(expression_id) JOIN path_dictionary p USING(path_id) WHERE p.path=?1 AND x.expression=?2",
                [path, expression],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(status, expected, "{path}: {expression}");
    }
    for method in ["write", "sync", "task_id"] {
        let calls: i64 = db.query_row("SELECT count(*) FROM edge_occurrences e JOIN nodes n ON n.node_hash=e.dst_hash JOIN path_dictionary owner ON owner.path_id=e.owner_id JOIN path_dictionary target ON target.path_id=n.path_id WHERE owner.path='src/consumer.rs' AND target.path='src/support.rs' AND e.kind='calls' AND n.name=?1", [method], |row| row.get(0)).unwrap();
        assert_eq!(
            calls, 1,
            "imported tuple field must call canonical {method}"
        );
    }
    let shadow_calls: i64 = db.query_row("SELECT count(*) FROM edge_occurrences e JOIN nodes n ON n.node_hash=e.dst_hash JOIN path_dictionary owner ON owner.path_id=e.owner_id JOIN path_dictionary target ON target.path_id=n.path_id WHERE owner.path='src/shadow.rs' AND target.path='src/support.rs' AND e.kind='calls'", [], |row| row.get(0)).unwrap();
    assert_eq!(
        shadow_calls, 0,
        "shadowed factory must not acquire tuple payloads"
    );
}

#[test]
fn module_imports_preserve_visibility_and_receiver_boundaries() {
    let files = [
        ("crates/ordinary/src/lib.rs", "mod inner; pub(crate) use crate::inner::work;"),
        ("crates/ordinary/src/inner.rs", "pub(crate) fn work() {}"),
        ("crates/ordinary/src/probe.rs", "use crate::work; fn root_probe() { work(); }"),
        (
            "tests/probe.rs",
            "mod common; use crate::common::Workspace; fn probe() { let w = Workspace::new(); w.write(); }",
        ),
        ("tests/common/mod.rs", "mod workspace;\npub use workspace::Workspace;\n"),
        (
            "tests/common/workspace.rs",
            "pub struct Workspace;\nimpl Workspace {\n pub fn new() -> Self { Self }\n pub fn write(&self) {}\n}\n",
        ),
        ("src/lang/mod.rs", "pub use tree_sitter::Node as Syntax;\npub fn helper() {}\nmod sub;\n"),
        ("src/lang/sub/mod.rs", "use super::*;\nmod leaf;\n"),
        ("src/lang/sub/leaf.rs", "use super::*;\nfn run(s: &Syntax) { s.kind(); helper(); }\n"),
        ("src/parallel/mod.rs", "use rayon::prelude::*;\npub fn par_work() {}\nmod child;\n"),
        ("src/parallel/child.rs", "use super::*;\nfn check() { par_work(); }\n"),
        (
            "src/chains.rs",
            "use rusqlite::Connection;\nfn test_db(conn: &Connection) {\n    let mut stmt = conn.prepare(\"SELECT 1\").unwrap();\n    let mut rows = stmt.query([]).unwrap();\n    let row = rows.next().unwrap().unwrap();\n    let _val: i64 = row.get(0).unwrap();\n}\nfn test_syntax(node: &tree_sitter::Node<'_>) {\n    let child = node.child_by_field_name(\"test\").unwrap();\n    let named = child.named_child(0).unwrap();\n    let _ = named.kind();\n}\n",
        ),
        (
            "src/fields.rs",
            "struct Store { conn: rusqlite::Connection } impl Store { fn run(&self) { let stmt = self.conn.prepare_cached(\"SELECT 1\").unwrap(); stmt.column_count(); } } fn siblings(node: &tree_sitter::Node<'_>) { node.parent().unwrap().kind(); node.next_sibling().unwrap().kind(); node.prev_sibling().unwrap().kind(); node.next_named_sibling().unwrap().kind(); node.prev_named_sibling().unwrap().kind(); let mut cursor = node.walk(); node.children(&mut cursor).next().unwrap().kind(); node.named_children(&mut cursor).next().unwrap().kind(); }",
        ),
        ("crates/left/src/lib.rs", "mod inner;\npub(crate) use inner::work;\n"),
        ("crates/left/src/inner.rs", "pub fn work() {}\n"),
        ("crates/right/src/lib.rs", "use left::work;\nfn probe() { work(); }\n"),
        (
            "src/opt_and_then.rs",
            "struct A;\nimpl A { fn finish(&self) {} }\nstruct B;\nimpl B { fn finish(&self) {} }\nfn probe(opt: Option<A>) { let result = opt.and_then(|_| Some(B)).unwrap(); result.finish(); }\n",
        ),
    ];
    let graph = ExtractorHarness::linked_with_root("rust", &files, None).graph;
    for expression in ["Workspace::new", "w.write", "helper", "par_work", "work"] {
        let entry = coverage(&graph, expression);
        assert_eq!(
            entry.status, "resolved",
            "{entry:#?}; {:#?}",
            graph.coverage
        );
    }
    for expression in [
        "s.kind",
        "conn.prepare(\"SELECT 1\").unwrap",
        "stmt.query([]).unwrap",
        "rows.next().unwrap().unwrap",
        "row.get(0).unwrap",
        "node.child_by_field_name(\"test\").unwrap",
        "child.named_child(0).unwrap",
        "named.kind",
        "self.conn.prepare_cached(\"SELECT 1\").unwrap",
        "stmt.column_count",
        "node.parent().unwrap().kind",
        "node.next_sibling().unwrap().kind",
        "node.prev_sibling().unwrap().kind",
        "node.next_named_sibling().unwrap().kind",
        "node.prev_named_sibling().unwrap().kind",
        "node.children(&mut cursor).next().unwrap().kind",
        "node.named_children(&mut cursor).next().unwrap().kind",
    ] {
        let entry = coverage(&graph, expression);
        assert_eq!(entry.status, "external", "{entry:#?}");
    }
    let cross_crate_work = graph
        .coverage
        .iter()
        .find(|c| c.path == "crates/right/src/lib.rs" && c.expression == "work")
        .expect("right crate work call");
    assert_ne!(
        cross_crate_work.status, "resolved",
        "pub(crate) re-export in left crate must not resolve in right crate: {cross_crate_work:#?}"
    );
    let and_then_finish = graph
        .coverage
        .iter()
        .find(|c| c.path == "src/opt_and_then.rs" && c.expression == "result.finish")
        .expect("and_then finish call");
    assert_ne!(
        and_then_finish.status, "resolved",
        "type-changing and_then must not resolve to input type method: {and_then_finish:#?}"
    );
}

#[test]
fn rust_compound_manifest_returns_tuple_option_result_and_sha2() {
    let files = [
        (
            "Cargo.toml",
            "[package]\nname='compound-rust'\nversion='0.1.0'\nedition='2021'\n[dependencies]\nrusqlite='0.31'\nsha2='0.10'\n",
        ),
        (
            "src/lib.rs",
            concat!(
                "use sha2::{Digest, Sha256};\n",
                "pub fn split_and_hash(s: &str, conn: &rusqlite::Connection) {\n",
                "    let (left, right) = s.rsplit_once(\"::\").unwrap();\n",
                "    left.trim();\n",
                "    right.len();\n",
                "    let mut stmt = conn.prepare(\"SELECT 1\").unwrap();\n",
                "    let mut rows = stmt.query([]).unwrap();\n",
                "    let row = rows.next().unwrap().unwrap();\n",
                "    row.get(0).unwrap();\n",
                "    let mut h = Sha256::new();\n",
                "    h.update(b\"abc\");\n",
                "    Sha256::new().chain_update(b\"def\").finalize();\n",
                "}\n",
            ),
        ),
    ];
    let graph = ExtractorHarness::linked_with_root("rust", &files, None).graph;
    for expression in [
        "s.rsplit_once",
        "left.trim",
        "right.len",
        "stmt.query",
        "rows.next",
        "row.get",
        "h.update",
        "Sha256::new().chain_update",
    ] {
        let entry = graph
            .coverage
            .iter()
            .find(|c| c.path == "src/lib.rs" && c.expression == expression)
            .unwrap_or_else(|| panic!("missing coverage for {expression}: {:#?}", graph.coverage));
        assert_eq!(entry.status, "external", "{entry:#?}");
    }
}

#[test]
fn rust_recovery_reexports_trait_dispatch_and_bounded_inherents_matrix() {
    let mut files: Vec<(&str, String)> = vec![
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/core\", \"crates/consumer\"]\n".to_owned(),
        ),
        (
            "crates/core/Cargo.toml",
            "[package]\nname = \"core_pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\ntree-sitter = \"0.24\"\n".to_owned(),
        ),
        (
            "crates/consumer/Cargo.toml",
            "[package]\nname = \"consumer_pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\ncore_pkg = { path = \"../core\" }\n".to_owned(),
        ),
        (
            "crates/core/src/lib.rs",
            "pub mod syntax;\npub mod facade;\nmod internal;\npub mod graph;\n".to_owned(),
        ),
        (
            "crates/core/src/syntax.rs",
            "pub(crate) use tree_sitter::Node as Syntax;\nuse tree_sitter::Parser as PrivateParser;\n".to_owned(),
        ),
        (
            "crates/core/src/internal.rs",
            "pub mod deep;\n".to_owned(),
        ),
        (
            "crates/core/src/internal/deep.rs",
            "pub struct Target;\nimpl Target { pub fn build() -> Self { Self } pub fn ping(&self) {} }\n".to_owned(),
        ),
        (
            "crates/core/src/facade.rs",
            "pub use crate::internal::deep as sub;\n".to_owned(),
        ),
        (
            "crates/core/src/graph.rs",
            concat!(
                "pub trait SharedStr { fn as_str(&self) -> &str; }\n",
                "impl SharedStr for &str { fn as_str(&self) -> &str { self } }\n",
                "pub struct CompactGraph;\n",
                "impl CompactGraph {\n",
                "    pub fn push_edge<S: SharedStr>(&mut self, s: S) { let _ = Self::shared(s); }\n",
                "    fn shared<S: SharedStr>(s: S) -> &str { s.as_str() }\n",
                "}\n",
                "pub struct GenericBox<T>(T);\n",
                "impl<T> GenericBox<T> { pub fn bounded<U: Clone>(&self, _u: U) {} }\n",
                "pub struct Product;\n",
                "impl Product { pub fn finish(&self) {} }\n",
                "pub trait Factory { fn make(&self) -> Product; }\n",
                "pub struct AlphaFactory;\n",
                "impl Factory for AlphaFactory { fn make(&self) -> Product { Product } }\n",
                "pub struct BetaFactory;\n",
                "impl Factory for BetaFactory { fn make(&self) -> Product { Product } }\n",
                "pub trait EmptyTrait { fn empty_run(&self); }\n",
                "pub trait CrowdedTrait { fn crowd_run(&self); }\n",
                "pub struct C0; impl CrowdedTrait for C0 { fn crowd_run(&self) {} }\n",
                "pub struct C1; impl CrowdedTrait for C1 { fn crowd_run(&self) {} }\n",
                "pub struct C2; impl CrowdedTrait for C2 { fn crowd_run(&self) {} }\n",
                "pub struct C3; impl CrowdedTrait for C3 { fn crowd_run(&self) {} }\n",
                "pub struct C4; impl CrowdedTrait for C4 { fn crowd_run(&self) {} }\n",
                "pub struct C5; impl CrowdedTrait for C5 { fn crowd_run(&self) {} }\n",
                "pub struct C6; impl CrowdedTrait for C6 { fn crowd_run(&self) {} }\n",
                "pub struct C7; impl CrowdedTrait for C7 { fn crowd_run(&self) {} }\n",
                "pub struct C8; impl CrowdedTrait for C8 { fn crowd_run(&self) {} }\n",
            ).to_owned(),
        ),
        (
            "crates/core/src/sibling.rs",
            concat!(
                "use crate::syntax::Syntax;\n",
                "use crate::facade::sub::Target;\n",
                "use crate::graph::{CompactGraph, GenericBox, Factory, EmptyTrait, CrowdedTrait};\n",
                "fn probe(\n",
                "    node: Syntax<'_>,\n",
                "    g: &mut CompactGraph,\n",
                "    gb: &GenericBox<u8>,\n",
                "    factory: &dyn Factory,\n",
                "    empty: &dyn EmptyTrait,\n",
                "    crowded: &dyn CrowdedTrait,\n",
                ") {\n",
                "    let _ = node.kind();\n",
                "    let _ = Target::build();\n",
                "    g.push_edge(\"a\");\n",
                "    gb.bounded(1u8);\n",
                "    let prod = factory.make();\n",
                "    prod.finish();\n",
                "    factory.make().finish();\n",
                "    empty.empty_run();\n",
                "    crowded.crowd_run();\n",
                "}\n",
            ).to_owned(),
        ),
        (
            "crates/consumer/src/lib.rs",
            concat!(
                "use core_pkg::syntax::Syntax;\n",
                "use core_pkg::syntax::PrivateParser;\n",
                "use core_pkg::facade::sub::Target;\n",
                "fn probe_foreign(node: Syntax<'_>, parser: PrivateParser) {\n",
                "    let _ = node.kind();\n",
                "    let _ = parser;\n",
                "    let _ = Target::build();\n",
                "}\n",
            ).to_owned(),
        ),
    ];
    let core_lib = files
        .iter_mut()
        .find(|(p, _)| *p == "crates/core/src/lib.rs")
        .unwrap();
    core_lib.1.push_str("mod sibling;\n");

    let workspace = crate::languages::PersistedWorkspaceHarness::new();
    for (path, source) in &files {
        workspace.write(path, source);
    }
    let borrowed: Vec<(&str, &str)> = files.iter().map(|(p, s)| (*p, s.as_str())).collect();
    let graph = ExtractorHarness::linked_with_root("rust", &borrowed, Some(workspace.root())).graph;

    let cases = [
        (
            "crates/core/src/sibling.rs",
            "crate::syntax::Syntax",
            "external",
        ),
        ("crates/core/src/sibling.rs", "node.kind", "external"),
        ("crates/core/src/sibling.rs", "Target::build", "resolved"),
        ("crates/core/src/sibling.rs", "g.push_edge", "resolved"),
        ("crates/core/src/graph.rs", "Self::shared", "resolved"),
        ("crates/core/src/sibling.rs", "gb.bounded", "unresolved"),
        ("crates/core/src/sibling.rs", "prod.finish", "resolved"),
        (
            "crates/core/src/sibling.rs",
            "factory.make().finish",
            "resolved",
        ),
        (
            "crates/consumer/src/lib.rs",
            "core_pkg::syntax::Syntax",
            "unresolved",
        ),
        (
            "crates/consumer/src/lib.rs",
            "core_pkg::syntax::PrivateParser",
            "unresolved",
        ),
        ("crates/consumer/src/lib.rs", "Target::build", "resolved"),
    ];
    for (path, expr, expected) in cases {
        let row = graph
            .coverage
            .iter()
            .find(|c| c.path == path && c.expression == expr)
            .unwrap_or_else(|| {
                panic!(
                    "missing coverage for {path} `{expr}`: {:#?}",
                    graph.coverage
                )
            });
        assert_eq!(
            crate::support::outcome(&row.status, &row.evidence),
            expected,
            "{path} `{expr}`: {row:#?}"
        );
    }

    let trait_dispatch_rows: Vec<_> = graph
        .coverage
        .iter()
        .filter(|c| {
            c.path == "crates/core/src/sibling.rs" && c.expression == "trait_object_dispatch"
        })
        .collect();
    assert!(
        trait_dispatch_rows
            .iter()
            .any(|c| c.evidence == "factory" && c.status == "resolved"),
        "bounded trait_object_dispatch (2<=8) must be resolved with analysis gap evidence: {trait_dispatch_rows:#?}"
    );
    assert!(
        trait_dispatch_rows
            .iter()
            .any(|c| c.evidence == "empty" && c.status == "unresolved"),
        "0-implementor trait_object_dispatch must remain unresolved: {trait_dispatch_rows:#?}"
    );
    assert!(
        trait_dispatch_rows
            .iter()
            .any(|c| c.evidence == "crowded" && c.status == "unresolved"),
        ">8-implementor trait_object_dispatch must remain unresolved: {trait_dispatch_rows:#?}"
    );
}
