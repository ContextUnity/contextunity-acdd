//! Compiled per-scope language contexts and framework-manifest queries of a [`DependencyRegistry`].

use super::registry::{package_identity, DependencyRegistry, LanguageContextKey};
use crate::languages::context::{LanguageContext, RuleIRHandle};
use crate::languages::manifests::{
    ActivationCondition, ActivationMatch, FrameworkManifest, RuleIdentity,
};
use crate::languages::types::{workspace_path, LanguageFamily};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

struct DirectoryContextEntry {
    registry_digest: String,
    dir: String,
    context: Arc<LanguageContext>,
}

thread_local! {
    static LEGACY_LANGUAGE_CONTEXT_CACHE: RefCell<HashMap<(String, LanguageContextKey), Arc<LanguageContext>>> =
        RefCell::new(HashMap::new());
    static DIRECTORY_LANGUAGE_CONTEXT_CACHE: RefCell<HashMap<u64, DirectoryContextEntry>> =
        RefCell::new(HashMap::new());
}

fn push_route_origins(
    origins: &mut HashMap<
        (bool, usize),
        crate::semantic::types::framework_facts::ExtractionRuleOrigin,
    >,
    is_decorator: bool,
    base: usize,
    pack: &str,
    identities: impl Iterator<Item = RuleIdentity>,
) {
    for (index, identity) in identities.enumerate() {
        origins.insert(
            (is_decorator, base + index),
            crate::semantic::types::framework_facts::ExtractionRuleOrigin {
                pack: pack.to_owned(),
                rule: serde_json::to_string(&identity).expect("typed route identity"),
            },
        );
    }
}

/// Per-workspace subclass and override rules collected from enabled framework manifests.
pub(crate) struct DeadTailsManifestRules<'a> {
    pub(crate) entrypoints: std::collections::HashSet<String>,
    pub(crate) modeled: std::collections::HashSet<&'a str>,
    pub(crate) overrides: Vec<(&'a str, &'a [String])>,
}

impl DependencyRegistry {
    /// Enabled framework manifests (bundled and local) in effect for `workspace`.
    fn enabled_framework_manifests<'a>(
        &'a self,
        workspace: &'a str,
    ) -> impl Iterator<Item = &'a FrameworkManifest> + 'a {
        self.effective_manifest_names(workspace)
            .into_iter()
            .filter_map(move |name| {
                self.framework_manifests
                    .get(&(workspace.to_owned(), name.to_owned()))
                    .or_else(|| self.standard_framework_manifests.get(name))
            })
            .filter(|manifest| manifest.enabled)
    }

    /// What framework manifests say about subclasses in `workspace`: the base names whose subclasses
    /// are entrypoints, the qualified names of the base classes they model member by member, and
    /// `(base, override_patterns)` rules for proven subclasses.
    pub(crate) fn dead_tails_manifest_rules<'a>(
        &'a self,
        workspace: &'a str,
    ) -> DeadTailsManifestRules<'a> {
        let entrypoints = self
            .enabled_framework_manifests(workspace)
            .flat_map(|manifest| manifest.subclass_entrypoints.iter().cloned())
            .collect();
        let modeled = self
            .enabled_framework_manifests(workspace)
            .flat_map(|manifest| &manifest.class_hierarchy_receivers)
            .flat_map(|rule| &rule.bases)
            .map(String::as_str)
            .collect();
        let overrides = self
            .enabled_framework_manifests(workspace)
            .flat_map(|manifest| &manifest.class_hierarchy_receivers)
            .filter(|rule| !rule.overrides.is_empty())
            .flat_map(|rule| {
                rule.bases
                    .iter()
                    .map(move |base| (base.as_str(), rule.overrides.as_slice()))
            })
            .collect();
        DeadTailsManifestRules {
            entrypoints,
            modeled,
            overrides,
        }
    }

    /// Collects enabled `test_context_paths` across bundled and local framework manifests of every discovered workspace.
    pub(crate) fn test_context_paths(&self) -> Vec<String> {
        self.distinct_manifest_values(|manifest| &manifest.test_context_paths)
    }

    /// Collects enabled `io_sinks` across bundled and local framework manifests of every discovered workspace.
    pub(crate) fn io_sinks(&self) -> Vec<String> {
        self.distinct_manifest_values(|manifest| &manifest.io_sinks)
    }

    fn distinct_manifest_values(
        &self,
        field: impl Fn(&FrameworkManifest) -> &Vec<String>,
    ) -> Vec<String> {
        let mut values = Vec::new();
        for value in std::iter::once("")
            .chain(self.workspaces.iter().map(String::as_str))
            .flat_map(|workspace| self.enabled_framework_manifests(workspace))
            .flat_map(field)
        {
            if !values.contains(value) {
                values.push(value.clone());
            }
        }
        values
    }

    /// Loads the built-in framework rules without requiring dependency manifests.
    fn effective_manifest_names(&self, workspace: &str) -> BTreeSet<&str> {
        let mut names: BTreeSet<&str> = self
            .standard_framework_manifests
            .keys()
            .map(String::as_str)
            .collect();
        names.extend(
            self.framework_manifests
                .keys()
                .filter(|(scope, _)| scope == workspace)
                .map(|(_, name)| name.as_str()),
        );
        names
    }

    /// Reuses merged extraction rules for files with the same workspace and package scope.
    pub fn language_context_for_path(&self, path: &str) -> Arc<LanguageContext> {
        let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&(self.digest.as_str(), dir), &mut hasher);
        let hash = std::hash::Hasher::finish(&hasher);
        if let Some(context) = DIRECTORY_LANGUAGE_CONTEXT_CACHE.with(|cache| {
            cache.borrow().get(&hash).and_then(|entry| {
                (entry.registry_digest == self.digest && entry.dir == dir)
                    .then(|| Arc::clone(&entry.context))
            })
        }) {
            return context;
        }

        let key = self.language_context_key(path);
        let context = if let Some(context) = self.language_contexts.get(&key) {
            Arc::clone(context)
        } else {
            let key = (self.digest.clone(), key);
            if let Some(context) =
                LEGACY_LANGUAGE_CONTEXT_CACHE.with(|cache| cache.borrow().get(&key).cloned())
            {
                context
            } else {
                let mut context = self.build_language_context(path);
                if !self.rule_ir.contains_key(workspace_path(path).0) {
                    context.rule_ir = RuleIRHandle::default();
                }
                let context = Arc::new(context);
                LEGACY_LANGUAGE_CONTEXT_CACHE.with(|cache| {
                    let mut cache = cache.borrow_mut();
                    if cache.len() >= 128 {
                        cache.clear();
                    }
                    cache.insert(key, Arc::clone(&context));
                });
                context
            }
        };

        DIRECTORY_LANGUAGE_CONTEXT_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 512 {
                cache.clear();
            }
            cache.insert(
                hash,
                DirectoryContextEntry {
                    registry_digest: self.digest.clone(),
                    dir: dir.to_owned(),
                    context: Arc::clone(&context),
                },
            );
        });
        context
    }

    fn language_context_key(&self, path: &str) -> LanguageContextKey {
        let (workspace, _) = workspace_path(path);
        let families: BTreeSet<_> = LanguageFamily::compiled().collect();
        let scopes = families
            .into_iter()
            .map(|family| {
                let scope = self
                    .nearest_manifest_scope_for_path(LanguageFamily(family), path)
                    .unwrap_or(workspace);
                (family.to_owned(), scope.to_owned())
            })
            .collect();
        (workspace.to_owned(), scopes)
    }

    fn build_language_context(&self, path: &str) -> LanguageContext {
        let (workspace, _) = workspace_path(path);
        let names = self.effective_manifest_names(workspace);

        let mut context = LanguageContext::default();
        for name in names {
            let Some(manifest) = self.effective_framework_manifest(path, name) else {
                continue;
            };
            push_route_origins(
                &mut context.route_rule_origins,
                true,
                context.route_decorators.len(),
                &manifest.name,
                manifest.route_decorators.iter().map(|rule| rule.identity()),
            );
            push_route_origins(
                &mut context.route_rule_origins,
                false,
                context.route_calls.len(),
                &manifest.name,
                manifest.route_calls.iter().map(|rule| rule.identity()),
            );
            context
                .class_hierarchy_receivers
                .extend(manifest.class_hierarchy_receivers.iter().cloned());
            context
                .route_decorators
                .extend(manifest.route_decorators.iter().cloned());
            context
                .route_calls
                .extend(manifest.route_calls.iter().cloned().map(|mut rule| {
                    rule.registration_guard = rule.registration_guard.map(|id| {
                        serde_json::to_string(&(&manifest.name, id))
                            .expect("rule identity strings serialize")
                    });
                    rule
                }));
            for (index, rule) in manifest.di_calls.iter().enumerate() {
                context.di_rule_origins.insert(
                    context.di_calls.len() + index,
                    crate::semantic::types::framework_facts::ExtractionRuleOrigin {
                        pack: manifest.name.clone(),
                        rule: serde_json::to_string(&rule.identity()).expect("typed DI identity"),
                    },
                );
            }
            context.di_calls.extend(manifest.di_calls.iter().cloned());

            for rule in &manifest.syntax_rules {
                let rule_family = rule.activation_family();
                let outcome =
                    ActivationCondition::matches_workspace_slice(&rule.activation, |pkg| {
                        rule_family.is_some_and(|family| self.declares_for_path(family, path, pkg))
                    });
                if outcome == ActivationMatch::Inactive {
                    continue;
                }
                let mut cloned = rule.clone();
                cloned.pack = manifest.name.clone();
                if outcome == ActivationMatch::Active {
                    context
                        .workspace_activated_rules
                        .entry(cloned.pack.clone())
                        .or_default()
                        .insert(cloned.id.to_string());
                }
                context.syntax_rules.push(cloned);
            }

            for rule in &manifest.semantic_rules {
                let family = LanguageFamily::of_language(rule.language());
                let scope = family
                    .and_then(|family| self.nearest_manifest_scope_for_path(family, path))
                    .unwrap_or(workspace);
                let declared_packages = family.and_then(|family| {
                    self.scoped_packages
                        .get(&family)
                        .and_then(|scopes| scopes.get(scope))
                });
                let active = matches!(
                    ActivationCondition::matches_workspace_slice(&rule.activation, |name| {
                        family.is_some_and(|family| {
                            declared_packages.is_some_and(|packages| {
                                packages.contains(&package_identity(family, name))
                            })
                        })
                    }),
                    ActivationMatch::Active
                );
                context
                    .semantic_rules
                    .push(crate::languages::semantic::EffectiveSemanticRule {
                        pack: manifest.name.clone(),
                        rule: rule.clone(),
                        scope: scope.to_owned(),
                        active,
                    });
            }
        }
        context.prepare_named_member_rules();
        if let Some(rule_ir) = self.rule_ir.get(workspace) {
            context.rule_ir = rule_ir.clone();
        }
        context
    }

    pub(super) fn prepare_language_contexts(&mut self) {
        let scopes: BTreeSet<String> = std::iter::once(String::new())
            .chain(self.workspaces.iter().cloned())
            .chain(
                self.framework_manifests
                    .keys()
                    .map(|(scope, _)| scope.clone()),
            )
            .chain(
                self.scoped_packages
                    .values()
                    .flat_map(|scopes| scopes.keys().cloned()),
            )
            .collect();
        self.language_contexts.clear();
        self.rule_ir.clear();
        for scope in scopes {
            let path = if scope.is_empty() {
                "__context_probe__".to_owned()
            } else {
                format!("{scope}/__context_probe__")
            };
            let key = self.language_context_key(&path);
            if self.language_contexts.contains_key(&key) {
                continue;
            }
            let mut context = self.build_language_context(&path);
            let rule_ir = self.rule_ir.entry(key.0.clone()).or_default();
            context.rule_ir = rule_ir.clone();
            self.language_contexts.insert(key, Arc::new(context));
        }
    }

    /// Selects one surviving finite hierarchy identity, optionally within its originating pack.
    pub(crate) fn class_hierarchy_authority_for_path(
        &self,
        path: &str,
        base: &str,
        pack: Option<&str>,
    ) -> Option<(
        &str,
        &crate::languages::manifests::ClassHierarchyReceiverRule,
    )> {
        let mut candidates = self.hierarchy_rows_for_path(path).filter(|(name, rule)| {
            pack.is_none_or(|pack| pack == *name)
                && rule.bases.iter().any(|candidate| candidate == base)
        });
        let first = candidates.next()?;
        candidates.next().is_none().then_some(first)
    }

    /// Distinct explicit return targets retain their originating effective pack identity.
    pub(crate) fn hierarchy_return_targets_for_path(&self, path: &str) -> BTreeSet<(&str, &str)> {
        self.hierarchy_rows_for_path(path)
            .flat_map(|(pack, row)| {
                row.returns.values().filter_map(move |policy| match policy {
                    crate::languages::manifests::ReturnPolicy::Receiver { base } => {
                        Some((pack, base.as_str()))
                    }
                    crate::languages::manifests::ReturnPolicy::SelfReceiver => None,
                })
            })
            .collect()
    }

    fn hierarchy_rows_for_path<'s, 'p>(
        &'s self,
        path: &'p str,
    ) -> impl Iterator<
        Item = (
            &'s str,
            &'s crate::languages::manifests::ClassHierarchyReceiverRule,
        ),
    > + 'p
    where
        's: 'p,
    {
        let (workspace, _) = workspace_path(path);
        let names = self.effective_manifest_names(workspace);
        names
            .into_iter()
            .filter_map(move |name| {
                self.effective_framework_manifest(path, name)
                    .map(|manifest| (name, manifest))
            })
            .flat_map(|(name, manifest)| {
                manifest
                    .class_hierarchy_receivers
                    .iter()
                    .map(move |rule| (name, rule))
            })
    }

    /// Returns a workspace-local manifest unconditionally, otherwise a bundled manifest.
    pub(crate) fn effective_framework_manifest(
        &self,
        path: &str,
        pack: &str,
    ) -> Option<&FrameworkManifest> {
        let workspace = workspace_path(path).0;
        self.framework_manifests
            .get(&(workspace.to_owned(), pack.to_owned()))
            .or_else(|| self.standard_framework_manifests.get(pack))
            .filter(|manifest| manifest.enabled)
    }
}
