//! `lint` provider ownership of lint-file validation and unmatched-selector workspace warnings.

use super::common::LintDomainProvider;
use crate::state_bridge::worktree_db::open_strict_readonly_code_snapshot;
use acdd_code::lint_contract::validate_lint_file_yaml;
use acdd_code::spectrum::lint::collect_unmatched_rule_selector_warnings;
use acdd_core::ports::{is_rel_under_dirs, ConfigDiagnostic, ConfigScope, ConfigValidation};
use anyhow::Result;

impl LintDomainProvider {
    pub(super) fn validate_config_scope(
        &self,
        scope: &ConfigScope<'_>,
    ) -> Result<Option<ConfigValidation>> {
        let mut found = ConfigValidation::default();
        match *scope {
            ConfigScope::File { rel_path, content } => {
                if !is_rel_under_dirs(rel_path, &self.config.lint_dirs) {
                    return Ok(None);
                }
                let outcome = validate_lint_file_yaml(rel_path, content);
                found.diagnostics.push(ConfigDiagnostic {
                    path: rel_path.to_owned(),
                    passed: outcome.is_ok(),
                    code: outcome
                        .as_ref()
                        .map_or_else(|e| e.effective_diag_code(), |()| "LINT_VALID")
                        .to_owned(),
                    message: outcome.as_ref().map_or_else(ToString::to_string, |()| {
                        format!("validated lint rules in {rel_path}")
                    }),
                });
            }
            ConfigScope::Workspace => {
                let arch = match acdd_code::lint_contract::load_architecture(
                    &self.root,
                    &self.config.lint_dirs,
                ) {
                    Ok(arch) => arch,
                    Err(err) => {
                        found.diagnostics.push(ConfigDiagnostic {
                            path: acdd_core::config::ACDD_CONFIG_FILE.to_owned(),
                            passed: false,
                            code: err.effective_diag_code().to_owned(),
                            message: err.to_string(),
                        });
                        return Ok(Some(found));
                    }
                };
                let arch = &arch;
                found.diagnostics.push(ConfigDiagnostic {
                    path: acdd_core::config::ACDD_CONFIG_FILE.to_owned(),
                    passed: true,
                    code: "LINT_CONFIG_VALID".to_owned(),
                    message: format!(
                        "validated lint configuration ({} lint zones, {} lint rules)",
                        arch.zones.len(),
                        arch.rules.len()
                    ),
                });
                if let Some(session) = open_strict_readonly_code_snapshot(
                    &self.root,
                    &self.root,
                    self.code_db.as_deref(),
                ) {
                    found.warnings =
                        collect_unmatched_rule_selector_warnings(session.reader(), arch)?;
                }
            }
        }
        Ok(Some(found))
    }
}
