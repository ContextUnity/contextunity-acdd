mod budget;
mod capabilities;
mod composite;
mod domain;
mod validation;

pub use budget::{BudgetFactsReq, BudgetSpansProvider, BudgetTestFacts};
pub use capabilities::{
    ActionCapability, CheckCapability, ContextCapability, ContextRef, ContextScopeMode,
    DomainCapabilities, DomainToolDef, DomainToolOutput,
};
pub use composite::{is_builtin_mcp_tool, CompositeDomainProvider};
#[cfg(test)]
pub use domain::NoopDomainProvider;
pub use domain::{
    DomainActionReq, DomainActionResult, DomainCheckOutcome, DomainCheckReq, DomainContextReq,
    DomainProvider, DomainTaskScope, DomainToolReq, FreshnessObservation,
};
pub use validation::{is_rel_under_dirs, ConfigDiagnostic, ConfigScope, ConfigValidation};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::ids::{GateId, NodeCursor, RunId, WorkerId};
    use crate::contracts::schema::{AdditionalPropertiesDef, SchemaDef};
    use crate::errors::{AcddError, ErrorCode, DIAG_PLUGIN_DOMAIN_DISABLED};
    use crate::path_policy::WorkspacePathPolicy;
    use anyhow::Result;
    use serde_json::{json, Value};
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::Arc;

    struct MockProvider {
        domain: String,
        caps: DomainCapabilities,
    }

    impl DomainProvider for MockProvider {
        fn domain_id(&self) -> &str {
            &self.domain
        }

        fn capabilities(&self) -> DomainCapabilities {
            self.caps.clone()
        }

        fn execute_action(
            &self,
            action: &str,
            params: &Value,
            idempotency_key: &str,
            _req: &DomainActionReq,
        ) -> Result<DomainActionResult> {
            Ok(DomainActionResult {
                summary: format!("{}.{}:{idempotency_key}", self.domain, action),
                output: params.clone(),
            })
        }

        fn lookup_action_result(
            &self,
            action: &str,
            idempotency_key: &str,
        ) -> Result<Option<DomainActionResult>> {
            Ok(Some(DomainActionResult {
                summary: format!("lookup:{}.{}:{idempotency_key}", self.domain, action),
                output: json!({"recovered": true}),
            }))
        }

        fn run_check(
            &self,
            check: &str,
            params: &Value,
            _req: &DomainCheckReq,
        ) -> Result<DomainCheckOutcome> {
            if params.get("fail") == Some(&json!(true)) {
                return Ok(DomainCheckOutcome::Failed {
                    summary: format!("{}.{check} failed", self.domain),
                    diagnostics: vec!["forced failure".to_owned()],
                });
            }
            let salt = if params.get("unsalted") == Some(&json!(true)) {
                None
            } else {
                Some("gen-42".to_owned())
            };
            Ok(DomainCheckOutcome::Passed {
                summary: format!("{}.{check} ok", self.domain),
                diagnostics: Vec::new(),
                execution_digest_salt: salt,
            })
        }

        fn provide_context(&self, lens: &str, req: &DomainContextReq) -> Result<Value> {
            if req.params.is_null() {
                Ok(json!({ "lens": format!("{}.{lens}", self.domain) }))
            } else {
                Ok(json!({ "lens": format!("{}.{lens}", self.domain), "params": req.params }))
            }
        }

        fn call_tool(
            &self,
            tool: &str,
            args: &Value,
            _req: &DomainToolReq,
        ) -> Result<DomainToolOutput> {
            Ok(DomainToolOutput::Markdown(format!(
                "called {}_{tool} with {args}",
                self.domain
            )))
        }
    }

    fn strict_url_schema() -> SchemaDef {
        let mut s = SchemaDef::object();
        s.properties.insert("url".to_owned(), SchemaDef::string());
        s.required = vec!["url".to_owned()];
        s.additional_properties = Some(AdditionalPropertiesDef::Boolean(false));
        s
    }

    fn sample_provider(domain: &str, tool_names: &[&str]) -> Arc<dyn DomainProvider> {
        Arc::new(MockProvider {
            domain: domain.to_owned(),
            caps: DomainCapabilities {
                actions: vec![ActionCapability {
                    name: "probe".to_owned(),
                    input_schema: strict_url_schema(),
                    mutating: true,
                    supports_result_lookup: true,
                }],
                checks: vec![CheckCapability {
                    name: "health".to_owned(),
                    input_schema: SchemaDef::object(),
                    observes_changed_paths: false,
                }],
                context: vec![ContextCapability::simple("endpoints")],
                supports_collection_context: false,
                tools: tool_names
                    .iter()
                    .map(|name| DomainToolDef {
                        name: (*name).to_owned(),
                        description: "test plugin tool".to_owned(),
                        input_schema: strict_url_schema(),
                        read_only: true,
                    })
                    .collect(),
            },
        })
    }

    fn sample_action_req() -> DomainActionReq {
        DomainActionReq {
            run_id: RunId::new("r1").unwrap(),
            node_cursor: NodeCursor::root(vec![GateId::new("build").unwrap()]).unwrap(),
            gate_id: GateId::new("build").unwrap(),
            worker_id: Some(WorkerId::new("w1").unwrap()),
            workspace_root: PathBuf::from("/repo"),
            worktree: PathBuf::from("/repo"),
            admitted_scope: vec!["src/**".to_owned()],
        }
    }

    fn sample_check_req() -> DomainCheckReq {
        DomainCheckReq {
            run_id: RunId::new("r1").unwrap(),
            node_cursor: NodeCursor::root(vec![GateId::new("build").unwrap()]).unwrap(),
            gate_id: GateId::new("build").unwrap(),
            workspace_root: PathBuf::from("/repo"),
            worktree: PathBuf::from("/repo"),
            admitted_scope: vec!["src/**".to_owned()],
            changed_paths: vec![],
            test_target: None,
            path_policy: WorkspacePathPolicy::default(),
            baseline_ref: None,
            node_tags: vec![],
            deferred_public_seams: vec![],
            candidate_tree: None,
            gate_trees: BTreeMap::new(),
        }
    }

    #[test]
    fn check_changed_path_capability_is_declared_per_check() {
        let observing = Arc::new(MockProvider {
            domain: "lintish".to_owned(),
            caps: DomainCapabilities {
                actions: vec![],
                checks: vec![CheckCapability {
                    name: "scan".to_owned(),
                    input_schema: SchemaDef::object(),
                    observes_changed_paths: true,
                }],
                context: vec![],
                supports_collection_context: false,
                tools: vec![],
            },
        });
        let composite = CompositeDomainProvider::with_module_flags(
            vec![sample_provider("http", &[]), observing],
            BTreeMap::from([("http".to_owned(), true), ("lintish".to_owned(), true)]),
        )
        .unwrap();
        for (qualified, expected) in [
            ("lintish.scan", true),
            ("http.health", false),
            ("http.missing", false),
            ("absent.check", false),
            ("malformed", false),
        ] {
            assert_eq!(
                composite.check_observes_changed_paths(qualified),
                expected,
                "{qualified}"
            );
        }
    }

    #[test]
    fn composite_registration_rejects_duplicates_and_builtin_collisions() {
        assert_eq!(crate::subsystems::builtin_tool_names().count(), 17);
        assert!(!is_builtin_mcp_tool("code_map_tests"));
        assert!(!is_builtin_mcp_tool("code_map_prove_removal"));

        let collision_provider = sample_provider("acdd", &["read"]);
        let lint_collision_provider = sample_provider("code", &["map_lint"]);
        let former_retired_tests_provider = sample_provider("code", &["map_tests"]);
        let former_retired_removal_provider = sample_provider("code", &["map_prove_removal"]);
        let dup_domain_a = sample_provider("http", &["request"]);
        let dup_domain_b = sample_provider("http", &["inspect"]);
        let cross_tool_a = sample_provider("foo", &["bar_baz"]);
        let cross_tool_b = sample_provider("foo_bar", &["baz"]);

        type RegCase<'a> = (&'a str, Vec<Arc<dyn DomainProvider>>, Option<ErrorCode>);
        let cases: &[RegCase<'_>] = &[
            (
                "valid_distinct",
                vec![
                    sample_provider("http", &["request"]),
                    sample_provider("sql", &["explain"]),
                ],
                None,
            ),
            (
                "collides_with_builtin_acdd_read",
                vec![collision_provider],
                Some(ErrorCode::WorkflowSchemaInvalid),
            ),
            (
                "collides_with_builtin_code_map_lint",
                vec![lint_collision_provider],
                Some(ErrorCode::WorkflowSchemaInvalid),
            ),
            (
                "former_retired_code_map_tests_now_allowed",
                vec![former_retired_tests_provider],
                None,
            ),
            (
                "former_retired_code_map_prove_removal_now_allowed",
                vec![former_retired_removal_provider],
                None,
            ),
            (
                "duplicate_domain_id",
                vec![dup_domain_a, dup_domain_b],
                Some(ErrorCode::WorkflowSchemaInvalid),
            ),
            (
                "duplicate_full_tool_name_across_domains",
                vec![cross_tool_a, cross_tool_b],
                Some(ErrorCode::WorkflowSchemaInvalid),
            ),
        ];

        for (label, providers, expected_err) in cases {
            let flags = providers
                .iter()
                .map(|p| (p.domain_id().to_owned(), true))
                .collect();
            let res = CompositeDomainProvider::with_module_flags(providers.clone(), flags);
            match expected_err {
                None => assert!(res.is_ok(), "{label}: unexpected err {:?}", res.err()),
                Some(code) => {
                    let err = res.err().expect("expected error");
                    assert_eq!(err.code, *code, "{label}: {err}");
                }
            }
        }
    }

    #[test]
    fn composite_dispatch_enforces_enablement_capabilities_and_schemas_fail_closed() {
        let flags = BTreeMap::from([("http".to_owned(), true), ("disabled".to_owned(), false)]);
        let composite = CompositeDomainProvider::with_module_flags(
            vec![
                sample_provider("code", &["seam"]),
                sample_provider("http", &["request"]),
                sample_provider("disabled", &["ping"]),
                sample_provider("unlisted", &["check"]),
            ],
            flags,
        )
        .unwrap();
        assert!(composite.is_domain_enabled("code"));
        assert!(!composite.is_domain_enabled("unlisted"));

        let action_req = sample_action_req();
        let check_req = sample_check_req();
        let ctx_req = DomainContextReq {
            run_id: RunId::new("r1").unwrap(),
            node_cursor: NodeCursor::root(vec![GateId::new("build").unwrap()]).unwrap(),
            gate_id: GateId::new("build").unwrap(),
            workspace_root: PathBuf::from("/repo"),
            worktree: PathBuf::from("/repo"),
            admitted_scope: vec!["src/**".to_owned()],
            target: None,
            max_bytes: 4096,
            path_policy: WorkspacePathPolicy::default(),
            baseline_ref: None,
            candidate_tree: None,
            candidate_object_dir: None,
            rejected_claim_trees: Vec::new(),
            reserved_task_scopes: Vec::new(),
            lens_globs: Vec::new(),
            citation_text: None,
            params: Value::Null,
        };
        let tool_req = DomainToolReq {
            workspace_root: PathBuf::from("/repo"),
            worktree: None,
            run_id: None,
            node_cursor: None,
        };

        // Plugin tools list includes default-on built-in + enabled domains, excludes disabled/unlisted
        let tools: Vec<String> = composite
            .plugin_tools()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(tools, vec!["code_seam", "http_request"]);

        // Happy path across all 4 SPI surfaces
        let act = composite
            .execute_action(
                "http.probe",
                &json!({"url": "https://example.test"}),
                "k1",
                &action_req,
            )
            .unwrap();
        assert_eq!(act.summary, "http.probe:k1");
        assert!(composite
            .lookup_action_result("http.probe", "k1")
            .unwrap()
            .is_some());
        assert!(matches!(
            composite
                .run_check("http.health", &json!({}), &check_req)
                .unwrap(),
            DomainCheckOutcome::Passed { .. }
        ));
        assert_eq!(
            composite
                .observe_freshness("http.health", &json!({}), &check_req)
                .unwrap(),
            FreshnessObservation::Passed {
                index_generation: None,
                execution_digest_salt: Some("gen-42".to_owned()),
            }
        );
        assert_eq!(
            composite
                .observe_freshness("http.health", &json!({"unsalted": true}), &check_req)
                .unwrap(),
            FreshnessObservation::Passed {
                index_generation: None,
                execution_digest_salt: None,
            }
        );
        assert_eq!(
            composite
                .observe_freshness("http.health", &json!({"fail": true}), &check_req)
                .unwrap(),
            FreshnessObservation::Failed {
                summary: "http.health failed".to_owned(),
            }
        );
        assert_eq!(
            composite
                .provide_context("http.endpoints", &ctx_req)
                .unwrap(),
            json!({"lens": "http.endpoints"})
        );
        assert!(matches!(
            composite
                .call_tool(
                    "http_request",
                    &json!({"url": "https://example.test"}),
                    &tool_req
                )
                .unwrap(),
            DomainToolOutput::Markdown(_)
        ));

        // Fail-closed matrix (no NotApplicable!)
        let fail_cases: &[(&str, anyhow::Result<()>, ErrorCode)] = &[
            (
                "disabled_domain_action",
                composite
                    .execute_action("disabled.probe", &json!({"url": "x"}), "k", &action_req)
                    .map(|_| ()),
                ErrorCode::DomainCapabilityUnavailable,
            ),
            (
                "unregistered_domain_check",
                composite
                    .run_check("missing.health", &json!({}), &check_req)
                    .map(|_| ()),
                ErrorCode::DomainCapabilityUnavailable,
            ),
            (
                "unknown_lens",
                composite
                    .provide_context("http.unknown", &ctx_req)
                    .map(|_| ()),
                ErrorCode::DomainCapabilityUnavailable,
            ),
            (
                "disabled_plugin_tool",
                composite
                    .call_tool("disabled_ping", &json!({"url": "x"}), &tool_req)
                    .map(|_| ()),
                ErrorCode::DomainCapabilityUnavailable,
            ),
            (
                "unlisted_external_domain_default_off",
                composite
                    .call_tool("unlisted_check", &json!({"url": "x"}), &tool_req)
                    .map(|_| ()),
                ErrorCode::DomainCapabilityUnavailable,
            ),
            (
                "action_schema_violation",
                composite
                    .execute_action("http.probe", &json!({"wrong": 1}), "k", &action_req)
                    .map(|_| ()),
                ErrorCode::WorkflowSchemaInvalid,
            ),
            (
                "tool_schema_violation",
                composite
                    .call_tool("http_request", &json!({"url": 123}), &tool_req)
                    .map(|_| ()),
                ErrorCode::WorkflowSchemaInvalid,
            ),
        ];

        for (label, res, expected_code) in fail_cases {
            let err = res.as_ref().unwrap_err();
            let acdd_err = AcddError::from_anyhow(err).expect("expected AcddError");
            assert_eq!(acdd_err.code, *expected_code, "{label}: {acdd_err}");
        }

        // Disabled vs unregistered plugin tools are told apart by the typed diag code, never by message text.
        for (tool, disabled) in [
            ("disabled_ping", true),
            ("unlisted_check", true),
            ("missing_tool", false),
        ] {
            let err = composite.validate_plugin_tool_name(tool).unwrap_err();
            let diag = err.diag_code.as_deref();
            assert_eq!(
                diag == Some(DIAG_PLUGIN_DOMAIN_DISABLED),
                disabled,
                "{tool}"
            );
        }

        // Noop provider fails closed with DomainCapabilityUnavailable
        let noop = NoopDomainProvider::default();
        assert_eq!(noop.domain_id(), "noop");
        let noop_err = noop.run_check("x", &json!({}), &check_req).unwrap_err();
        assert_eq!(
            AcddError::from_anyhow(&noop_err).unwrap().code,
            ErrorCode::DomainCapabilityUnavailable
        );
    }

    #[test]
    fn resolve_capability_parity_across_validation_inspection_and_dispatch() {
        let composite = CompositeDomainProvider::with_module_flags(
            vec![sample_provider("http", &["request"])],
            BTreeMap::from([("http".to_owned(), true)]),
        )
        .unwrap();
        let cap = composite.action_capability("http.probe").unwrap();
        assert_eq!(cap.name, "probe");
        assert!(cap.mutating);
        assert!(cap.supports_result_lookup);

        let action_req = sample_action_req();
        let check_req = sample_check_req();

        for (qualified, expected) in [
            ("http.probe", Ok(())),
            ("http.missing", Err(ErrorCode::DomainCapabilityUnavailable)),
            ("missing.probe", Err(ErrorCode::DomainCapabilityUnavailable)),
            ("malformed", Err(ErrorCode::WorkflowSchemaInvalid)),
        ] {
            let val_res = composite
                .validate_action_ref(qualified, &json!({"url": "https://example.test"}))
                .map_err(|e| e.code);
            let cap_res = composite
                .action_capability(qualified)
                .map(|_| ())
                .map_err(|e| e.code);
            let exec_res = composite
                .execute_action(
                    qualified,
                    &json!({"url": "https://example.test"}),
                    "k1",
                    &action_req,
                )
                .map(|_| ())
                .map_err(|e| AcddError::from_anyhow(&e).unwrap().code);
            let lookup_res = composite
                .lookup_action_result(qualified, "k1")
                .map(|_| ())
                .map_err(|e| AcddError::from_anyhow(&e).unwrap().code);
            assert_eq!(val_res, expected, "validate_action_ref({qualified})");
            assert_eq!(cap_res, expected, "action_capability({qualified})");
            assert_eq!(exec_res, expected, "execute_action({qualified})");
            assert_eq!(lookup_res, expected, "lookup_action_result({qualified})");
        }

        for (qualified, expected) in [
            ("http.health", Ok(())),
            ("http.missing", Err(ErrorCode::DomainCapabilityUnavailable)),
            (
                "missing.health",
                Err(ErrorCode::DomainCapabilityUnavailable),
            ),
            ("malformed", Err(ErrorCode::WorkflowSchemaInvalid)),
        ] {
            let val_res = composite
                .validate_check_ref(qualified, &json!({}))
                .map_err(|e| e.code);
            let run_res = composite
                .run_check(qualified, &json!({}), &check_req)
                .map(|_| ())
                .map_err(|e| AcddError::from_anyhow(&e).unwrap().code);
            let obs_res = composite
                .observe_freshness(qualified, &json!({}), &check_req)
                .map(|_| ())
                .map_err(|e| AcddError::from_anyhow(&e).unwrap().code);
            assert_eq!(val_res, expected, "validate_check_ref({qualified})");
            assert_eq!(run_res, expected, "run_check({qualified})");
            assert_eq!(obs_res, expected, "observe_freshness({qualified})");
        }
    }

    #[test]
    fn context_input_schema_validation_and_param_forwarding() {
        let docs_provider: Arc<dyn DomainProvider> = Arc::new(MockProvider {
            domain: "docs".to_owned(),
            caps: DomainCapabilities {
                supports_collection_context: true,
                ..DomainCapabilities::default()
            },
        });
        let custom_provider: Arc<dyn DomainProvider> = Arc::new(MockProvider {
            domain: "http".to_owned(),
            caps: DomainCapabilities {
                context: vec![ContextCapability {
                    name: "endpoints".to_owned(),
                    scope_mode: ContextScopeMode::Admitted,
                    default_paths_key: None,
                    input_schema: strict_url_schema(),
                }],
                ..DomainCapabilities::default()
            },
        });
        let composite = CompositeDomainProvider::with_module_flags(
            vec![docs_provider, custom_provider],
            BTreeMap::from([("docs".to_owned(), true), ("http".to_owned(), true)]),
        )
        .unwrap();

        // (a) Unknown `with:` keys fail closed on `specs.*` and `paths.*`.
        for lens in ["specs.memories", "paths.docs"] {
            let ctx_ref = ContextRef::parse(lens).unwrap();
            assert!(
                composite.validate_context_ref(&ctx_ref, &json!({})).is_ok(),
                "{lens} should accept empty params"
            );
            let err = composite
                .validate_context_ref(&ctx_ref, &json!({"unexpected": true}))
                .unwrap_err();
            assert_eq!(
                err.code,
                ErrorCode::WorkflowSchemaInvalid,
                "{lens} must reject unknown with: keys"
            );
        }

        // (b) Custom `ContextCapability.input_schema` rejects bad `with:` params and
        // forwards valid `with:` params into `DomainContextReq.params`.
        let custom_ref = ContextRef::parse("http.endpoints").unwrap();
        let bad_err = composite
            .validate_context_ref(&custom_ref, &json!({"wrong": 1}))
            .unwrap_err();
        assert_eq!(bad_err.code, ErrorCode::WorkflowSchemaInvalid);
        let valid_params = json!({"url": "https://example.test"});
        composite
            .validate_context_ref(&custom_ref, &valid_params)
            .expect("valid custom context params must pass");

        let mut ctx_req = DomainContextReq {
            run_id: RunId::new("r1").unwrap(),
            node_cursor: NodeCursor::root(vec![GateId::new("build").unwrap()]).unwrap(),
            gate_id: GateId::new("build").unwrap(),
            workspace_root: PathBuf::from("/repo"),
            worktree: PathBuf::from("/repo"),
            admitted_scope: vec!["src/**".to_owned()],
            target: None,
            max_bytes: 4096,
            path_policy: WorkspacePathPolicy::default(),
            baseline_ref: None,
            candidate_tree: None,
            candidate_object_dir: None,
            rejected_claim_trees: Vec::new(),
            reserved_task_scopes: Vec::new(),
            lens_globs: vec![],
            citation_text: None,
            params: valid_params.clone(),
        };
        let out = composite
            .provide_context("http.endpoints", &ctx_req)
            .unwrap();
        assert_eq!(out["params"], valid_params);
        ctx_req.params = json!({});
        let missing_url_err = composite
            .provide_context("http.endpoints", &ctx_req)
            .unwrap_err();
        assert_eq!(
            AcddError::from_anyhow(&missing_url_err).unwrap().code,
            ErrorCode::WorkflowSchemaInvalid
        );
    }
}
