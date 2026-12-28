use super::budget::{BudgetFactsReq, BudgetSpansProvider, BudgetTestFacts};
use super::capabilities::{
    split_qualified, ActionCapability, CheckCapability, ContextCapability, ContextRef,
    DomainCapabilities, DomainToolDef, DomainToolOutput,
};
use super::domain::{
    DomainActionReq, DomainActionResult, DomainCheckOutcome, DomainCheckReq, DomainContextReq,
    DomainProvider, DomainToolReq, FreshnessObservation,
};
use super::validation::{ConfigDiagnostic, ConfigScope, ConfigValidation};
use crate::contracts::ids::DomainId;
use crate::contracts::schema::{AdditionalPropertiesDef, SchemaDef};
use crate::errors::{AcddError, ErrorCode, DIAG_PLUGIN_DOMAIN_DISABLED};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Return `true` if `name` matches a built-in static MCP tool declared by the subsystem registry.
pub fn is_builtin_mcp_tool(name: &str) -> bool {
    crate::subsystems::builtin_tool_names().any(|tool| tool == name)
}

struct RegisteredProvider {
    provider: Arc<dyn DomainProvider>,
    capabilities: DomainCapabilities,
    enabled: bool,
}

#[derive(Clone)]
struct RegisteredPluginTool {
    domain_id: DomainId,
    def: DomainToolDef,
}

/// Fail-closed registry and dispatcher composing host and external `DomainProvider`s.
///
/// Rejects duplicate `domain_id`, duplicate `<domain>_<name>` plugin tool names, invalid capability schemas,
/// and collisions with the 17 built-in MCP tools at construction time.
#[derive(Default)]
pub struct CompositeDomainProvider {
    providers: BTreeMap<String, RegisteredProvider>,
    plugin_tools: BTreeMap<String, RegisteredPluginTool>,
    collection_context_domain: Option<String>,
    budget_spans: Option<Arc<dyn BudgetSpansProvider>>,
}

impl CompositeDomainProvider {
    /// Register domain providers while honoring explicit `modules:` enablement flags (`domain_id -> bool`).
    ///
    /// Built-in `"code"`, `"docs"`, and `"spec"` default to enabled (`true`) when absent from `enabled_flags`;
    /// external domain providers default to disabled (`false`) unless explicitly enabled.
    pub fn with_module_flags(
        providers: Vec<Arc<dyn DomainProvider>>,
        enabled_flags: BTreeMap<String, bool>,
    ) -> std::result::Result<Self, AcddError> {
        let mut composite = Self::default();
        for provider in providers {
            let domain_id = DomainId::new(provider.domain_id())?;
            if composite.providers.contains_key(domain_id.as_str()) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("duplicate DomainProvider registration for domain '{domain_id}'"),
                ));
            }

            let caps = provider.capabilities();
            caps.validate(domain_id.as_str())?;
            if caps.supports_collection_context {
                if let Some(ref existing) = composite.collection_context_domain {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "duplicate collection context provider registered by domains '{existing}' and '{domain_id}'"
                        ),
                    ));
                }
                composite.collection_context_domain = Some(domain_id.as_str().to_owned());
            }

            for tool in &caps.tools {
                let full_name = format!("{domain_id}_{}", tool.name);
                if is_builtin_mcp_tool(&full_name) {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "plugin tool '{full_name}' from domain '{domain_id}' collides with built-in MCP tool"
                        ),
                    ));
                }
                if let Some(existing) = composite.plugin_tools.get(&full_name) {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "duplicate plugin tool '{full_name}' registered by domains '{}' and '{domain_id}'",
                            existing.domain_id
                        ),
                    ));
                }
                composite.plugin_tools.insert(
                    full_name,
                    RegisteredPluginTool {
                        domain_id: domain_id.clone(),
                        def: tool.clone(),
                    },
                );
            }

            let default_enabled =
                crate::subsystems::SubsystemId::for_provider_domain(domain_id.as_str()).is_some();
            let enabled = enabled_flags
                .get(domain_id.as_str())
                .copied()
                .unwrap_or(default_enabled);
            composite.providers.insert(
                domain_id.as_str().to_owned(),
                RegisteredProvider {
                    provider,
                    capabilities: caps,
                    enabled,
                },
            );
        }
        Ok(composite)
    }

    /// Register the host capability that computes content-bound submit budget facts.
    #[must_use]
    pub fn with_budget_spans(mut self, provider: Option<Arc<dyn BudgetSpansProvider>>) -> Self {
        self.budget_spans = provider;
        self
    }

    /// Content-bound budget test facts, or `None` when no provider is registered or the facts are unavailable.
    pub fn budget_test_facts(&self, req: &BudgetFactsReq) -> Option<BudgetTestFacts> {
        self.budget_spans.as_ref()?.budget_test_facts(req)
    }

    /// Return whether `domain_id` is registered and enabled.
    pub fn is_domain_enabled(&self, domain_id: &str) -> bool {
        self.providers
            .get(domain_id)
            .is_some_and(|entry| entry.enabled)
    }

    /// Return all active plugin tools as `(full_name, DomainToolDef)` sorted by full name (`<domain>_<name>`).
    pub fn plugin_tools(&self) -> Vec<(String, DomainToolDef)> {
        self.plugin_tools
            .iter()
            .filter(|(_, tool)| self.is_domain_enabled(tool.domain_id.as_str()))
            .map(|(full_name, tool)| (full_name.clone(), tool.def.clone()))
            .collect()
    }

    fn resolve_provider_capability<'s, 'q, T>(
        &'s self,
        qualified: &'q str,
        kind: &'static str,
        items: impl FnOnce(&'s DomainCapabilities) -> &'s [T],
        name_of: impl Fn(&T) -> &str,
    ) -> std::result::Result<(&'s RegisteredProvider, &'q str, &'s T), AcddError> {
        let (domain, cap_name) = split_qualified(qualified, kind)?;
        let entry = self.active_provider(domain)?;
        let cap = items(&entry.capabilities)
            .iter()
            .find(|item| name_of(item) == cap_name)
            .ok_or_else(|| {
                AcddError::new(
                    ErrorCode::DomainCapabilityUnavailable,
                    format!("{kind} '{qualified}' is not provided by domain '{domain}'"),
                )
            })?;
        Ok((entry, cap_name, cap))
    }

    fn resolve_action_capability<'s, 'q>(
        &'s self,
        qualified: &'q str,
    ) -> std::result::Result<(&'s RegisteredProvider, &'q str, &'s ActionCapability), AcddError>
    {
        self.resolve_provider_capability(qualified, "action", |c| &c.actions, |a| &a.name)
    }

    fn resolve_check_capability<'s, 'q>(
        &'s self,
        qualified: &'q str,
    ) -> std::result::Result<(&'s RegisteredProvider, &'q str, &'s CheckCapability), AcddError>
    {
        self.resolve_provider_capability(qualified, "check", |c| &c.checks, |c| &c.name)
    }

    /// Validate a qualified action reference (`<domain>.<action>`) and its `with:` parameters fail-closed.
    pub fn validate_action_ref(
        &self,
        qualified: &str,
        params: &Value,
    ) -> std::result::Result<(), AcddError> {
        let (_, _, cap) = self.resolve_action_capability(qualified)?;
        cap.input_schema
            .validate_value(params, &format!("call.{qualified}.with"))
    }

    /// Validate a qualified check reference (`<domain>.<check>`) and its parameters fail-closed.
    pub fn validate_check_ref(
        &self,
        qualified: &str,
        params: &Value,
    ) -> std::result::Result<(), AcddError> {
        let (_, _, cap) = self.resolve_check_capability(qualified)?;
        cap.input_schema
            .validate_value(params, &format!("checks.{qualified}"))
    }

    /// Return the `domain_id` of the registered provider declaring `supports_collection_context: true`, if any.
    pub fn collection_context_domain(&self) -> Option<&str> {
        self.collection_context_domain.as_deref()
    }

    fn active_collection_provider<'s>(
        &'s self,
        ctx_ref: &ContextRef,
    ) -> std::result::Result<&'s RegisteredProvider, AcddError> {
        let Some(ref domain) = self.collection_context_domain else {
            return Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("no registered domain provider supports collection context '{ctx_ref}'"),
            ));
        };
        self.active_provider(domain)
    }

    /// Look up the [`ContextCapability`] metadata for a [`ContextRef`] (`Ok(None)` for `paths.*` / `specs.*`).
    pub fn context_capability(
        &self,
        ctx_ref: &ContextRef,
    ) -> std::result::Result<Option<&ContextCapability>, AcddError> {
        match ctx_ref {
            ContextRef::Paths(_) | ContextRef::Specs(_) => {
                self.active_collection_provider(ctx_ref)?;
                Ok(None)
            }
            ContextRef::Domain { .. } => {
                let qualified = ctx_ref.as_qualified_string();
                let (_, _, cap) = self.resolve_provider_capability(
                    &qualified,
                    "context lens",
                    |c| &c.context,
                    |c| &c.name,
                )?;
                Ok(Some(cap))
            }
        }
    }

    /// Validate a [`ContextRef`] and its optional `with:` parameters fail-closed.
    pub fn validate_context_ref(
        &self,
        ctx_ref: &ContextRef,
        params: &Value,
    ) -> std::result::Result<(), AcddError> {
        match self.context_capability(ctx_ref)? {
            None => {
                let schema = collection_context_input_schema();
                validate_context_params(&schema, params, &format!("context.{ctx_ref}.with"))
            }
            Some(cap) => validate_context_params(
                &cap.input_schema,
                params,
                &format!("context.{ctx_ref}.with"),
            ),
        }
    }

    /// Validate that a plugin tool name `<domain>_<name>` is registered and its domain is enabled.
    pub fn validate_plugin_tool_name(&self, full_name: &str) -> std::result::Result<(), AcddError> {
        let Some(tool) = self.plugin_tools.get(full_name) else {
            return Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("plugin tool '{full_name}' is not registered"),
            ));
        };
        if !self.is_domain_enabled(tool.domain_id.as_str()) {
            return Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!(
                    "plugin tool '{full_name}' is unavailable because domain '{}' is disabled",
                    tool.domain_id
                ),
            )
            .with_diag_code(DIAG_PLUGIN_DOMAIN_DISABLED));
        }
        Ok(())
    }

    /// Return whether the qualified `<domain>.<check>` declares changed-path observation;
    /// unresolved or unavailable checks are non-observing (resolution errors surface at verify).
    pub fn check_observes_changed_paths(&self, qualified: &str) -> bool {
        self.resolve_check_capability(qualified)
            .is_ok_and(|(_, _, cap)| cap.observes_changed_paths)
    }

    /// Return the `ActionCapability` metadata for a qualified `<domain>.<action>`.
    pub fn action_capability(
        &self,
        qualified: &str,
    ) -> std::result::Result<&ActionCapability, AcddError> {
        let (_, _, cap) = self.resolve_action_capability(qualified)?;
        Ok(cap)
    }

    /// Validate and dispatch `call: <domain>.<action>` to the owning enabled provider.
    pub fn execute_action(
        &self,
        qualified: &str,
        params: &Value,
        idempotency_key: &str,
        req: &DomainActionReq,
    ) -> Result<DomainActionResult> {
        let (entry, action_name, cap) = self.resolve_action_capability(qualified)?;
        cap.input_schema
            .validate_value(params, &format!("call.{qualified}.with"))?;
        entry
            .provider
            .execute_action(action_name, params, idempotency_key, req)
    }

    /// Look up a previously started mutating action result on the owning enabled provider.
    pub fn lookup_action_result(
        &self,
        qualified: &str,
        idempotency_key: &str,
    ) -> Result<Option<DomainActionResult>> {
        let (entry, action_name, _cap) = self.resolve_action_capability(qualified)?;
        entry
            .provider
            .lookup_action_result(action_name, idempotency_key)
    }

    /// Validate and execute `checks: [<domain>.<check>]` on the owning enabled provider.
    pub fn run_check(
        &self,
        qualified: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        let (entry, check_name, cap) = self.resolve_check_capability(qualified)?;
        cap.input_schema
            .validate_value(params, &format!("checks.{qualified}"))?;
        entry.provider.run_check(check_name, params, req)
    }

    /// Validate and observe freshness inputs for `checks: [<domain>.<check>]` on the owning enabled provider.
    pub fn observe_freshness(
        &self,
        qualified: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<FreshnessObservation> {
        let (entry, check_name, cap) = self.resolve_check_capability(qualified)?;
        cap.input_schema
            .validate_value(params, &format!("checks.{qualified}"))?;
        entry.provider.observe_freshness(check_name, params, req)
    }

    /// Validate and fetch `context:` (`paths.<name>`, `specs.<name>`, or `<domain>.<lens>`) from the owning enabled provider.
    pub fn provide_context(&self, qualified: &str, req: &DomainContextReq) -> Result<Value> {
        let ctx_ref = ContextRef::parse(qualified)?;
        self.validate_context_ref(&ctx_ref, &req.params)?;
        match &ctx_ref {
            ContextRef::Paths(_) | ContextRef::Specs(_) => {
                let entry = self.active_collection_provider(&ctx_ref)?;
                entry.provider.provide_context(qualified, req)
            }
            ContextRef::Domain { domain, name } => {
                let entry = self.active_provider(domain)?;
                entry.provider.provide_context(name, req)
            }
        }
    }

    /// Validate and invoke an external plugin tool `<domain>_<name>`.
    pub fn call_tool(
        &self,
        full_name: &str,
        args: &Value,
        req: &DomainToolReq,
    ) -> Result<DomainToolOutput> {
        let Some(tool) = self.plugin_tools.get(full_name) else {
            return Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("plugin tool '{full_name}' is not registered"),
            )
            .into());
        };
        let entry = self.active_provider(tool.domain_id.as_str())?;
        tool.def
            .input_schema
            .validate_value(args, &format!("tool.{full_name}.args"))?;
        entry.provider.call_tool(&tool.def.name, args, req)
    }

    /// Route configuration validation to enabled providers: a file goes to the first provider that
    /// owns it (`None` when unowned, even if its findings are empty); workspace scope merges every
    /// provider's findings. Provider errors become failing diagnostics.
    pub fn validate_config(&self, scope: &ConfigScope<'_>) -> Option<ConfigValidation> {
        let (is_file, path) = match scope {
            ConfigScope::File { rel_path, .. } => (true, *rel_path),
            ConfigScope::Workspace => (false, crate::config::ACDD_CONFIG_FILE),
        };
        let mut merged: Option<ConfigValidation> = None;
        for (domain_id, entry) in self.providers.iter().filter(|(_, e)| e.enabled) {
            let found = match entry.provider.validate_config(scope) {
                Ok(None) => continue,
                Ok(Some(found)) => found,
                Err(err) => ConfigValidation {
                    diagnostics: vec![ConfigDiagnostic {
                        path: path.to_owned(),
                        code: err
                            .downcast_ref::<AcddError>()
                            .map_or(
                                ErrorCode::DomainCapabilityUnavailable.as_str(),
                                AcddError::effective_diag_code,
                            )
                            .to_owned(),
                        message: format!("domain '{domain_id}' config validation failed: {err}"),
                        passed: false,
                    }],
                    ..Default::default()
                },
            };
            let total = merged.get_or_insert_with(Default::default);
            total.diagnostics.extend(found.diagnostics);
            total.warnings.extend(found.warnings);
            if is_file {
                break;
            }
        }
        merged
    }

    /// Collect optional read-only `DomainProvider::swarm_health` projections across enabled domains.
    pub fn swarm_health(&self, run_id: &str, container: Option<&str>) -> Result<Option<Value>> {
        let mut health_map = serde_json::Map::new();
        for (domain_id, entry) in &self.providers {
            if !entry.enabled {
                continue;
            }
            if let Some(val) = entry.provider.swarm_health(run_id, container)? {
                health_map.insert(domain_id.clone(), val);
            }
        }
        Ok((!health_map.is_empty()).then_some(Value::Object(health_map)))
    }

    fn active_provider(&self, domain: &str) -> std::result::Result<&RegisteredProvider, AcddError> {
        let Some(entry) = self.providers.get(domain) else {
            return Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("domain provider '{domain}' is not registered"),
            ));
        };
        if !entry.enabled {
            return Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("domain provider '{domain}' is disabled in modules configuration"),
            ));
        }
        Ok(entry)
    }
}

fn collection_context_input_schema() -> SchemaDef {
    let mut schema = SchemaDef::object();
    schema.additional_properties = Some(AdditionalPropertiesDef::Boolean(false));
    schema
}

fn validate_context_params(
    schema: &SchemaDef,
    params: &Value,
    path: &str,
) -> std::result::Result<(), AcddError> {
    if params.is_null() && schema.schema_type == "object" {
        schema.validate_value(&json!({}), path)
    } else {
        schema.validate_value(params, path)
    }
}
