use super::*;

#[test]
fn psycopg_alias_members_require_declared_dependency_and_finite_api() {
    let source = "from psycopg import AsyncConnection\ntype PgConnection = AsyncConnection[object]\nasync def run(conn: PgConnection):\n    await conn.execute('SELECT 1')\n    conn.cursor()\n    conn.unverified()\n";
    let manifest = "[project]\nname = 'typed-connection'\nversion = '0.1.0'\ndependencies = ['psycopg[binary]>=3.1.0']\n";
    for declared in [true, false] {
        let mut files = vec![("src/storage.py", source)];
        if declared {
            files.push(("pyproject.toml", manifest));
        }
        let (_workspace, db) = build_workspace(&files);
        for expression in ["conn.execute", "conn.cursor"] {
            let coverage = persisted_coverage(&db, "src/storage.py", expression);
            assert_eq!(coverage.len(), 1, "{declared} {expression}: {coverage:?}");
            assert_eq!(
                coverage[0].0,
                if declared { "external" } else { "unresolved" },
                "{declared} {expression}: {coverage:?}"
            );
            if declared {
                assert_eq!(
                    coverage[0].1, "psycopg.AsyncConnection",
                    "{expression}: {coverage:?}"
                );
            } else {
                assert!(
                    coverage[0].1 == "src.storage.PgConnection",
                    "{expression}: {coverage:?}"
                );
                assert!(
                    !coverage[0].1.contains("psycopg"),
                    "undeclared dependency claims no provider: {coverage:?}"
                );
            }
        }
        let unsupported = persisted_coverage(&db, "src/storage.py", "conn.unverified");
        assert_eq!(unsupported.len(), 1, "{declared}: {unsupported:?}");
        assert_eq!(
            unsupported[0].0, "unresolved",
            "{declared}: {unsupported:?}"
        );
    }
}

#[test]
fn typer_textual_and_grpc_manifests_resolve_declared_receivers() {
    let source = "import grpc\nimport typer\nfrom typer.testing import CliRunner\nfrom textual.app import App\napp = typer.Typer()\nsub = typer.Typer()\napp.add_typer(sub)\ndef test_cli():\n    runner = CliRunner()\n    runner.invoke(app, ['cli'])\nclass Dash(App):\n    def on_mount(self):\n        self.query_one('#log')\nclass Svc:\n    def handle(self, context: grpc.ServicerContext):\n        context.set_code(grpc.StatusCode.OK)\n        context.set_details('ok')\n        context.unverified()\n";
    let manifest = "[project]\nname = 'cli-grpc'\nversion = '0.1.0'\ndependencies = ['typer>=0.12.0', 'textual>=1.0.0', 'grpcio>=1.62.0']\n";
    let (_workspace, db) = build_workspace(&[("pyproject.toml", manifest), ("src/app.py", source)]);
    for expression in [
        "app.add_typer",
        "runner.invoke",
        "self.query_one",
        "context.set_code",
        "context.set_details",
    ] {
        let coverage = persisted_coverage(&db, "src/app.py", expression);
        assert_eq!(coverage.len(), 1, "{expression}: {coverage:?}");
        assert_eq!(coverage[0].0, "external", "{expression}: {coverage:?}");
    }
    let unsupported = persisted_coverage(&db, "src/app.py", "context.unverified");
    assert_eq!(unsupported.len(), 1, "{unsupported:?}");
    assert_eq!(unsupported[0].0, "unresolved", "{unsupported:?}");
}
