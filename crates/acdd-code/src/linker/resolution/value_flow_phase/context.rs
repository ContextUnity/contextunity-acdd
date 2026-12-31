use super::super::context::{reference_scope, ExternalAliases, FileResolver, LinkerContext};
use super::super::input::ResolutionInput;
use crate::languages::{self, LanguageProfile};
use crate::linker::profile::ProfileLinker;
use crate::linker::{
    model::types::PackageExports,
    profile::traits::{LanguageLinker, GENERIC_LINKER},
};
use crate::models::{
    compact_graph::CompactGraph as Graph,
    tags::{EdgeKind, NodeKind},
    Facts, Node, Reference,
};
use crate::semantic::typed_facts::FlowState;
use hashbrown::{HashMap, HashSet};

pub(super) struct PhaseContext<'a, 'file, 'res> {
    pub(super) input: &'file ResolutionInput<'a>,
    pub(super) linker: &'file LinkerContext<'a>,
    pub(super) path: &'file str,
    pub(super) facts: &'a Facts,
    pub(super) references: &'file [Reference],
    pub(super) file_module: &'file str,
    pub(super) language_context: &'file languages::LanguageContext,
    pub(super) aliases: &'res HashMap<&'file str, HashMap<&'a str, Vec<&'a Node>>>,
    pub(super) external_aliases: &'res HashMap<&'file str, ExternalAliases<'a>>,
    pub(super) type_only_aliases: &'res HashMap<&'file str, HashSet<&'a str>>,
    reference_extension: Option<&'res dyn crate::linker::profile::traits::ReferenceExtension>,
    pub(super) profile: Option<&'a dyn LanguageProfile>,
    pub(super) language_linker: &'static dyn LanguageLinker,
    pub(super) value_queries: HashSet<(crate::models::interner::SymbolId, &'a str, usize, usize)>,
    pub(super) returned_object_field_writes: HashSet<(&'file str, &'file str)>,
    pub(super) lexical_this_calls: HashSet<(&'file str, usize, usize, &'file str)>,
    pub(super) component_module: Option<&'a Node>,
    pub(super) commonjs_module: Option<&'a Node>,
    pub(super) alias_import_positions:
        HashMap<(&'file str, &'file str), crate::semantic::types::primitives::SourcePosition>,
    pub(super) path_constructor_aliases: HashMap<(&'file str, &'file str), &'file Reference>,
    pub(super) dynamic_type_aliases: HashMap<&'file str, HashSet<&'file str>>,
    pub(super) ordinary_member_receivers: HashSet<&'file str>,
}

impl<'a, 'file, 'res> crate::linker::profile::traits::DynamicAliasResolver<'a>
    for PhaseContext<'a, 'file, 'res>
where
    'a: 'file,
    'file: 'res,
{
    fn alias_for(
        &self,
        name: &str,
        owner: Option<&Node>,
        definition_scope: bool,
    ) -> Option<&Vec<&'a Node>> {
        PhaseContext::alias_for(self, name, owner, definition_scope)
    }
    fn external_for(
        &self,
        name: &str,
        owner: Option<&Node>,
        definition_scope: bool,
    ) -> Option<&(String, usize)> {
        PhaseContext::external_for(self, name, owner, definition_scope)
    }
}

impl<'a, 'file, 'res> PhaseContext<'a, 'file, 'res>
where
    'a: 'file,
    'file: 'res,
{
    pub(super) fn reference_phase<'b>(
        &'b self,
        graph: &'b mut Graph,
        reference: &'b Reference,
        owner: Option<&'a Node>,
        profile: Option<&'a dyn LanguageProfile>,
    ) -> crate::linker::profile::traits::ReferencePhase<'a, 'b> {
        crate::linker::profile::traits::ReferencePhase {
            input: self.input,
            reference,
            profile,
            owner,
            path: self.path,
            file_module: self.file_module,
            ordinary_receivers: &self.ordinary_member_receivers,
            graph,
            extension: self.reference_extension,
        }
    }
    pub(super) fn from_resolver(
        resolver: &'res mut FileResolver<'a, 'file>,
    ) -> (Self, &'res mut Graph) {
        let input = resolver.input;
        let linker = resolver.linker;
        let path = resolver.path;
        let facts = resolver.facts;
        let references = resolver.references;
        let file_module = resolver.file_module;
        let language_context = resolver.language_context;
        let FileResolver {
            graph,
            aliases,
            external_aliases,
            type_only_aliases,
            reference_extension,
            ..
        } = resolver;
        let (aliases, external_aliases, type_only_aliases) =
            (&*aliases, &*external_aliases, &*type_only_aliases);
        let reference_extension = reference_extension.as_deref();
        let interner = input.interner;
        let flows = input.flows;
        let by_id = input.by_id;
        let profile = input.profiles.get(path).copied();
        let language_linker = profile.map_or(&GENERIC_LINKER as &dyn LanguageLinker, |profile| {
            profile.linker()
        });
        let value_queries = collect_value_queries(facts, flows, interner);
        let returned_object_field_writes = profile.map_or_else(HashSet::new, |profile| {
            language_linker.returned_object_field_writes(profile, references, by_id, interner)
        });
        let component_module = facts
            .nodes
            .iter()
            .find(|node| node.kind == NodeKind::Module);
        let commonjs_module = facts.nodes.iter().find(|node| {
            node.kind == NodeKind::Module
                && crate::languages::by_id(node.language.as_str())
                    .is_some_and(|profile| profile.linker().commonjs_module(node))
        });
        let mut alias_import_positions: HashMap<
            (&'file str, &'file str),
            crate::semantic::types::primitives::SourcePosition,
        > = HashMap::new();
        for reference in references
            .iter()
            .filter(|reference| reference.kind == EdgeKind::Imports.as_str())
        {
            if let Some(alias) = reference.alias.as_deref() {
                let scope = interner
                    .lookup_node(by_id, reference.source.as_str())
                    .map(|node| reference_scope(node, path))
                    .unwrap_or("");
                alias_import_positions
                    .entry((scope, alias))
                    .or_insert_with(|| reference.position());
            }
        }
        let path_constructor_aliases = profile.map_or_else(HashMap::new, |profile| {
            language_linker.path_constructor_aliases(
                profile,
                references,
                by_id,
                interner,
                file_module,
            )
        });
        let dynamic_type_aliases = profile.map_or_else(HashMap::new, |profile| {
            language_linker.dynamic_type_aliases(profile, references, by_id, interner, file_module)
        });
        let lexical_this_calls = language_linker.lexical_this_calls(
            facts,
            references,
            flows,
            interner,
            &language_context.syntax_rules,
        );
        let ordinary_member_receivers: HashSet<&'file str> = facts
            .nodes
            .iter()
            .filter(|node| node.kind == NodeKind::Enum)
            .map(|node| node.name.as_str())
            .chain(
                references
                    .iter()
                    .filter(|reference| reference.kind == EdgeKind::Imports.as_str())
                    .filter_map(|reference| reference.alias.as_deref()),
            )
            .collect();

        (
            Self {
                input,
                linker,
                path,
                facts,
                references,
                file_module,
                language_context,
                aliases,
                external_aliases,
                type_only_aliases,
                reference_extension,
                profile,
                language_linker,
                value_queries,
                returned_object_field_writes,
                lexical_this_calls,
                component_module,
                commonjs_module,
                alias_import_positions,
                path_constructor_aliases,
                dynamic_type_aliases,
                ordinary_member_receivers,
            },
            graph,
        )
    }

    pub(super) fn lookup(&self, name: &str) -> &[&'a Node] {
        self.input
            .by_qual
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub(super) fn reference_extension(
        &self,
    ) -> Option<&dyn crate::linker::profile::traits::ReferenceExtension> {
        self.reference_extension
    }

    pub(super) fn language_package_exports(&self) -> &'a PackageExports<'a> {
        self.input
            .package_exports
            .get(self.profile.map_or("", |profile| profile.id()))
            .expect("package export index exists for every linked language")
    }

    pub(super) fn reference_profile(
        &self,
        reference: &Reference,
    ) -> Option<&'a dyn LanguageProfile> {
        self.profile.map(|profile| {
            profile.linker().reference_profile(
                profile,
                reference,
                self.input.by_id,
                self.input.interner,
            )
        })
    }

    pub(super) fn object_ownership(
        &self,
        node: &Node,
    ) -> Option<&'a crate::semantic::types::framework_facts::ObjectOwnershipFact> {
        self.language_linker.object_ownership(
            node,
            self.input.flows,
            self.input.interner,
            &self.language_context.syntax_rules,
        )
    }

    pub(super) fn configured_component_macro(
        &self,
        name: &str,
        at: crate::semantic::types::primitives::SourcePosition,
        owner: &str,
    ) -> bool {
        let Some((rule, role)) = self.language_context.component_macro(name) else {
            return false;
        };
        let matches_facts = |owner: &Node| {
            self.input
                .flows
                .and_then(|flows| {
                    self.input
                        .interner
                        .lookup_symbol(owner.id.as_str())
                        .and_then(|id| flows.get(&id).copied())
                })
                .is_some_and(|state| match state {
                    FlowState::Valid { facts, .. } => facts.component_macros().any(|fact| {
                        fact.origin.pack == rule.pack
                            && fact.origin.rule == rule.id.as_str()
                            && fact.role == role
                            && fact.position <= at
                    }),
                    _ => false,
                })
        };
        self.input
            .interner
            .lookup_node(self.input.by_id, owner)
            .is_some_and(matches_facts)
            || self.component_module.is_some_and(matches_facts)
    }

    pub(super) fn builtin_in_scope(&self, expression: &str, reference: &Reference) -> bool {
        if self
            .input
            .semantic_context
            .autoimport(self.path, expression)
        {
            return true;
        }
        if self.configured_component_macro(expression, reference.position(), &reference.source) {
            return true;
        }
        let active_profile = self.reference_profile(reference);
        if let Some(is_builtin) = self
            .reference_extension()
            .and_then(|extension| extension.builtin_in_scope(expression, reference, active_profile))
        {
            return is_builtin;
        }
        active_profile.is_some_and(|profile| {
            profile.builtin(expression)
                || (profile.linker().builtin_type_members()
                    && expression
                        .split_once('.')
                        .is_some_and(|(receiver, member)| {
                            profile.builtin_type(receiver)
                                && self.input.semantic_context.lookup_builtin_member(
                                    self.path,
                                    profile.id(),
                                    receiver,
                                    member,
                                )
                        }))
                || profile.linker().builtin_property_chain(
                    expression,
                    profile,
                    self.path,
                    self.input.semantic_context,
                )
        })
    }

    fn walk_alias_scopes<T>(
        &self,
        owner: Option<&Node>,
        definition_scope: bool,
        skip_class_scope_on_definition: bool,
        mut probe: impl FnMut(&str) -> Option<T>,
    ) -> Option<T> {
        let mut scope = owner.map(|n| reference_scope(n, self.path)).unwrap_or("");
        if definition_scope {
            scope = scope.rsplit_once('.').map_or("", |(parent, _)| parent);
        }
        loop {
            let class_scope = !self.profile.is_some_and(|p| p.class_scope())
                && (!skip_class_scope_on_definition || !definition_scope)
                && owner.is_some_and(|n| {
                    matches!(
                        n.kind.as_str(),
                        k if k == NodeKind::Function.as_str() || k == NodeKind::Method.as_str()
                    )
                })
                && self.input.by_qual.get(scope).is_some_and(|nodes| {
                    nodes.iter().any(|n| {
                        n.path == *self.path
                            && matches!(
                                n.kind.as_str(),
                                k if k == NodeKind::Class.as_str() || k == NodeKind::Impl.as_str()
                            )
                    })
                });
            if !class_scope {
                if let Some(found) = probe(scope) {
                    return Some(found);
                }
            }
            if scope.is_empty() {
                return None;
            }
            scope = scope.rsplit_once('.').map_or("", |(parent, _)| parent);
        }
    }

    pub(super) fn alias_for(
        &self,
        name: &str,
        owner: Option<&Node>,
        definition_scope: bool,
    ) -> Option<&'res Vec<&'a Node>> {
        self.walk_alias_scopes(owner, definition_scope, true, |scope| {
            self.aliases.get(scope).and_then(|a| a.get(name))
        })
    }

    pub(super) fn external_for(
        &self,
        name: &str,
        owner: Option<&Node>,
        definition_scope: bool,
    ) -> Option<&'res (String, usize)> {
        self.walk_alias_scopes(owner, definition_scope, false, |scope| {
            self.aliases
                .get(scope)
                .is_some_and(|entries| entries.contains_key(name))
                .then(|| {
                    self.external_aliases
                        .get(scope)
                        .and_then(|entries| entries.get(name))
                        .and_then(Option::as_ref)
                })
                .flatten()
        })
    }

    pub(super) fn commonjs_external_admitted(
        &self,
        name: &str,
        owner: Option<&Node>,
        at: crate::semantic::types::primitives::SourcePosition,
    ) -> bool {
        let Some(module) = self.commonjs_module else {
            return true;
        };
        !self
            .input
            .semantic_context
            .tracks_commonjs_binding(module, name)
            || owner.is_some_and(|owner| {
                self.input
                    .semantic_context
                    .admits_commonjs_binding(module, name, owner, at)
            })
    }

    pub(super) fn external_call_for(
        &self,
        name: &str,
        owner: Option<&Node>,
        at: crate::semantic::types::primitives::SourcePosition,
    ) -> Option<&'res (String, usize)> {
        self.commonjs_external_admitted(name, owner, at)
            .then(|| self.external_for(name, owner, false))
            .flatten()
    }

    pub(super) fn nullable_parameter_wrapper(&self, annotation: &str, node: &Node) -> bool {
        self.profile.is_some_and(|profile| {
            profile.linker().nullable_parameter_wrapper(
                profile,
                annotation,
                node,
                self.references,
                &|head, node| {
                    self.external_for(head, Some(node), true)
                        .map(|(_, line)| *line)
                },
            )
        })
    }

    pub(super) fn is_type_only(
        &self,
        name: &str,
        owner: Option<&Node>,
        definition_scope: bool,
    ) -> bool {
        self.walk_alias_scopes(owner, definition_scope, false, |scope| {
            if self
                .type_only_aliases
                .get(scope)
                .is_some_and(|entries| entries.contains(name))
            {
                return Some(true);
            }
            // An inner runtime binding shadows an outer type-only import.
            self.aliases.get(scope)?.contains_key(name).then_some(false)
        })
        .unwrap_or(false)
    }

    pub(super) fn local_receiver_class(&self, owner: &Node) -> Option<&'a Node> {
        receiver_scope(owner)
            .and_then(|scope| self.input.by_qual.get(scope))
            .and_then(|nodes| {
                let mut classes = nodes.iter().copied().filter(|node| {
                    node.path == *self.path
                        && matches!(
                            node.kind.as_str(),
                            k if k == NodeKind::Class.as_str()
                                || k == NodeKind::Interface.as_str()
                        )
                });
                let class = classes.next()?;
                classes.next().is_none().then_some(class)
            })
    }
}

fn collect_value_queries<'a>(
    facts: &Facts,
    flows: Option<&'a HashMap<crate::models::interner::SymbolId, &'a FlowState>>,
    interner: &crate::models::interner::LinkerInterner<'_>,
) -> HashSet<(crate::models::interner::SymbolId, &'a str, usize, usize)> {
    let mut value_queries = HashSet::new();
    for node in &facts.nodes {
        if let Some(FlowState::Valid { facts, .. }) = flows.and_then(|flows| {
            interner
                .lookup_symbol(node.id.as_str())
                .and_then(|id| flows.get(&id).copied())
        }) {
            if !facts.fact_limit_exceeded {
                for fact in facts
                    .annotation_references()
                    .filter(|fact| fact.value_query)
                {
                    value_queries.insert((
                        interner.lookup_symbol(&node.id).expect("catalog owner"),
                        fact.expression.as_str(),
                        fact.position.line,
                        fact.position.column,
                    ));
                }
            }
        }
    }
    value_queries
}

/// The qualname of the type a write by `owner` reaches through `this`: its enclosing type, or
/// the type itself for a class that owns its static-block writes.
pub(super) fn receiver_scope(owner: &Node) -> Option<&str> {
    if owner.kind == NodeKind::Class {
        return Some(owner.qualname.as_str());
    }
    owner.qualname.rsplit_once('.').map(|(scope, _)| scope)
}
