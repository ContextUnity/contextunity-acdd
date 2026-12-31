use crate::languages::LanguageProfile;
use crate::linker::semantic_context::LanguageMemberLookup;
#[cfg(feature = "lang-rust")]
use crate::linker::value_flow::types::{Symbol, TypeTarget};
use crate::models::{compact_graph::CompactGraph, Node, Reference};
use acdd_core::contracts::facts::UnresolvedReason;
use hashbrown::HashMap;

#[cfg(feature = "lang-rust")]
pub(in crate::linker) fn rust_explicit_module_target(
    input: &crate::linker::resolution::input::ResolutionInput<'_>,
    profile: Option<&dyn LanguageProfile>,
    path: &str,
    file_module: &str,
    expression: &str,
) -> Option<crate::linker::profile::traits::ExplicitModuleTarget> {
    if profile.is_none_or(|profile| profile.id() != "rust") {
        return None;
    }
    let local_workspace = crate::languages::workspace_path(path).0;
    if let Some(namespace) =
        super::forwarding::resolve_relative_module_prefix(path, file_module, expression)
    {
        return Some(crate::linker::profile::traits::ExplicitModuleTarget {
            namespace,
            workspace: local_workspace.to_owned(),
        });
    }
    let (first, tail) = expression.split_once("::")?;
    if tail.is_empty() || first == "Self" {
        return None;
    }
    let super::forwarding::WorkspaceCrateMatch::Resolved(namespace, workspace) =
        super::forwarding::resolve_crate_namespace(
            input.profiles.keys().copied(),
            |candidate| input.profiles.contains_key(candidate),
            input.dependency_registry,
            path,
            first,
            tail,
        )
    else {
        return None;
    };
    Some(crate::linker::profile::traits::ExplicitModuleTarget {
        namespace,
        workspace,
    })
}

#[cfg(feature = "lang-rust")]
pub(in crate::linker) fn explicit_reexport_targets<'a>(
    input: &crate::linker::resolution::input::ResolutionInput<'a>,
    file_module: &str,
    target: &crate::linker::profile::traits::ExplicitModuleTarget,
) -> Vec<&'a Node> {
    let Some(rust_modules) = input
        .modules_by_namespace
        .get(&crate::languages::LanguageFamily("rust"))
    else {
        return Vec::new();
    };
    let Some(forwarding) = input.semantic_context.import_state("rust") else {
        return Vec::new();
    };
    let mut split = target.namespace.len();
    let mut out = Vec::new();
    while let Some(dot) = target.namespace[..split].rfind('.') {
        let module_ns = &target.namespace[..dot];
        let rest = &target.namespace[dot + 1..];
        if let Some(modules) = rust_modules.get(module_ns) {
            for module in modules
                .iter()
                .filter(|m| crate::languages::workspace_path(&m.path).0 == target.workspace)
            {
                out.extend(forwarding.resolve_path(module, rest, file_module, Some(input.by_qual)));
            }
            if !out.is_empty() {
                break;
            }
        }
        split = dot;
    }
    out
}

fn emit_self_unresolved(graph: &mut CompactGraph, path: &str, reference: &Reference) -> bool {
    graph.reference_coverage_reason(
        path,
        reference,
        "unresolved",
        UnresolvedReason::AnalysisGap,
        "Self".into(),
    );
    true
}

fn emit_self_target(
    graph: &mut CompactGraph,
    path: &str,
    reference: &Reference,
    receiver: &Node,
    kind: crate::models::tags::EdgeKind,
    evidence: String,
) -> bool {
    graph.reference_edge(
        path,
        reference,
        receiver.id.clone(),
        kind,
        crate::models::tags::EdgeConfidence::Inferred,
    );
    graph.reference_coverage(path, reference, "resolved", evidence.into());
    true
}

pub(in crate::linker) fn resolve_self_reference<'a>(
    profile: Option<&dyn LanguageProfile>,
    reference: &Reference,
    owner: Option<&'a Node>,
    path: &str,
    member_lookup: &LanguageMemberLookup<'_, 'a>,
    graph: &mut CompactGraph,
) -> bool {
    if profile.is_some_and(|profile| profile.id() == "rust") && reference.kind == "calls" {
        if let Some(crate::linker::value_flow::Symbol::Callable(target)) =
            owner.and_then(|owner| member_lookup.context().rust_alias_member(owner, reference))
        {
            graph.reference_edge(
                path,
                reference,
                target.id.clone(),
                crate::models::tags::EdgeKind::Calls,
                crate::models::tags::EdgeConfidence::Exact,
            );
            graph.reference_coverage(
                path,
                reference,
                "resolved",
                format!("Rust type alias associated member: {}", target.qualname).into(),
            );
            return true;
        }
    }
    if !profile.is_some_and(|profile| profile.id() == "rust")
        || !(reference.expression == "Self"
            || reference.expression.starts_with("Self::")
            || reference.expression.starts_with("Self."))
    {
        return false;
    }
    let Some(owner) = owner else {
        return emit_self_unresolved(graph, path, reference);
    };
    let Some(receiver) = member_lookup.receiver_for("rust", owner) else {
        if let Some(recv_ty) = owner
            .receiver_type_text()
            .map(str::trim)
            .filter(|ty| profile.is_some_and(|p| p.builtin_type(ty)))
        {
            let member = reference
                .expression
                .strip_prefix("Self::")
                .or_else(|| reference.expression.strip_prefix("Self."));
            let valid = member.is_none_or(|member| {
                profile.is_some_and(|p| p.builtin_member(recv_ty, member))
                    || matches!(member, "try_from" | "from" | "default")
            });
            if valid {
                graph.reference_coverage_reason(
                    path,
                    reference,
                    "external",
                    UnresolvedReason::LanguageBuiltin,
                    recv_ty.to_owned().into(),
                );
                return true;
            }
        }
        return emit_self_unresolved(graph, path, reference);
    };
    let member = reference
        .expression
        .strip_prefix("Self::")
        .or_else(|| reference.expression.strip_prefix("Self."));
    if let Some(member) = member {
        let targets = member_lookup
            .lookup_member("rust", receiver, member, true, owner)
            .into_nodes();
        match targets.as_slice() {
            [target] => {
                graph.reference_edge(
                    path,
                    reference,
                    target.id.clone(),
                    crate::models::tags::EdgeKind::parse(&reference.kind),
                    crate::models::tags::EdgeConfidence::Inferred,
                );
                graph.reference_coverage(
                    path,
                    reference,
                    "resolved",
                    format!(
                        "Self::{member} resolves to declared associated member on {}",
                        receiver.qualname
                    )
                    .into(),
                );
            }
            [] => graph.reference_coverage_reason(
                path,
                reference,
                "unresolved",
                UnresolvedReason::AnalysisGap,
                receiver.qualname.clone().into(),
            ),
            _ => graph.reference_coverage(
                path,
                reference,
                "ambiguous",
                format!(
                    "Self::{member} has multiple visible associated members on {}",
                    receiver.qualname
                )
                .into(),
            ),
        }
        return true;
    }
    if reference.kind == "calls" && matches!(receiver.kind.as_str(), "struct" | "enum") {
        return emit_self_target(
            graph,
            path,
            reference,
            receiver,
            crate::models::tags::EdgeKind::Calls,
            format!("Self calls indexed constructor {}", receiver.qualname),
        );
    }
    if reference.kind == "references" {
        return emit_self_target(
            graph,
            path,
            reference,
            receiver,
            crate::models::tags::EdgeKind::References,
            format!("Self refers to indexed receiver type {}", receiver.qualname),
        );
    }
    false
}

/// Reports `macro_expansion_not_analyzed` for a Rust macro invocation that may name a workspace
/// macro (a `macro_rules!` definition or a proc-macro function) unless the projector stamped this
/// very invocation as a completed expansion (`EXPANDED_MACRO_MEMBER`).
pub(in crate::linker) fn macro_analysis_gap(
    profile: Option<&dyn LanguageProfile>,
    reference: &Reference,
    candidates: &[&Node],
    path: &str,
    graph: &mut CompactGraph,
) {
    use crate::languages::programming::rust::macros::{
        EXPANDED_MACRO_MEMBER, MACRO_INVOCATION_CALLEE,
    };
    let Some(crate::models::ReceiverHint::CallResult { callee, member }) = &reference.receiver_hint
    else {
        return;
    };
    if callee != MACRO_INVOCATION_CALLEE
        || member == EXPANDED_MACRO_MEMBER
        || reference.kind != "calls"
        || !profile.is_some_and(|profile| profile.id() == "rust")
        || !candidates.iter().any(|candidate| {
            use crate::models::tags::NodeKind;
            matches!(candidate.kind, NodeKind::Macro | NodeKind::Function)
        })
    {
        return;
    }
    graph.push_coverage_reason(
        path,
        reference.position(),
        acdd_core::contracts::facts::MACRO_EXPANSION_NOT_ANALYZED_MARKER,
        "unresolved",
        UnresolvedReason::AnalysisGap,
        reference.expression.as_str(),
    );
}

pub(in crate::linker) fn impl_source<'a>(
    implementation: &Node,
    owner_scope: &str,
    file_module: &str,
    by_qual: &HashMap<&'a str, Vec<&'a Node>>,
    by_name: &HashMap<&'a str, Vec<&'a Node>>,
    aliases: &HashMap<&str, HashMap<&'a str, Vec<&'a Node>>>,
    lookup_key: &mut String,
) -> (Option<String>, bool) {
    let Some(crate::semantic::types::primitives::TypeAnnotation {
        expr:
            crate::semantic::types::primitives::TypeExpr::Path {
                segments,
                reference: false,
                ..
            },
        ..
    }) = implementation.receiver_type()
    else {
        return (None, false);
    };
    let clean = segments.join(".");
    let (head, rest) = clean.split_once('.').unwrap_or((clean.as_str(), ""));
    let mut scope = owner_scope
        .rsplit_once('.')
        .map_or("", |(parent, _)| parent);
    let imported = loop {
        if let Some(targets) = aliases.get(scope).and_then(|entries| entries.get(head)) {
            break Some(targets);
        }
        if scope.is_empty() {
            break None;
        }
        scope = scope.rsplit_once('.').map_or("", |(parent, _)| parent);
    };
    let is_nominal = |node: &&Node| matches!(node.kind.as_str(), "struct" | "enum");
    let mut types: Vec<&Node> = if let Some(imported) = imported {
        if rest.is_empty() {
            imported.iter().copied().filter(is_nominal).collect()
        } else {
            imported
                .iter()
                .flat_map(|node| {
                    by_qual
                        .get(crate::linker::model::types::qualified(
                            lookup_key,
                            &node.qualname,
                            rest,
                        ))
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(move |target| target.path == node.path)
                })
                .filter(is_nominal)
                .collect()
        }
    } else {
        by_qual
            .get(crate::linker::model::types::qualified(
                lookup_key,
                file_module,
                &clean,
            ))
            .into_iter()
            .flatten()
            .copied()
            .filter(is_nominal)
            .collect()
    };
    let mut source_heuristic = false;
    if types.is_empty() && imported.is_none() {
        types = by_name
            .get(clean.as_str())
            .into_iter()
            .flatten()
            .copied()
            .filter(is_nominal)
            .collect();
        source_heuristic = !types.is_empty();
    }
    (
        (types.len() == 1).then(|| types[0].id.clone()),
        source_heuristic,
    )
}

#[cfg(feature = "lang-rust")]
impl<'a> crate::linker::semantic_context::Context<'a> {
    fn rust_alias_member(
        &self,
        owner: &'a Node,
        reference: &crate::models::Reference,
    ) -> Option<Symbol<'a>> {
        let (base, member) = reference.expression.rsplit_once("::")?;
        let TypeTarget::Local(target) =
            self.rust_alias_target(owner, base, reference.position())?
        else {
            return None;
        };
        Some(self.member(target, member, true, owner))
    }

    /// Follows a chain of Rust type aliases from `name` to the aliased type, bounded and cycle-safe.
    pub(in crate::linker) fn rust_alias_target(
        &self,
        owner: &'a Node,
        name: &str,
        at: crate::semantic::types::primitives::SourcePosition,
    ) -> Option<TypeTarget<'a>> {
        use crate::linker::value_flow::SymbolRole;
        let mut symbol = self.resolve_symbol_raw(owner, name, at, SymbolRole::Type);
        let mut visited = Vec::new();
        for _ in 0..16 {
            match symbol {
                Symbol::Type(TypeTarget::Local(alias))
                    if alias.language == crate::models::tags::LanguageId::Rust
                        && alias.kind == crate::models::tags::NodeKind::Type =>
                {
                    if *alias.detail_entry(crate::models::details::NodeDetailKey::DEREF_UNPROVEN)
                        == true
                    {
                        return None;
                    }
                    if visited.contains(&alias.id.as_str()) {
                        return Some(TypeTarget::Unknown);
                    }
                    let Some(target) = alias
                        .type_annotation(crate::models::details::NodeDetailKey::ALIAS_TARGET)
                        .and_then(|annotation| annotation.expr.qualified_name())
                    else {
                        return Some(TypeTarget::Unknown);
                    };
                    visited.push(alias.id.as_str());
                    symbol = self.resolve_symbol_raw(
                        alias,
                        &target,
                        crate::linker::value_flow::node_position(alias),
                        SymbolRole::Type,
                    );
                }
                Symbol::Type(target) if !visited.is_empty() => return Some(target),
                _ => return (!visited.is_empty()).then_some(TypeTarget::Unknown),
            }
        }
        Some(TypeTarget::Unknown)
    }
}
