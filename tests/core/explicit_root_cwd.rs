use crate::common::Workspace;

#[test]
fn explicit_root_is_independent_of_process_cwd() {
    let workspace = Workspace::new();
    let unrelated = Workspace::new();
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
