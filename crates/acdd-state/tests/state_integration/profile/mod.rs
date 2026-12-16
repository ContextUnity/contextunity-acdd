pub(super) use acdd_core::contracts::ids::{
    CommitOid, GateId, NodeCursor, RunId, RunName, TreeOid, WorkerId,
};
pub(super) use acdd_core::contracts::schema::{AdditionalPropertiesDef, SchemaDef};
pub(super) use acdd_core::errors::ErrorCode;
pub(super) use acdd_core::ports::{
    ActionCapability, CheckCapability, CompositeDomainProvider, ContextCapability,
    ContextScopeMode, DomainCapabilities, DomainToolDef,
};
pub(super) use acdd_core::subsystems::SubsystemRegistry;
pub(super) use acdd_spec::materialize_ephemeral_goal_spec_with_options;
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

pub(super) use super::common::{pass_review_json, StubDomainProvider};

mod docs_lifecycle_and_blueprint;
mod embedded_and_schema;
mod inherit_commands_and_docs;

pub(super) fn code_and_docs_providers() -> CompositeDomainProvider {
    let code = StubDomainProvider::new(
        "code",
        DomainCapabilities {
            actions: vec![],
            checks: vec![
                CheckCapability {
                    name: "seam".to_owned(),
                    input_schema: SchemaDef::object(),
                },
                CheckCapability {
                    name: "signature_scope".to_owned(),
                    input_schema: SchemaDef::object(),
                },
                CheckCapability {
                    name: "lint".to_owned(),
                    input_schema: acdd_core::lint::lint_check_input_schema(),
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
    );
    let docs = StubDomainProvider::new(
        "docs",
        DomainCapabilities {
            actions: vec![],
            checks: vec![
                CheckCapability {
                    name: "links".to_owned(),
                    input_schema: SchemaDef::object(),
                },
                CheckCapability {
                    name: "specs".to_owned(),
                    input_schema: SchemaDef::object(),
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
    );
    let mut url_schema = SchemaDef::object();
    url_schema
        .properties
        .insert("url".to_owned(), SchemaDef::string());
    url_schema.required = vec!["url".to_owned()];
    url_schema.additional_properties = Some(AdditionalPropertiesDef::Boolean(false));

    let http = StubDomainProvider::new(
        "http",
        DomainCapabilities {
            actions: vec![ActionCapability {
                name: "deploy".to_owned(),
                input_schema: url_schema.clone(),
                mutating: true,
                supports_result_lookup: true,
            }],
            checks: vec![CheckCapability {
                name: "health".to_owned(),
                input_schema: SchemaDef::object(),
            }],
            context: vec![ContextCapability::simple("endpoints")],
            supports_collection_context: false,
            tools: vec![DomainToolDef {
                name: "probe".to_owned(),
                description: "Probe HTTP endpoint".to_owned(),
                input_schema: url_schema,
                read_only: true,
            }],
        },
    );
    CompositeDomainProvider::with_module_flags(
        vec![Arc::new(code), Arc::new(docs), Arc::new(http)],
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
