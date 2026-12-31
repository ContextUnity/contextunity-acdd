//! Thin host adapter for lint configuration validation over [`SubprocessCodeProvider`].

use super::super::common::code_provider_for;
use super::common::LintDomainProvider;
use acdd_core::ports::code_client::{
    CodeProviderClient, CodeRequest, CodeResponse, EffectiveAdapterWire, ValidateLintScopeWire,
};
use acdd_core::ports::{is_rel_under_dirs, ConfigDiagnostic, ConfigScope, ConfigValidation};
use anyhow::Result;
use serde_json::json;

impl LintDomainProvider {
    pub(super) fn validate_config_scope(
        &self,
        scope: &ConfigScope<'_>,
    ) -> Result<Option<ConfigValidation>> {
        let wire_scope = match *scope {
            ConfigScope::File { rel_path, content } => {
                if !is_rel_under_dirs(rel_path, &self.config.lint_dirs) {
                    return Ok(None);
                }
                ValidateLintScopeWire::File {
                    rel_path: rel_path.to_owned(),
                    content: content.to_owned(),
                }
            }
            ConfigScope::Workspace => ValidateLintScopeWire::Workspace {},
        };
        let client = code_provider_for(&self.root, &self.root, self.code_db.as_deref());
        let resp = client.call(&CodeRequest::ValidateLintConfig {
            adapter: EffectiveAdapterWire::from_adapter(&self.config),
            scope: wire_scope,
        })?;
        match resp {
            CodeResponse::ValidateLintConfig { validation } => {
                Ok(validation.map(|v| ConfigValidation {
                    diagnostics: v
                        .diagnostics
                        .into_iter()
                        .map(|d| ConfigDiagnostic {
                            path: d.path,
                            code: d.code,
                            message: d.message,
                            passed: d.passed,
                        })
                        .collect(),
                    warnings: v
                        .warnings
                        .into_iter()
                        .map(|w| {
                            let mut obj = json!({
                                "code": w.code,
                                "rule_id": w.rule_id,
                                "selectors": w.selectors,
                                "message": w.message,
                            });
                            if let Some(p) = w.path {
                                obj["path"] = json!(p);
                            }
                            if let Some(l) = w.line {
                                obj["line"] = json!(l);
                            }
                            obj
                        })
                        .collect(),
                }))
            }
            other => anyhow::bail!("unexpected validate_lint_config response: {other:?}"),
        }
    }
}
