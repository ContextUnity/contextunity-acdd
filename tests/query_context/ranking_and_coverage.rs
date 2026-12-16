use super::*;

pub(super) fn navigation_workspace() -> &'static crate::common::sqlite::PersistedSnapshot {
    static SNAPSHOT: std::sync::OnceLock<crate::common::sqlite::PersistedSnapshot> =
        std::sync::OnceLock::new();
    SNAPSHOT.get_or_init(|| {
        let workspace = Workspace::new();
        workspace.write("pkg/a.py", "def a(): from pkg.b import b; b()\n");
        workspace.write("pkg/b.py", "def b(): from pkg.a import a; a()\n");
        workspace.write(
            "test_foo.py",
            "def test_one():\n    unresolved_call_target()\n",
        );
        workspace.write(
            "target.py",
            "def target_func():\n    return unresolved_dependency()\n",
        );
        workspace.write(
            "a.py",
            "class First:\n    def shared(self): pass\nclass Second:\n    def shared(self): pass\n",
        );
        workspace.write(
            "nested.py",
            "class A:\n    class Item:\n        def handle(self): return 1\n\nclass B:\n    class Item:\n        def handle(self): return 2\n",
        );
        workspace.write("symbols.py", "def _(): pass\ndef __(): pass\n");
        workspace.write("two.py", "def _(): pass\n");
        workspace.write("README.md", "# _\n\nDocumentation section.\n");
        let mut code = String::from("def coverage_matrix_seventeen_references():\n");
        for i in 0..17 {
            code.push_str(&format!("    missing_{i:02}()\n"));
        }
        workspace.write("code.py", &code);
        workspace.build();
        crate::common::sqlite::PersistedSnapshot::from_connection(&workspace.open())
    })
}

#[path = "ranking_and_coverage/ranking.rs"]
mod ranking;
#[path = "ranking_and_coverage/test_mapping.rs"]
mod test_mapping;
