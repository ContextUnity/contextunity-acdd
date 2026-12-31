use super::input::ResolutionInput;
use crate::languages::{self, LanguageProfile};
use crate::linker::profile::ProfileLinker;
use crate::linker::{
    model::types::qualified, profile::traits::ImportScopeState, semantic_context, value_flow,
};
use crate::models::{compact_graph::CompactGraph as Graph, Facts, Node, Reference};
use acdd_core::contracts::facts::UnresolvedReason;
use hashbrown::{HashMap, HashSet};
use std::borrow::Cow;
use std::path::Path;

pub(in crate::linker) fn emit_inferred(
    graph: &mut Graph,
    path: &str,
    reference: &Reference,
    result: semantic_context::Member<'_>,
    builtin_origin: Option<&str>,
) {
    let mut reason = UnresolvedReason::Unclassified;
    let (status, evidence): (&str, Cow<'static, str>) = match &result {
        semantic_context::Member::Local(node) => (
            "resolved",
            format!("statically inferred value receiver: {}", node.qualname).into(),
        ),
        semantic_context::Member::ConfiguredExternal {
            authority,
            origin,
            evidence,
        } => {
            let authority = match authority {
                value_flow::ConfiguredReceiverAuthority::Hierarchy { pack, rule } => format!(
                    "pack {pack}; hierarchy provider {}; ordered bases {}",
                    rule.provider,
                    rule.bases.join(",")
                ),
                value_flow::ConfiguredReceiverAuthority::Nominal { pack, rule_id, .. } => {
                    format!("pack {pack}; receiver rule {rule_id}")
                }
            };
            let origin = match origin {
                value_flow::TypeTarget::External {
                    module,
                    import_line,
                } => format!("external import {module} at line {import_line}"),
                value_flow::TypeTarget::Local(node) | value_flow::TypeTarget::Callable(node) => {
                    format!(
                        "local receiver {} in {} at line {}",
                        node.qualname, node.path, node.line
                    )
                }
                value_flow::TypeTarget::ConfiguredReceiver { evidence, .. } => {
                    format!("configured receiver {evidence}")
                }
                _ => "non-import receiver without an exact local declaration".to_owned(),
            };
            let language =
                languages::for_path(Path::new(path)).map_or("unknown", |profile| profile.id());
            reason = UnresolvedReason::LanguageBuiltin;
            (
                "external",
                format!(
                    "finite {language} configured member {}; {authority}; receiver origin {origin}; configuration {evidence}",
                    reference.expression
                )
                .into(),
            )
        }
        semantic_context::Member::External(module, Some(_)) => {
            let profile = languages::for_path(Path::new(path));
            reason = if profile
                .is_some_and(|profile| profile.linker().framework_magic_diagnostic(profile, module))
            {
                UnresolvedReason::FrameworkMagic
            } else {
                UnresolvedReason::FrameworkMember
            };
            ("external", module.to_string().into())
        }
        semantic_context::Member::External(module, None) => {
            reason = UnresolvedReason::ExternalImportCall;
            ("external", module.to_string().into())
        }
        semantic_context::Member::Builtin => match builtin_origin {
            Some(origin) => {
                reason = UnresolvedReason::LanguageBuiltin;
                ("external", origin.to_owned().into())
            }
            None => (
                "resolved",
                format!(
                    "standard library or built-in callee: {}",
                    reference.expression
                )
                .into(),
            ),
        },
        semantic_context::Member::Open => {
            reason = UnresolvedReason::NoWorkspaceMethod;
            ("external", "".into())
        }
        semantic_context::Member::Ambiguous => (
            "ambiguous",
            "statically inferred receiver has multiple method candidates".into(),
        ),
        semantic_context::Member::Unknown => {
            reason = UnresolvedReason::NoVerifiedMethod;
            ("unresolved", "".into())
        }
    };
    graph.reference_coverage_reason(path, reference, status, reason, evidence);
    if let semantic_context::Member::Local(node) = result {
        graph.reference_edge(
            path,
            reference,
            node.id.clone(),
            crate::models::tags::EdgeKind::parse(&reference.kind),
            crate::models::tags::EdgeConfidence::Inferred,
        );
    }
}

/// Whether a dotted call `expression` names a method no workspace callable declares, so the
/// unresolved call targets an external (std/dependency) method rather than a workspace gap.
pub(in crate::linker) fn absent_workspace_method(
    by_name: &HashMap<&str, Vec<&Node>>,
    reference: &Reference,
) -> bool {
    let expression = reference.expression.as_str();
    reference.kind == crate::models::tags::EdgeKind::Calls.as_str()
        && expression.contains('.')
        && by_name
            .get(expression.rsplit('.').next().unwrap_or(expression))
            .is_none_or(|nodes| {
                !nodes.iter().any(|node| {
                    matches!(
                        node.kind,
                        crate::models::tags::NodeKind::Method
                            | crate::models::tags::NodeKind::Function
                    )
                })
            })
}

pub(crate) type ExternalAliases<'a> = HashMap<&'a str, Option<(String, usize)>>;

pub(super) fn chained_member_receiver<'a, 'idx>(
    receiver: &'idx value_flow::TypeTarget<'a>,
    fields: &str,
    owner: &'a Node,
    path: &str,
    at: crate::semantic::types::primitives::SourcePosition,
    input: &ResolutionInput<'a>,
    profile: Option<&dyn LanguageProfile>,
) -> Option<Cow<'idx, value_flow::TypeTarget<'a>>> {
    let value_flow = input.value_flow;
    let semantic_context = input.semantic_context;
    let mut receiver = Cow::Borrowed(receiver);
    for field in fields.split('.').filter(|field| !field.is_empty()) {
        if field == crate::ast::places::ELEMENT_SEGMENT {
            receiver = Cow::Owned(match receiver.as_ref() {
                value_flow::TypeTarget::Collection { item, .. } => (**item).clone(),
                receiver => profile?.linker().collection_item(receiver)?,
            });
            continue;
        }
        receiver = match receiver.as_ref() {
            value_flow::TypeTarget::Local(class) => {
                value_flow.field_type(class, field, None).map(Cow::Borrowed)
            }
            value_flow::TypeTarget::ConfiguredReceiver { .. }
            | value_flow::TypeTarget::Collection { .. } => {
                match value_flow::SemanticResolver::resolve_member(
                    semantic_context,
                    receiver.as_ref(),
                    field,
                    owner,
                    at,
                ) {
                    value_flow::Symbol::Type(target) => Some(Cow::Owned(target)),
                    _ => None,
                }
            }
            value_flow::TypeTarget::Builtin(name) => profile
                .and_then(|profile| {
                    profile
                        .linker()
                        .resolve_builtin_property(path, name, field, semantic_context)
                })
                .map(Cow::Owned),
            other => profile
                .and_then(|profile| profile.linker().local_receiver_class(other))
                .and_then(|class| {
                    value_flow
                        .field_type(class, field, None)
                        .map(Cow::Borrowed)
                        .or_else(|| {
                            match value_flow::SemanticResolver::resolve_member(
                                semantic_context,
                                receiver.as_ref(),
                                field,
                                owner,
                                at,
                            ) {
                                value_flow::Symbol::Type(target) => Some(Cow::Owned(target)),
                                _ => None,
                            }
                        })
                }),
        }?;
    }
    Some(receiver)
}

pub(in crate::linker) fn reference_scope<'a>(owner: &'a Node, path: &str) -> &'a str {
    if owner
        .detail_entry(crate::models::details::NodeDetailKey::INCLUDED_FROM)
        .is_string()
        && owner
            .detail_entry(crate::models::details::NodeDetailKey::SOURCE_PATH)
            .as_str()
            == Some(path)
    {
        owner
            .detail_entry(crate::models::details::NodeDetailKey::SOURCE_QUALNAME)
            .as_str()
            .filter(|scope| !scope.is_empty())
            .unwrap_or(owner.qualname.as_str())
    } else {
        owner.qualname.as_str()
    }
}

pub(super) fn document_symbol_candidates<'a>(
    normalized_qualname: &str,
    declared_name: &str,
    source_path: &str,
    target_path: Option<&str>,
    by_qual: &HashMap<&'a str, Vec<&'a Node>>,
    by_name: &HashMap<&'a str, Vec<&'a Node>>,
    by_suffix: &HashMap<&'a str, Vec<&'a Node>>,
) -> Option<Vec<&'a Node>> {
    for tier in [
        by_qual.get(normalized_qualname),
        by_name.get(declared_name),
        by_suffix.get(normalized_qualname),
    ]
    .into_iter()
    .flatten()
    {
        let mut candidates: Option<Vec<&'a Node>> = None;
        for node in tier.iter().copied().filter(|node| {
            !matches!(
                node.kind.as_str(),
                "document" | "invariant" | "component" | "impl"
            ) && target_path.map_or_else(
                || {
                    acdd_core::config::workspace_path(&node.path).0
                        == acdd_core::config::workspace_path(source_path).0
                },
                |path| node.path == path,
            )
        }) {
            candidates.get_or_insert_with(Vec::new).push(node);
        }
        let Some(mut candidates) = candidates else {
            continue;
        };
        candidates.sort_by(|left, right| left.id.cmp(&right.id));
        candidates.dedup_by(|left, right| left.id == right.id);
        return Some(candidates);
    }
    None
}

pub(super) struct LinkerContext<'a> {
    pub(super) member_lookup: semantic_context::LanguageMemberLookup<'a, 'a>,
}

pub(super) struct FileResolver<'a, 'file> {
    pub(super) input: &'file ResolutionInput<'a>,
    pub(super) linker: &'file LinkerContext<'a>,
    pub(super) path: &'file str,
    pub(super) path_arc: std::sync::Arc<str>,
    pub(super) facts: &'a Facts,
    pub(super) references: &'file [Reference],
    pub(super) file_module: &'file str,
    pub(super) language_context: &'file languages::LanguageContext,
    pub(super) graph: Graph,
    pub(super) aliases: HashMap<&'file str, HashMap<&'a str, Vec<&'a Node>>>,
    pub(super) external_aliases: HashMap<&'file str, ExternalAliases<'a>>,
    pub(super) type_only_aliases: HashMap<&'file str, HashSet<&'a str>>,
    lookup_key: String,
    pub(super) reference_extension:
        Option<Box<dyn crate::linker::profile::traits::ReferenceExtension + 'file>>,
}

impl<'a, 'file> FileResolver<'a, 'file>
where
    'a: 'file,
{
    pub(super) fn new(
        input: &'file ResolutionInput<'a>,
        path: &'file str,
        facts: &'a Facts,
        references: &'file [Reference],
        file_module: &'file str,
        language_context: &'file languages::LanguageContext,
        linker: &'file LinkerContext<'a>,
    ) -> Self {
        let path_arc = std::sync::Arc::<str>::from(path);
        let mut graph = Graph {
            edges: Vec::with_capacity(facts.edges.len()),
            coverage: Vec::with_capacity(references.len()),
            path_arc: Some(std::sync::Arc::clone(&path_arc)),
            path_pool: HashSet::new(),
            node_id_pool: HashSet::new(),
            evidence_pool: HashSet::new(),
        };
        for edge in &facts.edges {
            graph
                .try_push_public_edge(edge)
                .expect("invalid edge tag in linker facts");
        }
        Self {
            input,
            linker,
            path,
            path_arc,
            facts,
            references,
            file_module,
            language_context,
            graph,
            aliases: HashMap::new(),
            external_aliases: HashMap::new(),
            type_only_aliases: HashMap::new(),
            lookup_key: String::new(),
            reference_extension: None,
        }
    }

    /// Borrows the per-file import state that language hooks read and extend.
    pub(super) fn import_scope_state(&mut self) -> ImportScopeState<'a, '_, 'file> {
        ImportScopeState {
            input: self.input,
            path: self.path,
            file_module: self.file_module,
            facts: self.facts,
            references: self.references,
            aliases: &mut self.aliases,
            external_aliases: &mut self.external_aliases,
            lookup_key: &mut self.lookup_key,
        }
    }

    /// Whether `scope.name` is declared in this file by anything but a module declaration.
    pub(super) fn declares_locally(&mut self, scope: &str, name: &str) -> bool {
        let path = self.path;
        self.input
            .by_qual
            .get(qualified(&mut self.lookup_key, scope, name))
            .is_some_and(|nodes| {
                nodes.iter().any(|n| {
                    n.path == *path && n.kind != crate::models::tags::NodeKind::ModuleDeclaration
                })
            })
    }

    pub(super) fn record_external_alias(
        &mut self,
        scope: &'file str,
        alias: &'a str,
        origin: Option<(String, usize)>,
    ) {
        self.external_aliases
            .entry(scope)
            .or_default()
            .insert(alias, origin);
    }

    /// Keeps `alias` type-only only while every import binding it in `scope` is type-only.
    pub(super) fn record_import_runtime_use(
        &mut self,
        scope: &'file str,
        alias: &'a str,
        type_only: bool,
        already_bound: bool,
    ) {
        if !type_only {
            if let Some(entries) = self.type_only_aliases.get_mut(scope) {
                entries.remove(alias);
            }
        } else if !already_bound {
            self.type_only_aliases
                .entry(scope)
                .or_default()
                .insert(alias);
        }
    }

    pub(super) fn record_aliases(
        &mut self,
        scope: &'file str,
        alias: &'a str,
        targets: impl IntoIterator<Item = &'a Node>,
    ) {
        let input = self.input;
        let mut local = Vec::new();
        for target in targets {
            // A module exporting a package's instance hands consumers that package.
            match input.semantic_context.external_export_surface(target) {
                Some(package) => self.record_external_alias(scope, alias, Some((package, 1))),
                None => local.push(target),
            }
        }
        self.aliases
            .entry(scope)
            .or_default()
            .entry(alias)
            .or_default()
            .extend(local);
    }
}
