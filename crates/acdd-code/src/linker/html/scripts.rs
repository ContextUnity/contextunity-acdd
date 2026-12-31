use crate::languages::{self, ImportPath, LanguageFamily};
use crate::linker::typescript::resolution::member_rewritten;
use crate::models::{Node, ReceiverHint, Reference};
use hashbrown::{HashMap, HashSet};

pub(crate) fn reference_profile<'a>(
    profile: Option<&'a dyn languages::LanguageProfile>,
    reference: &Reference,
    by_id: &HashMap<crate::models::interner::SymbolId, &Node>,
    interner: &crate::models::interner::LinkerInterner<'_>,
) -> Option<&'a dyn languages::LanguageProfile> {
    if profile.is_some_and(|profile| profile.id() == "html")
        && interner
            .lookup_node(by_id, reference.source.as_str())
            .is_some_and(|owner| owner.language == crate::models::tags::LanguageId::Javascript)
    {
        languages::by_id("javascript")
    } else {
        profile
    }
}

/// Whether files of `language` can link others into a shared global scope.
pub(crate) fn shares_globals(language: &str) -> bool {
    languages::by_id(language).is_some_and(|profile| {
        profile
            .flags()
            .has(languages::profile::language_profile::ProfileFlags::TEMPLATE_LANGUAGE)
            || profile.family() == LanguageFamily("css")
    })
}

/// Classic `<script src>` targets of a page, or `@import` targets of a stylesheet, as the workspace
/// paths they name.
pub(crate) fn linked_files(
    owner: &str,
    language: &str,
    typed: &crate::semantic::typed_facts::TypedFacts,
) -> Vec<String> {
    if !shares_globals(language) {
        return Vec::new();
    }
    let stylesheet =
        languages::by_id(language).is_some_and(|p| p.family() == LanguageFamily("css"));
    let root = &owner[..owner.len() - languages::workspace_path(owner).1.len()];
    let directory = owner
        .rsplit_once('/')
        .map_or("", |(directory, _)| directory);
    typed
        .facts
        .references
        .iter()
        .filter(|reference| {
            reference.kind == "imports"
                && (stylesheet
                    || matches!(
                        reference.receiver_hint,
                        Some(ReceiverHint::HtmlClassicScriptSource)
                    ))
        })
        .filter_map(|reference| {
            let module = reference.module.as_deref().unwrap_or(&reference.expression);
            match module.strip_prefix('/') {
                Some(rooted) => Some(format!("{root}{rooted}")),
                None => acdd_core::path_policy::resolve_relative_path(directory, module),
            }
        })
        .collect()
}

/// Custom properties declared on `:root` anywhere in a stylesheet's `@import` bundle are visible to
/// every sheet of that bundle, including the declaring one.
fn share_imported_custom_properties<'a>(
    all: &'a dyn crate::FactsLookup,
    normalized_imports: &HashMap<(&str, &str), Option<ImportPath>>,
    modules_by_namespace: &HashMap<LanguageFamily, HashMap<String, Vec<&'a Node>>>,
    globals: &mut HashMap<&'a str, HashMap<&'a str, Vec<&'a Node>>>,
) {
    let Some(sheets) = modules_by_namespace.get(&LanguageFamily("css")) else {
        return;
    };
    let imports = stylesheet_imports(all, normalized_imports, sheets);
    for root in sheets.values().flatten().map(|sheet| sheet.path.as_str()) {
        let mut bundle = vec![root];
        let mut next = 0;
        while let Some(&sheet) = bundle.get(next) {
            for &target in imports.get(sheet).into_iter().flatten() {
                if !bundle.contains(&target) {
                    bundle.push(target);
                }
            }
            next += 1;
        }
        let sheets: Vec<_> = bundle
            .iter()
            .filter_map(|sheet| all.get_entry(sheet))
            .collect();
        let tokens: Vec<&'a Node> = sheets
            .iter()
            .flat_map(|(_, facts)| facts.nodes.iter())
            .filter(|node| {
                node.kind == crate::models::tags::NodeKind::Field
                    && node.name.starts_with("--")
                    && node.qualname.ends_with(&format!(".:root.{}", node.name))
            })
            .collect();
        for (sheet, _) in sheets {
            let names = globals.entry(sheet).or_default();
            for token in &tokens {
                names.entry(&token.name).or_default().push(token);
            }
        }
    }
}

/// Names a classic script adds to its page's global scope: its top-level functions, and the
/// function members of its top-level object literals as `object.member`.
fn global_declarations<'a>(
    facts: &'a crate::models::Facts,
    scope: &'a Node,
) -> Vec<(&'a str, &'a Node)> {
    use crate::models::{details::NodeDetailKey, tags::NodeKind};
    let local = |node: &'a Node| {
        let rest = node.qualname.strip_prefix(scope.qualname.as_str())?;
        rest.strip_prefix('.')
    };
    // A spread can replace any member, so such a literal proves none of them.
    let objects: HashSet<&str> = facts
        .nodes
        .iter()
        .filter(|node| {
            node.kind == NodeKind::Object
                && !node
                    .detail_entry(NodeDetailKey::SIGNATURE)
                    .as_str()
                    .is_some_and(|signature| signature.contains("..."))
        })
        .filter_map(local)
        .collect();
    facts
        .nodes
        .iter()
        .filter(|node| matches!(node.kind, NodeKind::Function | NodeKind::Method))
        .filter_map(|node| {
            let name = local(node)?;
            let shared = match name.split_once('.') {
                None => {
                    node.kind == NodeKind::Function && !scope.rebinding_names().any(|n| n == name)
                }
                Some((object, member)) => {
                    objects.contains(object)
                        && !member.contains('.')
                        && !member_rewritten(scope, object, member)
                }
            };
            shared.then_some((name, node))
        })
        .collect()
}

/// A page's classic scripts see each other's globals unless they declare the name themselves.
fn share_page_globals<'a>(
    shared: &[(&'a str, &'a Node)],
    scripts: Vec<(&'a str, &'a crate::models::Facts)>,
    globals: &mut HashMap<&'a str, HashMap<&'a str, Vec<&'a Node>>>,
) {
    for (script, facts) in scripts {
        let own: HashSet<&str> = facts
            .nodes
            .iter()
            .filter(|node| {
                matches!(
                    node.kind,
                    crate::models::tags::NodeKind::Function | crate::models::tags::NodeKind::Object
                )
            })
            .map(|node| node.name.as_str())
            .collect();
        for &(name, node) in shared {
            if !own.contains(name.split('.').next().unwrap_or(name)) {
                let names = globals.entry(script).or_default();
                names.entry(name).or_default().push(node);
            }
        }
    }
}

fn stylesheet_imports<'a>(
    all: &'a dyn crate::FactsLookup,
    normalized_imports: &HashMap<(&str, &str), Option<ImportPath>>,
    sheets: &HashMap<String, Vec<&'a Node>>,
) -> HashMap<&'a str, Vec<&'a str>> {
    let mut imports: HashMap<&str, Vec<&'a str>> = HashMap::new();
    for path in sheets.values().flatten().map(|sheet| sheet.path.as_str()) {
        let Some(facts) = all.get_facts(path) else {
            continue;
        };
        for reference in facts.references.iter().filter(|r| r.kind == "imports") {
            let module = reference.module.as_deref().unwrap_or(&reference.expression);
            let target = normalized_imports
                .get(&(path, module))
                .and_then(Option::as_ref)
                .and_then(|import| sheets.get(&import.namespace));
            if let Some([target]) = target.map(Vec::as_slice) {
                imports.entry(path).or_default().push(target.path.as_str());
            }
        }
    }
    imports
}

pub(in crate::linker) struct Provider<'a> {
    pub(in crate::linker) node: &'a Node,
    pub(in crate::linker) line: usize,
    pub(in crate::linker) column: usize,
}

struct Include<'a> {
    parent: &'a str,
    line: usize,
}

pub(in crate::linker) struct ScriptRegistry<'a> {
    by_owner: HashMap<&'a str, HashMap<&'a str, Vec<Provider<'a>>>>,
    incoming: HashMap<&'a str, Vec<Include<'a>>>,
    /// File path -> declarations shared with it by a page's classic scripts or a stylesheet bundle.
    globals: HashMap<&'a str, HashMap<&'a str, Vec<&'a Node>>>,
    /// Page -> names its own inline classic scripts declare; those bind lexically.
    inline: HashMap<&'a str, HashSet<&'a str>>,
}

impl<'a> ScriptRegistry<'a> {
    pub(in crate::linker) fn build(
        all: &'a dyn crate::FactsLookup,
        normalized_imports: &HashMap<(&str, &str), Option<ImportPath>>,
        modules_by_namespace: &HashMap<LanguageFamily, HashMap<String, Vec<&'a Node>>>,
        dependencies: &languages::dependency_registry::DependencyRegistry,
    ) -> Self {
        let mut by_owner: HashMap<&str, HashMap<&str, Vec<Provider<'a>>>> = HashMap::new();
        let mut incoming: HashMap<&str, Vec<Include<'a>>> = HashMap::new();
        let mut globals: HashMap<&str, HashMap<&str, Vec<&'a Node>>> = HashMap::new();
        let mut inline: HashMap<&str, HashSet<&str>> = HashMap::new();
        for (path, facts) in all.iter_facts() {
            if !Self::is_html_module(facts) {
                continue;
            }
            let workspace = languages::workspace_path(path).0;
            let scope =
                dependencies.nearest_manifest_scope_for_path(LanguageFamily("javascript"), path);
            let context = dependencies.language_context_for_path(path);
            for reference in facts
                .references
                .iter()
                .filter(|reference| reference.kind == "includes")
            {
                let Some(target) = languages::markup::html::local_template_target(
                    path,
                    &reference.expression,
                    &context,
                ) else {
                    continue;
                };
                let Some((target_path, target_facts)) = all.get_entry(&target) else {
                    continue;
                };
                if !Self::is_html_module(target_facts)
                    || languages::workspace_path(target_path).0 != workspace
                    || dependencies
                        .nearest_manifest_scope_for_path(LanguageFamily("javascript"), target_path)
                        != scope
                {
                    continue;
                }
                incoming.entry(target_path).or_default().push(Include {
                    parent: path,
                    line: reference.line,
                });
            }
            let classic = facts.nodes.iter().find(|node| {
                *node.detail_entry(crate::models::details::NodeDetailKey::CLASSIC_GLOBAL) == true
            });
            let mut shared =
                classic.map_or_else(Vec::new, |scope| global_declarations(facts, scope));
            inline.insert(path, shared.iter().map(|&(name, _)| name).collect());
            let mut scripts = Vec::new();
            for reference in facts.references.iter().filter(|reference| {
                reference.kind == "imports"
                    && matches!(
                        reference.receiver_hint.as_ref(),
                        Some(ReceiverHint::HtmlClassicScriptSource)
                    )
            }) {
                let module = reference.module.as_deref().unwrap_or(&reference.expression);
                let Some(normalized) = normalized_imports
                    .get(&(path, module))
                    .and_then(Option::as_ref)
                    .filter(|import| import.relative)
                else {
                    continue;
                };
                let Some(candidates) = modules_by_namespace
                    .get(&LanguageFamily("javascript"))
                    .and_then(|namespaces| namespaces.get(&normalized.namespace))
                else {
                    continue;
                };
                let mut matching = candidates.iter().copied().filter(|candidate| {
                    candidate.language == crate::models::tags::LanguageId::Javascript
                        && languages::workspace_path(&candidate.path).0 == workspace
                        && dependencies.nearest_manifest_scope_for_path(
                            LanguageFamily("javascript"),
                            &candidate.path,
                        ) == scope
                });
                let (Some(provider), None) = (matching.next(), matching.next()) else {
                    continue;
                };
                let Some(provider_facts) = all.get_facts(&provider.path) else {
                    continue;
                };
                scripts.push((provider.path.as_str(), provider_facts));
                for (name, node) in global_declarations(provider_facts, provider) {
                    shared.push((name, node));
                    by_owner
                        .entry(path)
                        .or_default()
                        .entry(name)
                        .or_default()
                        .push(Provider {
                            node,
                            line: reference.line,
                            column: reference.column,
                        });
                }
            }
            share_page_globals(&shared, scripts, &mut globals);
        }
        for parents in incoming.values_mut() {
            parents
                .sort_by(|left, right| (left.parent, left.line).cmp(&(right.parent, right.line)));
        }
        share_imported_custom_properties(
            all,
            normalized_imports,
            modules_by_namespace,
            &mut globals,
        );
        Self {
            by_owner,
            incoming,
            globals,
            inline,
        }
    }

    fn is_html_module(facts: &crate::models::Facts) -> bool {
        facts.nodes.iter().any(|node| {
            node.kind == crate::models::tags::NodeKind::Module
                && node.language == crate::models::tags::LanguageId::Html
        })
    }

    /// Declarations shared with `path` through a page or stylesheet-bundle global scope.
    pub(in crate::linker) fn globals(&self, path: &str, name: &str) -> Vec<&'a Node> {
        let found = self.globals.get(path).and_then(|names| names.get(name));
        let mut found = found.cloned().unwrap_or_default();
        found.sort_by(|left, right| left.id.cmp(&right.id));
        found.dedup_by(|left, right| left.id == right.id);
        found
    }

    pub(in crate::linker) fn declares_inline(&self, path: &str, name: &str) -> bool {
        self.inline
            .get(path)
            .is_some_and(|names| names.contains(name))
    }

    pub(in crate::linker) fn providers(
        &self,
        path: &str,
        name: &str,
        line: usize,
        column: usize,
    ) -> Vec<&'a Node> {
        let mut visiting = HashSet::new();
        let mut providers = self
            .collect(path, name, (line, column), &mut visiting)
            .unwrap_or_default();
        providers.sort_by(|left, right| left.id.cmp(&right.id));
        providers.dedup_by(|left, right| left.id == right.id);
        providers
    }

    fn collect<'b>(
        &'b self,
        path: &'b str,
        name: &str,
        position: (usize, usize),
        visiting: &mut HashSet<&'b str>,
    ) -> Option<Vec<&'a Node>>
    where
        'a: 'b,
    {
        if visiting.len() >= 16 || !visiting.insert(path) {
            return None;
        }
        let result = (|| {
            let mut providers: Vec<&Node> = self
                .by_owner
                .get(path)
                .and_then(|functions| functions.get(name))
                .into_iter()
                .flatten()
                .filter(|provider| (provider.line, provider.column) < position)
                .map(|provider| provider.node)
                .collect();
            if let Some(parents) = self.incoming.get(path) {
                for parent in parents {
                    let inherited =
                        self.collect(parent.parent, name, (parent.line, 0), visiting)?;
                    if inherited.is_empty() {
                        return None;
                    }
                    providers.extend(inherited);
                }
            }
            Some(providers)
        })();
        visiting.remove(path);
        result
    }
}
