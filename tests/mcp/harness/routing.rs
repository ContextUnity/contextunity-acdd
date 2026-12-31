use crate::common::Workspace;
use crate::sqlite_fixture::{sql_escape, sql_scalar};
use serde_json::Value;
use std::path::PathBuf;

pub struct RoutingFixture {
    workspace: Workspace,
    imports: &'static str,
}

pub struct RouteSnapshot {
    pub incremental: PathBuf,
    cold: PathBuf,
}

pub struct FunctionPair {
    pub entrypoint: Option<String>,
    pub incremental_details: String,
    pub cold_details: String,
}

impl RoutingFixture {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "keeps test fixture constructors uniform with fallible helpers"
    )]
    pub fn new(
        path: &str,
        source: &str,
        imports: &'static str,
        routes: &str,
    ) -> anyhow::Result<Self> {
        let workspace = Workspace::new();
        workspace.write("requirements.txt", "django\n");
        workspace.write(path, source);
        workspace.write("urls.py", &format!("{imports}{routes}\n"));
        crate::harness::build_workspace(&workspace);
        Ok(Self { workspace, imports })
    }

    pub fn change_routes(&self, routes: &str) -> anyhow::Result<Value> {
        self.workspace
            .write("urls.py", &format!("{}{routes}\n", self.imports));
        crate::harness::delta_workspace_json(&self.workspace, &self.workspace.db(), &["urls.py"])
    }

    pub fn build_cold(&self) -> anyhow::Result<Value> {
        crate::harness::build_workspace_json(
            &self.workspace,
            &self.workspace.path(".acdd/cold.sqlite"),
        )
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "keeps test fixture helpers uniform with fallible snapshot operations"
    )]
    pub fn snapshot(&self) -> anyhow::Result<RouteSnapshot> {
        Ok(RouteSnapshot {
            incremental: self.workspace.db(),
            cold: self.workspace.path(".acdd/cold.sqlite"),
        })
    }
}

impl RouteSnapshot {
    pub fn function(&self, name: &str) -> anyhow::Result<FunctionPair> {
        let escaped = sql_escape(name);
        let entrypoint = sql_scalar(
            &self.incremental,
            &format!(
                "SELECT json_extract(details,'$.entrypoint') FROM nodes WHERE name='{escaped}' AND kind='function';"
            ),
        )?;
        let details = |db: &std::path::Path| -> anyhow::Result<String> {
            Ok(sql_scalar(
                db,
                &format!("SELECT details FROM nodes WHERE name='{escaped}' AND kind='function';"),
            )?
            .unwrap_or_default())
        };
        Ok(FunctionPair {
            entrypoint,
            incremental_details: details(&self.incremental)?,
            cold_details: details(&self.cold)?,
        })
    }
}
