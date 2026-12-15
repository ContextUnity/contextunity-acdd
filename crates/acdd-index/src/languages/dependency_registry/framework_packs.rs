use super::registry::DependencyRegistry;
use crate::languages::types::{workspace_path, LanguageFamily};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

impl DependencyRegistry {
    pub(super) fn validate_type_flow_policies(&self) -> Result<()> {
        let scopes: BTreeSet<&str> = std::iter::once("")
            .chain(
                self.framework_manifests
                    .keys()
                    .map(|(scope, _)| scope.as_str()),
            )
            .chain(
                self.scoped_packages
                    .values()
                    .flat_map(|scopes| scopes.keys().map(String::as_str)),
            )
            .collect();
        for scope in scopes {
            let path = if scope.is_empty() {
                "__type_flow_probe__".to_owned()
            } else {
                format!("{scope}/__type_flow_probe__")
            };
            let context = self.language_context_for_path(&path);
            anyhow::ensure!(
                context
                    .class_hierarchy_receivers
                    .iter()
                    .filter(|rule| !rule.returns.is_empty())
                    .count()
                    <= 128,
                "effective return-policy row bound exceeded"
            );
            for row in &context.class_hierarchy_receivers {
                row.validate_returns(4096)?;
            }
            let mut receiver_type_limits = BTreeMap::<&str, (usize, usize)>::new();
            for rule in &context.syntax_rules {
                let crate::languages::manifests::syntax::SyntaxOperation::ReceiverType { receiver } =
                    &rule.operation
                else {
                    continue;
                };
                let (clauses, literals) = receiver_type_limits
                    .entry(rule.language.as_str())
                    .or_default();
                *clauses += receiver.argument_factories.len();
                *literals += receiver
                    .argument_factories
                    .iter()
                    .map(|factory| factory.literals.len())
                    .sum::<usize>();
            }
            for (clauses, literals) in receiver_type_limits.values() {
                anyhow::ensure!(
                    *clauses <= 128 && *literals <= 4096,
                    "effective literal-factory bounds exceeded"
                );
            }
        }
        Ok(())
    }

    pub(super) fn prepare_scoped_policies(&mut self) -> Result<()> {
        use crate::languages::manifests::{projections::NamedBindingForm, syntax::SyntaxOperation};
        for manifest in self
            .framework_manifests
            .values()
            .chain(self.standard_framework_manifests.values())
        {
            for rule in &manifest.syntax_rules {
                match &rule.operation {
                    SyntaxOperation::NamedBinding {
                        binding:
                            NamedBindingForm::CallReference {
                                provider_scopes, ..
                            },
                        ..
                    } => {
                        for provider in provider_scopes {
                            let workspace = if provider.workspace.is_empty() {
                                String::new()
                            } else {
                                format!("[{}]", provider.workspace)
                            };
                            anyhow::ensure!(
                                self.workspaces.contains(&workspace),
                                "unknown or disabled named provider workspace: {}",
                                provider.workspace
                            );
                            let scope = match (workspace.is_empty(), provider.project.is_empty()) {
                                (true, _) => provider.project.clone(),
                                (false, true) => workspace,
                                (false, false) => format!("{workspace}/{}", provider.project),
                            };
                            if self
                                .own_packages
                                .get(&scope)
                                .is_some_and(|packages| packages.contains(&provider.package))
                            {
                                self.named_provider_scopes.insert(provider.clone(), scope);
                            }
                        }
                    }
                    SyntaxOperation::HttpClientCall {
                        target_context: Some(context),
                        ..
                    } => {
                        for path in context.request_owners.iter().chain(&context.route_owners) {
                            anyhow::ensure!(
                                self.workspaces.contains(workspace_path(path).0),
                                "unknown or disabled HTTP context workspace: {path}"
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn component_environment_config_path(
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    path: &str,
    scope: &str,
    package: &str,
    config_file: &str,
    dependencies: &DependencyRegistry,
) -> Option<String> {
    rule.activation_family()
        .is_some_and(|family| dependencies.declares_for_path(family, path, package))
        .then(|| crate::languages::manifests::semantic::scoped_relative_path(scope, config_file))
}

pub(crate) fn component_export_matches_provider(
    provider_path: &str,
    scope: &str,
    directory: &str,
    extension: &str,
    dependencies: &DependencyRegistry,
) -> bool {
    dependencies.nearest_manifest_scope_for_path(LanguageFamily("javascript"), provider_path)
        == Some(scope)
        && crate::languages::manifests::semantic::relative_under_directory(
            provider_path,
            scope,
            directory,
        )
        .is_some_and(|tail| !tail.contains('/') && tail.ends_with(extension))
}

pub(crate) fn active_component_module_additions<'a>(
    configuration: &'a crate::languages::manifests::semantic::ComponentConfigurationFact,
    modules: &'a BTreeMap<String, crate::languages::manifests::syntax::ComponentModule>,
    rule: &'a crate::languages::manifests::syntax::SyntaxRule,
    path: &'a str,
    dependencies: &'a DependencyRegistry,
) -> impl Iterator<
    Item = (
        &'a str,
        &'a crate::languages::manifests::syntax::ComponentModule,
    ),
> {
    configuration.modules.iter().filter_map(move |name| {
        let addition = modules.get(name).filter(|addition| {
            rule.activation_family().is_some_and(|family| {
                dependencies.declares_for_path(family, path, &addition.package)
            })
        })?;
        Some((name.as_str(), addition))
    })
}
