use crate::languages::{self, LanguageFamily};
use crate::models::{Facts, Node, Reference};
use crate::semantic::types::model::{ValueExpr, ValueFlowFacts};
use crate::typed_facts::FlowState;
use hashbrown::{HashMap, HashSet};
use std::collections::BTreeSet;

pub(super) fn python_module_scope<'a, 'd>(
    path: &str,
    facts: &'a crate::models::Facts,
    dependencies: &'d languages::dependency_registry::DependencyRegistry,
) -> Option<(
    &'a Node,
    &'d str,
    std::sync::Arc<languages::context::LanguageContext>,
)> {
    let module = facts.nodes.iter().find(|node| {
        node.kind == crate::models::tags::NodeKind::Module
            && node.language == crate::models::tags::LanguageId::Python
    })?;
    let scope = dependencies.nearest_manifest_scope_for_path(LanguageFamily("python"), path)?;
    Some((module, scope, dependencies.language_context_for_path(path)))
}

fn template_library_name<'a>(path: &'a str, directory: &str) -> Option<&'a str> {
    let stem = path.strip_suffix(".py")?;
    stem.rmatch_indices('/')
        .find_map(|(index, _)| {
            stem[..index]
                .strip_suffix(directory)
                .filter(|prefix| prefix.ends_with('/'))
                .map(|_| &stem[index + 1..])
        })
        .or_else(|| {
            stem.strip_prefix(directory)
                .and_then(|rest| rest.strip_prefix('/'))
        })
}

pub(crate) fn required_full_facts(
    facts: &dyn crate::FactsLookup,
    catalog: &[(&str, &str)],
    dependencies: &languages::dependency_registry::DependencyRegistry,
) -> BTreeSet<String> {
    let mut required = BTreeSet::new();
    let mut python_catalog_by_scope: Option<HashMap<(&str, &str), Vec<&str>>> = None;
    for (owner, facts) in facts.iter_facts() {
        let mut loads = facts
            .references
            .iter()
            .filter(|reference| reference.kind == "template_loads")
            .peekable();
        if loads.peek().is_none() {
            continue;
        }
        let Some(scope) =
            dependencies.nearest_manifest_scope_for_path(LanguageFamily("python"), owner)
        else {
            continue;
        };
        let workspace = languages::workspace_path(owner).0;
        let python_by_scope = python_catalog_by_scope
            .get_or_insert_with(|| index_python_catalog_by_scope(catalog, dependencies));
        let Some(scoped_paths) = python_by_scope.get(&(workspace, scope)) else {
            continue;
        };
        let loaded_names: HashSet<&str> = loads.map(|load| load.expression.as_str()).collect();
        let rules = dependencies.language_context_for_path(owner);
        for rule in &rules.syntax_rules {
            let languages::manifests::syntax::SyntaxOperation::TemplateLibrary {
                directory, ..
            } = &rule.operation
            else {
                continue;
            };
            for &path in scoped_paths {
                if template_library_name(path, directory)
                    .is_some_and(|name| loaded_names.contains(name))
                {
                    required.insert(path.to_owned());
                }
            }
        }
    }
    required
}

fn index_python_catalog_by_scope<'a>(
    catalog: &[(&'a str, &str)],
    dependencies: &'a languages::dependency_registry::DependencyRegistry,
) -> HashMap<(&'a str, &'a str), Vec<&'a str>> {
    let mut by_scope: HashMap<(&'a str, &'a str), Vec<&'a str>> = HashMap::new();
    for &(path, language) in catalog {
        if language != "python" {
            continue;
        }
        if let Some(path_scope) =
            dependencies.nearest_manifest_scope_for_path(LanguageFamily("python"), path)
        {
            by_scope
                .entry((languages::workspace_path(path).0, path_scope))
                .or_default()
                .push(path);
        }
    }
    by_scope
}

struct Library<'a> {
    origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin,
    module: &'a Node,
    symbols: HashMap<String, HashMap<&'a str, Vec<&'a Node>>>,
}

pub(in crate::linker) enum Match<'a> {
    Missing,
    Ambiguous,
    Unique {
        module: &'a Node,
        symbol: &'a Node,
        origin: Option<crate::semantic::types::framework_facts::ExtractionRuleOrigin>,
    },
}

pub(super) fn node_value_flow<'a>(
    node: &'a Node,
    symbol_id: Option<crate::interner::SymbolId>,
    flows: Option<&HashMap<crate::interner::SymbolId, &'a FlowState>>,
) -> Option<std::borrow::Cow<'a, ValueFlowFacts>> {
    if let Some(FlowState::Valid { facts, .. }) =
        symbol_id.and_then(|id| flows.and_then(|flows| flows.get(&id).copied()))
    {
        return Some(std::borrow::Cow::Borrowed(facts.as_ref()));
    }
    // allow-discard: corrupt/absent value flow yields None
    ValueFlowFacts::deserialize_for_scope(
        node.detail_entry(crate::models::details::NodeDetailKey::VALUE_FLOW),
        false,
    )
    .ok()
    .map(std::borrow::Cow::Owned)
}

pub(in crate::linker) struct TemplateRegistry<'a> {
    by_scope: HashMap<String, HashMap<&'a str, Vec<Library<'a>>>>,
}

impl<'a> TemplateRegistry<'a> {
    pub(in crate::linker) fn build(
        all: &'a dyn crate::FactsLookup,
        flows: Option<&HashMap<crate::interner::SymbolId, &'a FlowState>>,
        interner: &crate::interner::LinkerInterner<'_>,
        dependencies: &languages::dependency_registry::DependencyRegistry,
    ) -> Self {
        let mut by_scope: HashMap<String, HashMap<&'a str, Vec<Library<'a>>>> = HashMap::new();
        for (path, facts) in all.iter_facts() {
            let Some((module, scope, rules)) = python_module_scope(path, facts, dependencies)
            else {
                continue;
            };
            let mut cached_flow = None;
            let mut cached_functions: Option<Vec<&'a Node>> = None;
            for rule in &rules.syntax_rules {
                let languages::manifests::syntax::SyntaxOperation::TemplateLibrary {
                    directory,
                    module: provider_module,
                    constructor,
                    members,
                    name_keyword,
                } = &rule.operation
                else {
                    continue;
                };
                let Some(library_name) = template_library_name(path, directory).filter(|name| {
                    !name.contains('/') && languages::markup::html::valid_template_name(name)
                }) else {
                    continue;
                };
                let Some(flow) = cached_flow
                    .get_or_insert_with(|| {
                        node_value_flow(module, interner.lookup_symbol(&module.id), flows)
                    })
                    .as_ref()
                else {
                    continue;
                };
                let functions = cached_functions.get_or_insert_with(|| {
                    facts
                        .nodes
                        .iter()
                        .filter(|node| {
                            node.kind == crate::models::tags::NodeKind::Function
                                && node.qualname.rsplit_once('.').is_some_and(|(owner, name)| {
                                    owner == module.qualname && name == node.name
                                })
                                && node
                                    .detail_entry(crate::models::details::NodeDetailKey::DECORATORS)
                                    .is_array()
                        })
                        .collect()
                });
                let mut symbols: HashMap<String, HashMap<&'a str, Vec<&Node>>> = HashMap::new();
                for &function in functions.iter() {
                    let Some(decorators) = function
                        .detail_entry(crate::models::details::NodeDetailKey::DECORATORS)
                        .as_array()
                    else {
                        continue;
                    };
                    for decorator in decorators.iter().filter_map(|value| value.as_str()) {
                        let Some((receiver, kind, name)) =
                            registration(decorator, &function.name, members, name_keyword)
                        else {
                            continue;
                        };
                        if verified_library_instance(
                            facts,
                            module,
                            flow,
                            receiver,
                            function.line,
                            provider_module,
                            constructor,
                        ) {
                            symbols
                                .entry(kind.to_owned())
                                .or_default()
                                .entry(name)
                                .or_default()
                                .push(function);
                        }
                    }
                }
                by_scope
                    .entry(scope.to_owned())
                    .or_default()
                    .entry(library_name)
                    .or_default()
                    .push(Library {
                        module,
                        symbols,
                        origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin {
                            pack: rule.pack.clone(),
                            rule: rule.id.to_string(),
                        },
                    });
            }
        }
        Self { by_scope }
    }

    pub(in crate::linker) fn library(
        &self,
        owner: &str,
        name: &str,
        dependencies: &languages::dependency_registry::DependencyRegistry,
    ) -> Match<'a> {
        let Some(libraries) = self.libraries(owner, name, dependencies) else {
            return Match::Missing;
        };
        if libraries.len() != 1 {
            return Match::Ambiguous;
        }
        Match::Unique {
            module: libraries[0].module,
            symbol: libraries[0].module,
            origin: Some(libraries[0].origin.clone()),
        }
    }

    pub(in crate::linker) fn symbol(
        &self,
        owner: &str,
        loads: &[&Reference],
        reference: &Reference,
        kind: &str,
        name: &str,
        dependencies: &languages::dependency_registry::DependencyRegistry,
    ) -> Match<'a> {
        let mut selected = None;
        for load in loads.iter().copied().filter(|load| {
            load.line < reference.line
                && load
                    .alias
                    .as_deref()
                    .is_none_or(|selected| selected == name)
        }) {
            let Some(libraries) = self.libraries(owner, &load.expression, dependencies) else {
                continue;
            };
            if libraries.len() != 1 {
                return Match::Ambiguous;
            }
            let library = &libraries[0];
            let Some(providers) = library
                .symbols
                .get(kind)
                .and_then(|symbols| symbols.get(name))
            else {
                continue;
            };
            if providers.len() != 1 {
                return Match::Ambiguous;
            }
            let provider = providers[0];
            if selected
                .is_some_and(|(existing, _): (&Node, &Library<'_>)| existing.id != provider.id)
            {
                return Match::Ambiguous;
            }
            selected = Some((provider, library));
        }
        match selected {
            Some((symbol, library)) => Match::Unique {
                module: library.module,
                symbol,
                origin: Some(library.origin.clone()),
            },
            None => Match::Missing,
        }
    }

    fn libraries(
        &self,
        owner: &str,
        name: &str,
        dependencies: &languages::dependency_registry::DependencyRegistry,
    ) -> Option<&[Library<'a>]> {
        let scope =
            dependencies.nearest_manifest_scope_for_path(LanguageFamily("python"), owner)?;
        self.by_scope.get(scope)?.get(name).map(Vec::as_slice)
    }
}

fn registration<'a, 'm>(
    decorator: &'a str,
    default_name: &'a str,
    members: &'m std::collections::BTreeMap<String, String>,
    name_keyword: &str,
) -> Option<(&'a str, &'m str, &'a str)> {
    let declaration = decorator.trim().strip_prefix('@')?;
    let (callee, arguments) = if let Some((callee, arguments)) = declaration.split_once('(') {
        (callee.trim(), Some(arguments.strip_suffix(')')?.trim()))
    } else {
        (declaration.trim(), None)
    };
    let (receiver, method) = callee.rsplit_once('.')?;
    if !languages::markup::html::valid_template_name(receiver) {
        return None;
    }
    let kind = members.get(method)?.as_str();
    let name = match arguments {
        None | Some("") => default_name,
        Some(arguments) => {
            let (key, literal) = arguments.split_once('=')?;
            if key.trim() != name_keyword {
                return None;
            }
            let literal = literal.trim();
            let quote = literal.chars().next()?;
            if !matches!(quote, '\'' | '"') || !literal.ends_with(quote) || literal.len() < 2 {
                return None;
            }
            &literal[1..literal.len() - 1]
        }
    };
    languages::markup::html::valid_template_name(name).then_some((receiver, kind, name))
}

fn verified_library_instance(
    facts: &Facts,
    module: &Node,
    flow: &ValueFlowFacts,
    receiver: &str,
    function_line: usize,
    provider_module: &str,
    constructor: &str,
) -> bool {
    let Some(latest) = flow
        .bindings
        .iter()
        .filter(|binding| binding.name == receiver && binding.position.line < function_line)
        .max_by_key(|binding| binding.position)
    else {
        return false;
    };
    if latest.conditional {
        return false;
    }
    let ValueExpr::Call { callee, .. } = &latest.value else {
        return false;
    };
    let (alias, expected_symbol, expected_module) = match callee.rsplit_once('.') {
        Some((alias, member))
            if member == constructor && languages::markup::html::valid_template_name(alias) =>
        {
            let Some((parent_module, module_export)) = provider_module.rsplit_once('.') else {
                return false;
            };
            (alias, module_export, parent_module)
        }
        None if callee == constructor => (constructor, constructor, provider_module),
        _ => return false,
    };
    let mut imports = facts.references.iter().filter(|reference| {
        reference.kind == "imports"
            && reference.source == module.id
            && reference.alias.as_deref() == Some(alias)
            && reference.line < latest.position.line
    });
    let Some(import) = imports.next() else {
        return false;
    };
    if imports.next().is_some()
        || import.expression != expected_symbol
        || import.module.as_deref() != Some(expected_module)
    {
        return false;
    }
    !flow.bindings.iter().any(|binding| {
        binding.name == alias
            && binding.position.line > import.line
            && binding.position.line < latest.position.line
    })
}

pub(super) fn match_template_symbol<'a>(
    expression: &str,
    template_rules: &[&'a languages::manifests::syntax::SyntaxRule],
    mut match_library: impl FnMut(&str, &str) -> bool,
) -> Option<&'a languages::manifests::syntax::SyntaxRule> {
    let tag_name = expression.strip_prefix("template.tag.");
    let filter_name = expression.strip_prefix("template.filter.");
    for rule in template_rules {
        let languages::manifests::syntax::SyntaxOperation::TemplateSymbols {
            tags,
            filters,
            library_routes,
            ..
        } = &rule.operation
        else {
            continue;
        };
        if let Some((tag, library)) = tag_name.and_then(|tag| {
            library_routes
                .get(tag)
                .map(|library| (tag, library.as_str()))
        }) {
            if match_library(tag, library) {
                return Some(rule);
            }
        }
        if tag_name.is_some_and(|name| tags.iter().any(|tag| tag == name))
            || filter_name.is_some_and(|name| filters.iter().any(|filter| filter == name))
        {
            return Some(rule);
        }
    }
    if let Some(filter) = filter_name {
        if let Some(rule) = template_rules.iter().copied().find(|rule| {
            matches!(
                rule.operation,
                languages::manifests::syntax::SyntaxOperation::TemplateSymbols { .. }
            ) && languages::profile::vocabularies::has_member(
                languages::profile::vocabularies::MemberVocab::TemplateFilter,
                rule.pack.as_str(),
                filter,
            )
        }) {
            return Some(rule);
        }
    }
    None
}

pub(crate) fn builtin_evidence(
    expression: &str,
    template_rules: &[&languages::manifests::syntax::SyntaxRule],
) -> String {
    if let Some(rule) = match_template_symbol(expression, template_rules, |_, _| true) {
        let label = rule.display.builtin.as_deref();
        return format!(
            "{}{}",
            label.unwrap_or("builtin:configured_template"),
            rule.provenance()
        );
    }
    "builtin:shared_template".to_owned()
}
