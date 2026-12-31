use super::templates::{node_value_flow, python_module_scope};
use crate::languages::{self, LanguageFamily};
use crate::linker::semantic_context;
use crate::models::Node;
use crate::semantic::typed_facts::FlowState;
use crate::semantic::types::framework_facts::TemplateContextFact;
use hashbrown::{HashMap, HashSet};

pub(in crate::linker) struct RenderProvider<'a> {
    pub(in crate::linker) source: &'a Node,
    pub(in crate::linker) context: TemplateContextFact,
}

pub(in crate::linker) struct RenderContextRegistry<'a> {
    providers: Vec<RenderProvider<'a>>,
    by_template: HashMap<&'a str, Vec<usize>>,
    by_provider: HashMap<&'a str, Vec<(usize, &'a Node)>>,
}

impl<'a> RenderContextRegistry<'a> {
    fn collect_template_includes(
        all: &'a dyn crate::FactsLookup,
        modules: &HashMap<&'a str, &'a Node>,
        dependencies: &languages::dependency_registry::DependencyRegistry,
    ) -> HashMap<&'a str, Vec<&'a str>> {
        let mut includes: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
        for (path, source) in all.iter_facts() {
            if !modules.contains_key(path) {
                continue;
            }
            let mut include_refs = source
                .references
                .iter()
                .filter(|reference| reference.kind == "includes")
                .peekable();
            if include_refs.peek().is_none() {
                continue;
            }
            let context = dependencies.language_context_for_path(path);
            for reference in include_refs {
                if let Some(target) = languages::markup::html::local_template_target(
                    path,
                    &reference.expression,
                    &context,
                ) {
                    if let Some((&target_path, _)) = modules.get_key_value(target.as_str()) {
                        includes.entry(path).or_default().push(target_path);
                    }
                }
            }
        }
        includes
    }

    fn record_transitive_render_targets(
        (path, target_path, index, workspace, scope): (&'a str, &'a str, usize, &str, &str),
        modules: &HashMap<&'a str, &'a Node>,
        includes: &HashMap<&'a str, Vec<&'a str>>,
        dependencies: &languages::dependency_registry::DependencyRegistry,
        by_template: &mut HashMap<&'a str, Vec<usize>>,
        by_provider: &mut HashMap<&'a str, Vec<(usize, &'a Node)>>,
    ) {
        let mut visited = HashSet::new();
        let mut frontier = vec![(target_path, 0usize)];
        while let Some((current, depth)) = frontier.pop() {
            if !visited.insert(current) || depth > 16 {
                continue;
            }
            if languages::workspace_path(current).0 != workspace
                || dependencies.nearest_manifest_scope_for_path(LanguageFamily("python"), current)
                    != Some(scope)
            {
                continue;
            }
            let Some(module) = modules.get(current).copied() else {
                continue;
            };
            by_template.entry(current).or_default().push(index);
            by_provider.entry(path).or_default().push((index, module));
            if let Some(children) = includes.get(current) {
                frontier.extend(children.iter().map(|&child| (child, depth + 1)));
            }
        }
    }

    pub(in crate::linker) fn build(
        all: &'a dyn crate::FactsLookup,
        flows: Option<&HashMap<crate::models::interner::SymbolId, &'a FlowState>>,
        semantic_context: &semantic_context::Context<'a>,
        dependencies: &languages::dependency_registry::DependencyRegistry,
    ) -> Self {
        let modules: HashMap<&'a str, &'a Node> = all
            .iter_facts()
            .filter_map(|(path, source)| {
                source
                    .nodes
                    .iter()
                    .find(|node| {
                        node.kind == crate::models::tags::NodeKind::Module
                            && node.language == crate::models::tags::LanguageId::Html
                    })
                    .map(|node| (path, node))
            })
            .collect();
        let includes = Self::collect_template_includes(all, &modules, dependencies);
        let mut providers = Vec::new();
        let mut by_template: HashMap<&'a str, Vec<usize>> = HashMap::new();
        let mut by_provider: HashMap<&'a str, Vec<(usize, &'a Node)>> = HashMap::new();
        for (path, source) in all.iter_facts() {
            let Some((import_owner, scope, rules)) =
                python_module_scope(path, source, dependencies)
            else {
                continue;
            };
            let workspace = languages::workspace_path(path).0;
            for node in source.nodes.iter().filter(|node| {
                node.language == crate::models::tags::LanguageId::Python
                    && matches!(node.kind.as_str(), "module" | "function" | "method")
            }) {
                let Some(flow) =
                    node_value_flow(node, semantic_context.lookup_symbol(&node.id), flows)
                else {
                    continue;
                };
                for context in flow.template_contexts() {
                    let Some(origin) = &context.origin else {
                        continue;
                    };
                    let Some((render_module, render_symbol)) =
                        Self::match_render_context_rule(&rules, origin, path, dependencies)
                    else {
                        continue;
                    };
                    if !semantic_context.exact_external_import(
                        import_owner,
                        &context.import_alias,
                        render_module,
                        render_symbol,
                        context.position,
                    ) {
                        continue;
                    }
                    let Some(target) = context.target_path.as_deref() else {
                        continue;
                    };
                    if languages::workspace_path(target).0 != workspace
                        || dependencies
                            .nearest_manifest_scope_for_path(LanguageFamily("python"), target)
                            != Some(scope)
                    {
                        continue;
                    }
                    let Some((&target_path, _)) = modules.get_key_value(target) else {
                        continue;
                    };
                    let index = providers.len();
                    providers.push(RenderProvider {
                        source: node,
                        context: context.clone(),
                    });
                    Self::record_transitive_render_targets(
                        (path, target_path, index, workspace, scope),
                        &modules,
                        &includes,
                        dependencies,
                        &mut by_template,
                        &mut by_provider,
                    );
                }
            }
        }
        Self {
            providers,
            by_template,
            by_provider,
        }
    }

    fn match_render_context_rule<'r>(
        rules: &'r languages::LanguageContext,
        origin: &crate::semantic::types::framework_facts::ExtractionRuleOrigin,
        path: &str,
        dependencies: &languages::dependency_registry::DependencyRegistry,
    ) -> Option<(&'r str, &'r str)> {
        rules.syntax_rules.iter().find_map(|rule| {
            if rule.pack != origin.pack || rule.id.as_str() != origin.rule {
                return None;
            }
            let languages::manifests::syntax::SyntaxOperation::RenderContext {
                module,
                export,
                package,
                ..
            } = &rule.operation
            else {
                return None;
            };
            rule.activation_family()
                .is_some_and(|family| dependencies.declares_for_path(family, path, package))
                .then_some((module.as_str(), export.as_str()))
        })
    }

    pub(in crate::linker) fn providers(
        &self,
        path: &str,
    ) -> impl Iterator<Item = &RenderProvider<'a>> {
        self.by_template
            .get(path)
            .into_iter()
            .flatten()
            .map(|index| &self.providers[*index])
    }

    pub(in crate::linker) fn targets(
        &self,
        path: &str,
    ) -> impl Iterator<Item = (&RenderProvider<'a>, &'a Node)> {
        self.by_provider
            .get(path)
            .into_iter()
            .flatten()
            .map(|(index, module)| (&self.providers[*index], *module))
    }
}
