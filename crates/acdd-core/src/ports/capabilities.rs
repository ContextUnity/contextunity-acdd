//! Domain capability manifest types and their fail-closed declaration validation.

use crate::contracts::ids::validate_standard_ident;
use crate::contracts::schema::SchemaDef;
use crate::errors::{AcddError, ErrorCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fmt;

/// Capability descriptor for a gate `call: <domain>.<action>` step.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ActionCapability {
    /// Unqualified action name within the domain (`<action>`).
    pub name: String,
    /// Schema validating `with:` parameters passed to `execute_action`.
    pub input_schema: SchemaDef,
    /// Whether this action mutates external or domain state.
    pub mutating: bool,
    /// Whether `lookup_action_result` can recover an uncertain outcome after a crash.
    pub supports_result_lookup: bool,
}

/// Capability descriptor for a gate `checks: [<domain>.<check>]` verifier.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CheckCapability {
    /// Unqualified check name within the domain (`<check>`).
    pub name: String,
    /// Schema validating optional check parameters.
    pub input_schema: SchemaDef,
    /// Whether the check result depends on changed paths, so submit freshness must observe them.
    #[serde(default)]
    pub observes_changed_paths: bool,
}

/// Parsed canonical `context:` reference (`paths.<name>`, `specs.<name>`, or `<domain>.<name>`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContextRef {
    /// Named path group lens (`paths.<name>`).
    Paths(String),
    /// Spec collection or built-in base selector lens (`specs.<name>`).
    Specs(String),
    /// Qualified domain lens (`<domain>.<name>`).
    Domain {
        /// Owning domain identifier.
        domain: String,
        /// Unqualified lens name within `domain`.
        name: String,
    },
}

impl ContextRef {
    /// Parse a raw `<prefix>.<name>` context reference fail-closed.
    pub fn parse(raw: &str) -> std::result::Result<Self, AcddError> {
        let (domain, item) = split_qualified(raw, "context lens")?;
        Ok(match domain {
            "paths" => Self::Paths(item.to_owned()),
            "specs" => Self::Specs(item.to_owned()),
            _ => Self::Domain {
                domain: domain.to_owned(),
                name: item.to_owned(),
            },
        })
    }

    /// Render the canonical `<prefix>.<name>` wire string.
    pub fn as_qualified_string(&self) -> String {
        match self {
            Self::Paths(name) => format!("paths.{name}"),
            Self::Specs(name) => format!("specs.{name}"),
            Self::Domain { domain, name } => format!("{domain}.{name}"),
        }
    }
}

impl fmt::Display for ContextRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Paths(name) => write!(f, "paths.{name}"),
            Self::Specs(name) => write!(f, "specs.{name}"),
            Self::Domain { domain, name } => write!(f, "{domain}.{name}"),
        }
    }
}

/// Scope selection policy for a [`ContextCapability`] when assembling `DomainContextReq.admitted_scope`.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContextScopeMode {
    /// Use full `admitted_scope` (including `extended_scope` and task fallback).
    #[default]
    Admitted,
    /// Prefer `node.scope` when non-empty, falling back to `admitted_scope`.
    NodeOnly,
}

/// Capability descriptor for a gate `context:` lens exported by a `DomainProvider`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ContextCapability {
    /// Unqualified context lens name within the domain (`<lens>`).
    pub name: String,
    /// Scope selection policy (`admitted` or `node_only`).
    #[serde(default)]
    pub scope_mode: ContextScopeMode,
    /// Optional default `profile.paths.<key>` lookup used to populate `lens_globs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_paths_key: Option<String>,
    /// Schema validating optional `with:` parameters passed to `provide_context`.
    #[serde(default = "SchemaDef::object")]
    pub input_schema: SchemaDef,
}

impl ContextCapability {
    /// Construct a default `Admitted`-scope `ContextCapability` with an open object `input_schema`.
    pub fn simple(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            scope_mode: ContextScopeMode::Admitted,
            default_paths_key: None,
            input_schema: SchemaDef::object(),
        }
    }
}

/// Optional MCP/CLI plugin tool exposed by an external `DomainProvider` as `<domain>_<name>`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DomainToolDef {
    /// Unqualified tool suffix; registered globally as `<domain>_<name>`.
    pub name: String,
    /// Concise human/agent description shown in MCP `list_tools`.
    pub description: String,
    /// JSON Schema subset validating incoming tool arguments.
    pub input_schema: SchemaDef,
    /// Whether invoking this tool is read-only.
    pub read_only: bool,
}

/// Output returned by `DomainProvider::call_tool`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum DomainToolOutput {
    /// Markdown response suitable for `ADR-0006` presentation.
    Markdown(String),
    /// Structured JSON payload compacted by the host response policy.
    Json(Value),
}

/// Complete capability manifest exported by a `DomainProvider`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DomainCapabilities {
    /// Actions usable via `call: <domain>.<action>` and `with:`.
    #[serde(default)]
    pub actions: Vec<ActionCapability>,
    /// Checks usable via `checks: [<domain>.<check>]`.
    #[serde(default)]
    pub checks: Vec<CheckCapability>,
    /// Context capabilities usable via `context: [<domain>.<lens>]` or `{ context, with }`.
    #[serde(default)]
    pub context: Vec<ContextCapability>,
    /// Whether this provider handles `paths.<name>` and `specs.<name>` collection context lenses.
    #[serde(default)]
    pub supports_collection_context: bool,
    /// Optional plugin tools exposed as `<domain>_<name>`.
    #[serde(default)]
    pub tools: Vec<DomainToolDef>,
}

impl DomainCapabilities {
    /// Validate every declared capability name, uniqueness, and input schema of `domain_id`.
    pub(super) fn validate(&self, domain_id: &str) -> std::result::Result<(), AcddError> {
        let mut seen_actions = BTreeSet::new();
        for action in &self.actions {
            validate_standard_ident(&action.name, "action capability name")?;
            if !seen_actions.insert(&action.name) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "duplicate action capability '{}.{}'",
                        domain_id, action.name
                    ),
                ));
            }
            action
                .input_schema
                .validate_schema(&format!("domains.{domain_id}.actions.{}", action.name))?;
        }

        let mut seen_checks = BTreeSet::new();
        for check in &self.checks {
            validate_standard_ident(&check.name, "check capability name")?;
            if !seen_checks.insert(&check.name) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("duplicate check capability '{}.{}'", domain_id, check.name),
                ));
            }
            check
                .input_schema
                .validate_schema(&format!("domains.{domain_id}.checks.{}", check.name))?;
        }

        let mut seen_context = BTreeSet::new();
        for ctx_cap in &self.context {
            validate_standard_ident(&ctx_cap.name, "context capability name")?;
            if !seen_context.insert(&ctx_cap.name) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "duplicate context capability '{}.{}'",
                        domain_id, ctx_cap.name
                    ),
                ));
            }
            if let Some(ref key) = ctx_cap.default_paths_key {
                validate_standard_ident(key, "default_paths_key")?;
            }
            ctx_cap
                .input_schema
                .validate_schema(&format!("domains.{domain_id}.context.{}", ctx_cap.name))?;
        }

        let mut seen_tools = BTreeSet::new();
        for tool in &self.tools {
            validate_standard_ident(&tool.name, "plugin tool name")?;
            if !seen_tools.insert(&tool.name) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("duplicate tool '{}' in domain '{domain_id}'", tool.name),
                ));
            }
            tool.input_schema
                .validate_schema(&format!("domains.{domain_id}.tools.{}", tool.name))?;
        }

        Ok(())
    }
}

pub(super) fn split_qualified<'a>(
    qualified: &'a str,
    kind: &'static str,
) -> std::result::Result<(&'a str, &'a str), AcddError> {
    let Some((domain, item)) = qualified.split_once('.') else {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{kind} reference '{qualified}' must be qualified as '<domain>.<name>'"),
        ));
    };
    if domain.is_empty() || item.is_empty() || item.contains('.') {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("{kind} reference '{qualified}' must be qualified as '<domain>.<name>'"),
        ));
    }
    Ok((domain, item))
}
