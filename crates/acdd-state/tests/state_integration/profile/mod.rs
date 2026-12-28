pub(super) use acdd_core::contracts::ids::{
    CommitOid, GateId, NodeCursor, RunId, RunName, TreeOid, WorkerId,
};
pub(super) use acdd_core::contracts::schema::SchemaDef;
pub(super) use acdd_core::errors::ErrorCode;
pub(super) use acdd_core::ports::{
    CheckCapability, CompositeDomainProvider, ContextCapability, ContextScopeMode,
    DomainCapabilities,
};
pub(super) use acdd_core::spec::materialize_ephemeral_goal_spec_with_options;
pub(super) use acdd_core::subsystems::SubsystemRegistry;
pub(super) use acdd_state::harness::RunHarness;
pub(super) use acdd_state::machine::claim::admit_claim;
pub(super) use acdd_state::machine::{
    build_initial_run_graph, evaluate_submit, evaluate_verify, BuildGraphInput, ClaimDecision,
    ClaimInput, MachineSpecInput, MachineTaskSpec, SubmitEvaluation, SubmitInput,
    VerifyExecutionObservation, VerifyInput,
};
pub(super) use acdd_state::store::traits::StateBackend;
pub(super) use acdd_state::types::{
    CheckResultRecord, FindingItem, FindingSeverity, IsolationMode, NodeStatus,
    NodeVersionExpectation, RejectionFindings, RejectionKind, RunStatus, SaveAction,
    StoragePreconditions, SubmitAction, TransitionPlan, ValidatedObservations, WorktreeLifecycle,
};
pub(super) use acdd_state::usecases::lifecycle::to_machine_profile;
pub(super) use acdd_state::workflow::{
    inherit::*, schema::*, shell_template::*, validate::*, ResourceLimits,
};
pub(super) use serde_json::json;
pub(super) use std::collections::{BTreeMap, BTreeSet};
pub(super) use std::fs;
pub(super) use std::sync::Arc;

pub(super) use super::common::{
    action_cap, empty_checks, pass_review_json, probe_tool, strict_string_schema,
    StubDomainProvider,
};

mod docs_lifecycle_and_blueprint;
mod embedded_and_schema;
mod inherit_commands_and_docs;

pub(super) fn code_and_docs_providers() -> CompositeDomainProvider {
    let mut code_checks = empty_checks(&["seam", "signature_scope"]);
    let mut score_schema = SchemaDef::object();
    score_schema
        .properties
        .insert("min_delta".to_owned(), SchemaDef::of_type("number"));
    code_checks.push(CheckCapability {
        name: "score".to_owned(),
        input_schema: score_schema,
        observes_changed_paths: false,
    });
    let mut diff_bounds_schema = SchemaDef::object();
    diff_bounds_schema
        .properties
        .insert("against_gate".to_owned(), SchemaDef::string());
    diff_bounds_schema.properties.insert(
        "max_changed_lines".to_owned(),
        SchemaDef::of_type("integer"),
    );
    diff_bounds_schema
        .properties
        .insert("allow_new_files".to_owned(), SchemaDef::of_type("boolean"));
    diff_bounds_schema.required = vec!["against_gate".to_owned(), "max_changed_lines".to_owned()];
    code_checks.push(CheckCapability {
        name: "diff_bounds".to_owned(),
        input_schema: diff_bounds_schema,
        observes_changed_paths: false,
    });
    let lint = StubDomainProvider::new(
        "lint",
        DomainCapabilities {
            checks: vec![CheckCapability {
                name: "lint".to_owned(),
                input_schema: SchemaDef::object(),
                observes_changed_paths: true,
            }],
            context: vec![ContextCapability::simple("edit_pulse")],
            ..DomainCapabilities::default()
        },
    );
    let node_ctx = |name: &str| ContextCapability {
        name: name.to_owned(),
        scope_mode: ContextScopeMode::NodeOnly,
        default_paths_key: None,
        input_schema: SchemaDef::object(),
    };
    let code = StubDomainProvider::new(
        "code",
        DomainCapabilities {
            actions: vec![],
            checks: code_checks,
            context: vec![
                node_ctx("symbols"),
                node_ctx("tests"),
                ContextCapability::simple("external_callers"),
                ContextCapability::simple("review_signals"),
            ],
            supports_collection_context: false,
            tools: vec![],
        },
    );
    let docs = StubDomainProvider::new(
        "docs",
        DomainCapabilities {
            actions: vec![],
            checks: empty_checks(&["links", "specs"]),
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
    );
    let url_schema = strict_string_schema("url");
    let http = StubDomainProvider::new(
        "http",
        DomainCapabilities {
            actions: vec![action_cap("deploy", url_schema.clone(), true)],
            checks: empty_checks(&["health"]),
            context: vec![ContextCapability::simple("endpoints")],
            supports_collection_context: false,
            tools: vec![probe_tool("Probe HTTP endpoint", url_schema)],
        },
    );
    CompositeDomainProvider::with_module_flags(
        vec![
            Arc::new(code),
            Arc::new(lint),
            Arc::new(docs),
            Arc::new(http),
        ],
        BTreeMap::from([("http".to_owned(), true)]),
    )
    .expect("mock providers valid")
}

pub(super) fn disabled_code_and_docs_modules() -> SubsystemRegistry {
    SubsystemRegistry {
        disabled: BTreeSet::from(["code".to_owned(), "docs".to_owned()]),
        ..SubsystemRegistry::default()
    }
}
