use acdd_core::config::default_specs;
use acdd_core::contracts::schema::{AdditionalPropertiesDef, SchemaDef};
use acdd_core::ports::{
    ActionCapability, CheckCapability, CompositeDomainProvider, ContextCapability,
    ContextScopeMode, DomainActionReq, DomainActionResult, DomainCapabilities, DomainCheckOutcome,
    DomainCheckReq, DomainContextReq, DomainProvider, DomainToolDef, DomainToolOutput,
    DomainToolReq,
};
use acdd_core::response::ResponsePolicy;
use acdd_core::subsystems::SubsystemRegistry;
use acdd_state::usecases::StateEngineConfig;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

pub(crate) fn base_engine_config(workspace_root: &Path) -> StateEngineConfig {
    StateEngineConfig {
        workspace_root: workspace_root.to_path_buf(),
        worktree: workspace_root.to_path_buf(),
        state_db_override: None,
        code_db_path: None,
        spec_collections: default_specs(),
        workflows_dirs: vec![".acdd/workflows".to_owned()],
        linked_workspaces: BTreeMap::new(),
        modules: SubsystemRegistry::default(),
        response_policy: ResponsePolicy::default(),
        retain_traces: 20,
        max_snapshot_file_bytes: None,
        allowed_binary_extensions: None,
        claim_envelope_budget: None,
    }
}

pub(crate) fn git_cmd(repo: &Path, args: &[&str]) -> String {
    let out = acdd_core::git::git_command(repo, args)
        .unwrap_or_else(|e| panic!("git {:?} failed in {}: {e}", args, repo.display()));
    assert!(
        out.status.success(),
        "git {:?} failed in {}: {}",
        args,
        repo.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

pub(crate) fn init_git_repo_on_branch(repo: &Path, branch: &str) {
    let _ = git_cmd(repo, &["init", "-b", branch]);
    let _ = git_cmd(repo, &["config", "user.name", "ACDD Test"]);
    let _ = git_cmd(repo, &["config", "user.email", "test@acdd.local"]);
    let _ = git_cmd(repo, &["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.join("README.md"), "# ACDD Fixture Repo\n").unwrap();
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/lib.rs"), "pub fn base() -> i32 { 1 }\n").unwrap();
    let _ = git_cmd(repo, &["add", "."]);
    let _ = git_cmd(repo, &["commit", "-m", "initial commit"]);
}

pub(crate) struct TestProvider {
    id: String,
    caps: DomainCapabilities,
}

impl TestProvider {
    pub(crate) fn full_composite() -> Arc<CompositeDomainProvider> {
        let code = Self {
            id: "code".to_owned(),
            caps: DomainCapabilities {
                actions: vec![],
                checks: vec![
                    CheckCapability {
                        name: "seam".to_owned(),
                        input_schema: SchemaDef::object(),
                        observes_changed_paths: false,
                    },
                    CheckCapability {
                        name: "signature_scope".to_owned(),
                        input_schema: SchemaDef::object(),
                        observes_changed_paths: false,
                    },
                    CheckCapability {
                        name: "claims".to_owned(),
                        input_schema: SchemaDef::object(),
                        observes_changed_paths: false,
                    },
                    CheckCapability {
                        name: "score".to_owned(),
                        input_schema: {
                            let mut s = SchemaDef::object();
                            s.properties
                                .insert("min_delta".to_owned(), SchemaDef::of_type("number"));
                            s
                        },
                        observes_changed_paths: false,
                    },
                    CheckCapability {
                        name: "diff_bounds".to_owned(),
                        input_schema: {
                            let mut s = SchemaDef::object();
                            s.properties
                                .insert("against_gate".to_owned(), SchemaDef::string());
                            s.properties.insert(
                                "max_changed_lines".to_owned(),
                                SchemaDef::of_type("integer"),
                            );
                            s.properties.insert(
                                "allow_new_files".to_owned(),
                                SchemaDef::of_type("boolean"),
                            );
                            s.required =
                                vec!["against_gate".to_owned(), "max_changed_lines".to_owned()];
                            s
                        },
                        observes_changed_paths: false,
                    },
                ],
                context: vec![
                    ContextCapability {
                        name: "symbols".to_owned(),
                        scope_mode: ContextScopeMode::NodeOnly,
                        default_paths_key: None,
                        input_schema: SchemaDef::object(),
                    },
                    ContextCapability {
                        name: "tests".to_owned(),
                        scope_mode: ContextScopeMode::NodeOnly,
                        default_paths_key: None,
                        input_schema: SchemaDef::object(),
                    },
                    ContextCapability::simple("external_callers"),
                    ContextCapability::simple("review_signals"),
                ],
                supports_collection_context: false,
                tools: vec![],
            },
        };
        let lint = Self {
            id: "lint".to_owned(),
            caps: DomainCapabilities {
                actions: vec![],
                checks: vec![CheckCapability {
                    name: "lint".to_owned(),
                    input_schema: acdd_core::ports::lint_check_input_schema(),
                    observes_changed_paths: true,
                }],
                context: vec![ContextCapability::simple("edit_pulse")],
                supports_collection_context: false,
                tools: vec![],
            },
        };
        let docs = Self {
            id: "docs".to_owned(),
            caps: DomainCapabilities {
                actions: vec![],
                checks: vec![
                    CheckCapability {
                        name: "links".to_owned(),
                        input_schema: SchemaDef::object(),
                        observes_changed_paths: false,
                    },
                    CheckCapability {
                        name: "specs".to_owned(),
                        input_schema: SchemaDef::object(),
                        observes_changed_paths: false,
                    },
                ],
                context: vec![
                    ContextCapability {
                        name: "invariants".to_owned(),
                        scope_mode: ContextScopeMode::Admitted,
                        default_paths_key: Some("docs".to_owned()),
                        input_schema: SchemaDef::object(),
                    },
                    ContextCapability::simple("workspace_config"),
                ],
                supports_collection_context: true,
                tools: vec![],
            },
        };
        let mut url_schema = SchemaDef::object();
        url_schema
            .properties
            .insert("url".to_owned(), SchemaDef::string());
        url_schema.required = vec!["url".to_owned()];
        url_schema.additional_properties = Some(AdditionalPropertiesDef::Boolean(false));

        let http = Self {
            id: "http".to_owned(),
            caps: DomainCapabilities {
                actions: vec![ActionCapability {
                    name: "probe".to_owned(),
                    input_schema: url_schema.clone(),
                    mutating: false,
                    supports_result_lookup: false,
                }],
                checks: vec![CheckCapability {
                    name: "health".to_owned(),
                    input_schema: SchemaDef::object(),
                    observes_changed_paths: false,
                }],
                context: vec![ContextCapability::simple("endpoints")],
                supports_collection_context: false,
                tools: vec![DomainToolDef {
                    name: "ping".to_owned(),
                    description: "Ping endpoint".to_owned(),
                    input_schema: url_schema,
                    read_only: true,
                }],
            },
        };
        Arc::new(
            CompositeDomainProvider::with_module_flags(
                vec![
                    Arc::new(code),
                    Arc::new(lint),
                    Arc::new(docs),
                    Arc::new(http),
                ],
                BTreeMap::from([("http".to_owned(), true)]),
            )
            .expect("composite provider valid"),
        )
    }
}

impl DomainProvider for TestProvider {
    fn domain_id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> DomainCapabilities {
        self.caps.clone()
    }

    fn execute_action(
        &self,
        _action: &str,
        _params: &Value,
        _idempotency_key: &str,
        _req: &DomainActionReq,
    ) -> Result<DomainActionResult, acdd_core::errors::AcddError> {
        Ok(DomainActionResult {
            summary: "ok".to_owned(),
            output: json!({"ok": true}),
        })
    }

    fn run_check(
        &self,
        _check: &str,
        _params: &Value,
        _req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome, acdd_core::errors::AcddError> {
        Ok(DomainCheckOutcome::Passed {
            summary: "check passed".to_owned(),
            diagnostics: Vec::new(),
            execution_digest_salt: Some("salt-v1".to_owned()),
        })
    }

    fn provide_context(
        &self,
        lens: &str,
        _req: &DomainContextReq,
    ) -> Result<Value, acdd_core::errors::AcddError> {
        if lens == "workspace_config" {
            Ok(json!({
                "lens": lens,
                "docs_roots": ["docs"],
                "available_workflows": ["code"],
            }))
        } else {
            Ok(json!({"lens": lens, "items": []}))
        }
    }

    fn call_tool(
        &self,
        _tool: &str,
        args: &Value,
        _req: &DomainToolReq,
    ) -> Result<DomainToolOutput, acdd_core::errors::AcddError> {
        Ok(DomainToolOutput::Json(json!({"pong": args})))
    }
}

pub(crate) fn pass_review_json(contours: &[&str], summary: &str) -> Value {
    let map: serde_json::Map<String, Value> = contours
        .iter()
        .map(|c| {
            (
                (*c).to_owned(),
                json!({
                    "applicable": true,
                    "evidence": summary
                }),
            )
        })
        .collect();
    json!({
        "decision": "pass",
        "contours": map,
        "summary": summary,
    })
}

pub(crate) fn build_code_map(root: &Path, db_path: &Path, config: Option<&Path>) -> Value {
    let db_str = db_path.to_string_lossy().into_owned();
    let cfg_str = config.map(|p| p.to_string_lossy().into_owned());
    let mut args = vec!["--db", db_str.as_str(), "--format", "json"];
    if let Some(cfg) = cfg_str.as_deref() {
        args.push("--config");
        args.push(cfg);
    }
    args.push("build");
    let out = crate::common::cli::run_acdd_with_root("--root", root, &args);
    crate::common::assertions::assert_command_succeeded(&out);
    serde_json::from_slice(&out.stdout).expect("acdd --format json build should emit JSON")
}

/// Resets an existing or fresh `state.sqlite` back to `SCHEMA_V1_SQL` and executes `seed_sql`
/// via `acdd_state`'s test-support `SqliteStateBackend::inspect_writer` (zero `rusqlite` imports).
pub(crate) fn seed_legacy_state_db(db_path: &Path, seed_sql: &str) {
    let seed_backend =
        acdd_state::store::sqlite::SqliteStateBackend::open(db_path).expect("open seed state db");
    seed_backend
        .inspect_writer(|conn| {
            let to_err = |e: Box<dyn std::error::Error>| {
                acdd_core::errors::AcddError::new(
                    acdd_core::errors::ErrorCode::StorageError,
                    e.to_string(),
                )
            };
            conn.execute_batch("PRAGMA foreign_keys = OFF;")
                .map_err(|e| to_err(Box::new(e)))?;
            let tables: Vec<String> = {
                let mut stmt = conn
                    .prepare(
                        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
                    )
                    .map_err(|e| to_err(Box::new(e)))?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, String>(0))
                    .map_err(|e| to_err(Box::new(e)))?;
                rows.map(|r| r.map_err(|e| to_err(Box::new(e))))
                    .collect::<Result<Vec<_>, _>>()?
            };
            for table in tables {
                conn.execute_batch(&format!("DROP TABLE IF EXISTS \"{table}\";"))
                    .map_err(|e| to_err(Box::new(e)))?;
            }
            conn.execute_batch(acdd_state::store::sqlite::schema::SCHEMA_V1_SQL)
                .map_err(|e| to_err(Box::new(e)))?;
            conn.execute_batch(seed_sql)
                .map_err(|e| to_err(Box::new(e)))?;
            Ok(())
        })
        .expect("seed legacy state db");
}
