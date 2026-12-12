use crate::languages::LanguageProfile;
use crate::linker::semantic_context::LanguageMemberLookup;
use crate::linker::value_flow::SemanticResolver;
use crate::models::{compact_graph::CompactGraph, Node, ReceiverHint, Reference};
use hashbrown::HashMap;

pub(in crate::linker) fn dynamic_receiver_member<'a>(
    input: &crate::linker::resolution::input::ResolutionInput<'a>,
    path: &str,
    reference: &Reference,
    owner: Option<&'a Node>,
    graph: &mut CompactGraph,
) -> bool {
    use crate::linker::{semantic_context::Member, value_flow::TypeTarget};

    let Some(owner) = owner.filter(|owner| owner.language == crate::models::tags::LanguageId::Rust)
    else {
        return false;
    };
    if reference.kind != "calls" {
        return false;
    }
    let (receiver, member) = if let Some((member, receiver)) =
        reference.receiver_hint.as_ref().and_then(|hint| {
            let ReceiverHint::CallResult { member, .. } = hint else {
                return None;
            };
            input
                .value_flow
                .computed_receiver(reference)
                .filter(|receiver| !matches!(receiver, TypeTarget::Unknown))
                .map(|receiver| (member, receiver))
        }) {
        (std::borrow::Cow::Borrowed(receiver), member.as_str())
    } else {
        let Some((receiver, member)) = reference.expression.rsplit_once('.') else {
            return false;
        };
        let Some(value) = fallback_receiver_value(receiver, reference.position()) else {
            return false;
        };
        (
            std::borrow::Cow::Owned(input.value_flow.resolve_value(
                owner,
                &value,
                reference.position(),
                input.semantic_context,
            )),
            member,
        )
    };
    if matches!(
        receiver.as_ref(),
        TypeTarget::Unknown | TypeTarget::Ambiguous | TypeTarget::Candidates { .. }
    ) {
        return false;
    }
    let result = input
        .semantic_context
        .lookup_member(receiver.as_ref(), member, owner);
    if matches!(result, Member::Unknown) {
        return false;
    }
    if let Member::Local(node) = result {
        if matches!(
            node.kind.as_str(),
            "method" | "function" | "function_item" | "function_signature_item"
        ) && !input
            .semantic_context
            .member_state("rust")
            .is_some_and(|state| state.is_inherent_member(node))
        {
            return false;
        }
    }
    crate::linker::resolution::context::emit_inferred(
        graph,
        path,
        reference,
        result,
        Some("Rust standard library"),
    );
    true
}

fn strip_unary_ops<'a>(mut segment: &'a str, unary_ops: &mut [u8; 4]) -> (&'a str, usize) {
    let mut len = 0;
    loop {
        let trimmed = segment.trim();
        if let Some(inner) = trimmed
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .filter(|inner| !inner.contains('(') && !inner.contains(')'))
        {
            segment = inner.trim();
            continue;
        }
        let op = [("*", b'*'), ("&mut ", b'm'), ("&", b'&')]
            .into_iter()
            .find_map(|(prefix, code)| trimmed.strip_prefix(prefix).map(|rest| (rest, code)));
        if let Some((inner, code)) = op.filter(|_| len < 4) {
            unary_ops[len] = code;
            len += 1;
            segment = inner.trim_start();
            continue;
        }
        return (trimmed, len);
    }
}

fn fallback_receiver_value(
    expression: &str,
    at: crate::semantic::SourcePosition,
) -> Option<crate::semantic::ValueExpr> {
    use crate::semantic::{CallSiteEvidence, TypeExpr, ValueExpr};
    if expression.len() > 512
        || (!expression.contains('.') && !expression.contains("::") && expression.ends_with("()"))
    {
        return None;
    }
    let mut value = None;
    for (index, raw_segment) in expression.split('.').enumerate() {
        if index > 6 {
            return None;
        }
        let mut unary_ops = [0u8; 4];
        let (segment, unary_len) = if index == 0 {
            strip_unary_ops(raw_segment, &mut unary_ops)
        } else {
            (raw_segment, 0)
        };
        let (segment, try_result) = segment
            .strip_suffix('?')
            .map_or((segment, false), |s| (s, true));
        let (name, called) = segment
            .strip_suffix("()")
            .map_or((segment, false), |s| (s, true));
        let is_str_literal = index == 0 && segment.starts_with('"') && segment.ends_with('"');
        if !is_str_literal
            && (name.is_empty()
                || !name
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || (index == 0 && c == ':')))
        {
            return None;
        }
        let mut next = match value {
            None if is_str_literal => ValueExpr::Annotated {
                type_expr: TypeExpr::Named {
                    name: "str".to_owned(),
                },
            },
            None if called => ValueExpr::Call {
                callee: name.to_owned(),
                site: None,
            },
            None => ValueExpr::Alias {
                name: name.to_owned(),
            },
            Some(inner) if called && super::value_flow::is_adapter(name) => ValueExpr::Project {
                value: Box::new(inner),
                member: name.to_owned(),
            },
            Some(inner) if called => ValueExpr::Call {
                callee: name.to_owned(),
                site: Some(CallSiteEvidence {
                    position: at,
                    receiver: Some(Box::new(inner)),
                    arguments: Vec::new(),
                }),
            },
            Some(inner) => ValueExpr::RustField {
                value: Box::new(inner),
                member: name.to_string(),
            },
        };
        for &op in unary_ops[..unary_len].iter().rev() {
            next = if op == b'*' {
                ValueExpr::RustProject {
                    value: Box::new(next),
                    operation: crate::semantic::types::RustProjection::Dereference,
                }
            } else {
                ValueExpr::RustProject {
                    value: Box::new(next),
                    operation: crate::semantic::types::RustProjection::Reference {
                        mutable: op == b'm',
                    },
                }
            };
        }
        value = Some(if try_result {
            ValueExpr::Project {
                value: Box::new(next),
                member: "?".to_owned(),
            }
        } else {
            next
        });
    }
    value
}

#[cfg(feature = "lang-rust")]
pub(in crate::linker) fn rust_explicit_module_target(
    input: &crate::linker::resolution::input::ResolutionInput<'_>,
    profile: Option<&dyn LanguageProfile>,
    path: &str,
    file_module: &str,
    expression: &str,
) -> Option<crate::linker::traits::ExplicitModuleTarget> {
    if profile.is_none_or(|profile| profile.id() != "rust") {
        return None;
    }
    let local_workspace = crate::languages::workspace_path(path).0;
    if let Some(namespace) =
        super::forwarding::resolve_relative_module_prefix(path, file_module, expression)
    {
        return Some(crate::linker::traits::ExplicitModuleTarget {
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
    Some(crate::linker::traits::ExplicitModuleTarget {
        namespace,
        workspace,
    })
}

#[cfg(feature = "lang-rust")]
pub(in crate::linker) fn explicit_reexport_targets<'a>(
    input: &crate::linker::resolution::input::ResolutionInput<'a>,
    file_module: &str,
    target: &crate::linker::traits::ExplicitModuleTarget,
    lookup_key: &mut String,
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
    let _ = lookup_key;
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
    graph.reference_coverage(
        path,
        reference,
        "unresolved",
        "Self has no indexed impl receiver".into(),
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
            .detail_get(crate::models::details::NodeDetailKey::RECEIVER_TYPE)
            .and_then(|value| value.as_str())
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
                graph.reference_coverage(
                    path,
                    reference,
                    "external",
                    format!(
                        "Rust standard library built-in: {} on {recv_ty}",
                        reference.expression
                    )
                    .into(),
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
            [] => graph.reference_coverage(
                path,
                reference,
                "unresolved",
                format!(
                    "Self::{member} has no declared associated member on {}",
                    receiver.qualname
                )
                .into(),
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

fn emit_rust_const_match(
    graph: &mut CompactGraph,
    path: &str,
    reference: &Reference,
    target: &Node,
    reason: String,
) -> bool {
    graph.reference_edge(
        path,
        reference,
        target.id.clone(),
        crate::models::tags::EdgeKind::parse(&reference.kind),
        crate::models::tags::EdgeConfidence::Exact,
    );
    graph.reference_coverage(path, reference, "resolved", reason.into());
    true
}

fn resolve_module_scoped_constant<'a>(
    expr: &str,
    owner: &Node,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    let mut segments = expr.split("::");
    let first = segments.next()?;
    let mut cur_scope = owner.qualname.as_str();
    while !cur_scope.is_empty() {
        let Some(mod_node) = semantic_context
            .nodes_in_path(cur_scope, path)
            .find(|n| matches!(n.kind.as_str(), "module" | "module_declaration"))
        else {
            cur_scope = cur_scope.rsplit_once('.').map_or("", |(p, _)| p);
            continue;
        };
        let Some(crate::linker::semantic_context::Imported::Nodes(targets, _, _)) =
            semantic_context.imported_alias(mod_node, first)
        else {
            return None;
        };
        let mut current: Vec<&Node> = targets.clone();
        let rest: Vec<&str> = segments.collect();
        for (idx, seg) in rest.iter().enumerate() {
            if idx + 1 == rest.len() {
                for parent in &current {
                    let q = format!("{}.{seg}", parent.qualname);
                    if let Some(target) = semantic_context
                        .nodes_in_path(&q, &parent.path)
                        .find(|n| n.kind == crate::models::tags::NodeKind::Constant)
                    {
                        return Some(target);
                    }
                }
                return None;
            }
            let mut next = Vec::new();
            for parent in &current {
                if matches!(parent.kind.as_str(), "module" | "module_declaration") {
                    if let Some(crate::linker::semantic_context::Imported::Nodes(sub, _, _)) =
                        semantic_context.imported_alias(parent, seg)
                    {
                        next.extend(sub.iter().copied());
                    }
                }
            }
            current = next;
        }
        return None;
    }
    None
}

fn resolve_qualified_rust_constant<'a>(
    reference: &Reference,
    owner: &'a Node,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
    graph: &mut CompactGraph,
) -> bool {
    let expr = reference.expression.as_str();
    let Some((head, member)) = expr.rsplit_once("::") else {
        return false;
    };
    if let crate::linker::value_flow::Symbol::Type(crate::linker::value_flow::TypeTarget::Local(
        type_node,
    )) = semantic_context.resolve_symbol(
        owner,
        head,
        reference.position(),
        crate::linker::value_flow::SymbolRole::Type,
    ) {
        if reference.kind == "references" || type_node.kind == crate::models::tags::NodeKind::Enum {
            let qualified = format!("{}.{}", type_node.qualname, member);
            if let Some(target) = semantic_context
                .nodes_in_path(&qualified, &type_node.path)
                .find(|node| node.kind == crate::models::tags::NodeKind::Constant)
            {
                return emit_rust_const_match(
                    graph,
                    path,
                    reference,
                    target,
                    format!("Rust associated constant/variant {}", target.qualname),
                );
            }
        }
    }
    if reference.kind == "references" {
        if let Some(target) = resolve_module_scoped_constant(expr, owner, path, semantic_context) {
            return emit_rust_const_match(
                graph,
                path,
                reference,
                target,
                format!("Rust module constant {}", target.qualname),
            );
        }
    }
    false
}

pub(super) fn resolve_rust_constant<'a>(
    reference: &Reference,
    owner: Option<&'a Node>,
    path: &str,
    value_flow: &crate::linker::value_flow::ValueFlowIndex<'a>,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
    graph: &mut CompactGraph,
) -> bool {
    if !matches!(reference.kind.as_str(), "calls" | "references")
        || reference.expression.contains('.')
    {
        return false;
    }
    let Some(owner) = owner else {
        return false;
    };
    let expr = reference.expression.as_str();
    if expr.contains("::") {
        return resolve_qualified_rust_constant(reference, owner, path, semantic_context, graph);
    }
    if reference.kind != "references"
        || value_flow
            .lookup(owner, expr, reference.position())
            .is_some()
    {
        return false;
    }
    let mut cur_scope = owner.qualname.as_str();
    while !cur_scope.is_empty() {
        let q = format!("{cur_scope}.{expr}");
        if let Some(target) = semantic_context
            .nodes_in_path(&q, path)
            .find(|node| node.kind == crate::models::tags::NodeKind::Constant)
        {
            return emit_rust_const_match(
                graph,
                path,
                reference,
                target,
                format!("Rust lexical constant {}", target.qualname),
            );
        }
        if let Some(mod_node) = semantic_context
            .nodes_in_path(cur_scope, path)
            .find(|n| matches!(n.kind.as_str(), "module" | "module_declaration"))
        {
            if let Some(crate::linker::semantic_context::Imported::Nodes(targets, pos, _)) =
                semantic_context.imported_alias(mod_node, expr)
            {
                if *pos <= reference.position() {
                    if let Some(target) = targets
                        .iter()
                        .copied()
                        .find(|n| n.kind == crate::models::tags::NodeKind::Constant)
                    {
                        return emit_rust_const_match(
                            graph,
                            path,
                            reference,
                            target,
                            format!("Rust imported constant {}", target.qualname),
                        );
                    }
                }
            }
        }
        cur_scope = cur_scope.rsplit_once('.').map_or("", |(p, _)| p);
    }
    false
}

fn find_macro_in_module<'a>(
    mod_node: &'a Node,
    mod_qualname: &str,
    tail: &str,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    let direct = format!("{mod_qualname}.{tail}");
    if let Some(m) = semantic_context
        .nodes_in_path(&direct, path)
        .find(|n| n.kind == crate::models::tags::NodeKind::Macro)
    {
        return Some(m);
    }
    let re_imp = semantic_context.imported_alias(mod_node, tail)?;
    match re_imp {
        crate::linker::semantic_context::Imported::Nodes(re_nodes, _, _) => re_nodes
            .iter()
            .copied()
            .find(|n| n.kind == crate::models::tags::NodeKind::Macro),
        crate::linker::semantic_context::Imported::External(target_path, _, _, _) => {
            let re_clean = target_path
                .strip_prefix("crate::")
                .unwrap_or(target_path)
                .replace("::", ".");
            let full_re = format!("{mod_qualname}.{re_clean}");
            semantic_context
                .nodes_in_path(&full_re, path)
                .find(|n| n.kind == crate::models::tags::NodeKind::Macro)
        }
        _ => None,
    }
}

fn collect_macro_scopes(owner: Option<&Node>) -> Vec<&str> {
    let mut scopes = Vec::new();
    if let Some(o) = owner {
        let mut cur = o.qualname.as_str();
        loop {
            scopes.push(cur);
            if let Some((parent, _)) = cur.rsplit_once('.') {
                cur = parent;
            } else {
                break;
            }
        }
    }
    scopes.push("");
    scopes
}

fn find_direct_macro_in_scopes<'a>(
    scopes: &[&str],
    clean: &str,
    head: &str,
    tail: &str,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    for scope in scopes {
        let full_name = if scope.is_empty() {
            clean.to_owned()
        } else {
            format!("{scope}.{clean}")
        };
        if let Some(node) = semantic_context
            .nodes_in_path(&full_name, path)
            .find(|n| n.kind == crate::models::tags::NodeKind::Macro)
        {
            return Some(node);
        }
        if tail.is_empty() {
            continue;
        }
        let mod_name = if scope.is_empty() {
            head.to_string()
        } else {
            format!("{scope}.{head}")
        };
        for mod_node in semantic_context.nodes_in_path(&mod_name, path) {
            if matches!(mod_node.kind.as_str(), "module" | "module_declaration") {
                if let Some(m) =
                    find_macro_in_module(mod_node, &mod_node.qualname, tail, path, semantic_context)
                {
                    return Some(m);
                }
            }
        }
    }
    None
}

fn collect_visible_macro_owners<'a>(
    scopes: &[&str],
    owner: Option<&'a Node>,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Vec<&'a Node> {
    let mut visible_owners: Vec<&Node> = Vec::new();
    if let Some(o) = owner {
        visible_owners.push(o);
    }
    for scope in scopes {
        for n in semantic_context.nodes_in_path(scope, path) {
            if matches!(n.kind.as_str(), "module" | "module_declaration")
                && !visible_owners.iter().any(|v| v.id == n.id)
            {
                visible_owners.push(n);
            }
        }
    }
    visible_owners
}

fn find_macro_in_imported_nodes<'a>(
    nodes: &[&'a Node],
    tail: &str,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    if tail.is_empty() {
        return nodes
            .iter()
            .copied()
            .find(|n| n.kind == crate::models::tags::NodeKind::Macro);
    }
    nodes
        .iter()
        .copied()
        .filter(|mod_node| matches!(mod_node.kind.as_str(), "module" | "module_declaration"))
        .find_map(|mod_node| {
            find_macro_in_module(mod_node, &mod_node.qualname, tail, path, semantic_context)
        })
}

fn find_macro_in_external_target<'a>(
    target_path: &str,
    scopes: &[&str],
    tail: &str,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    let target_clean = target_path
        .strip_prefix("crate::")
        .unwrap_or(target_path)
        .replace("::", ".");
    for scope in scopes {
        let full_target = if scope.is_empty() {
            target_clean.clone()
        } else {
            format!("{scope}.{target_clean}")
        };
        if tail.is_empty() {
            if let Some(m) = semantic_context
                .nodes_in_path(&full_target, path)
                .find(|n| n.kind == crate::models::tags::NodeKind::Macro)
            {
                return Some(m);
            }
            continue;
        }
        let mod_tail = format!("{full_target}.{tail}");
        if let Some(m) = semantic_context
            .nodes_in_path(&mod_tail, path)
            .find(|n| n.kind == crate::models::tags::NodeKind::Macro)
        {
            return Some(m);
        }
        for mod_node in semantic_context.nodes_in_path(&full_target, path) {
            if let Some(m) =
                find_macro_in_module(mod_node, &full_target, tail, path, semantic_context)
            {
                return Some(m);
            }
        }
    }
    None
}

fn find_imported_macro<'a>(
    scopes: &[&str],
    owner: Option<&'a Node>,
    head: &str,
    tail: &str,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    let visible_owners = collect_visible_macro_owners(scopes, owner, path, semantic_context);
    for owner_node in visible_owners {
        let Some(imported) = semantic_context.imported_alias(owner_node, head) else {
            continue;
        };
        let matched = match imported {
            crate::linker::semantic_context::Imported::Nodes(nodes, _, _) => {
                find_macro_in_imported_nodes(nodes, tail, path, semantic_context)
            }
            crate::linker::semantic_context::Imported::External(target_path, _, _, _) => {
                find_macro_in_external_target(target_path, scopes, tail, path, semantic_context)
            }
            _ => None,
        };
        if matched.is_some() {
            return matched;
        }
    }
    None
}

fn resolve_local_macro_call<'a>(
    profile: Option<&dyn LanguageProfile>,
    reference: &Reference,
    owner: Option<&'a Node>,
    path: &str,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
    graph: &mut CompactGraph,
) -> bool {
    let clean = reference.expression.replace("::", ".");
    let (head, tail) = clean.split_once('.').unwrap_or((&clean, ""));
    let scopes = collect_macro_scopes(owner);
    let local_macro =
        find_direct_macro_in_scopes(&scopes, &clean, head, tail, path, semantic_context)
            .or_else(|| find_imported_macro(&scopes, owner, head, tail, path, semantic_context));

    if let Some(target) = local_macro {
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
            "1 lexically justified candidates; implementor resolved=true, heuristic=false".into(),
        );
        macro_analysis_gap(profile, reference, &[target], path, graph);
        return true;
    }
    if let Some((provider, pack)) =
        crate::languages::rust::declarative_macro_classification(&reference.expression)
    {
        graph.reference_coverage(
            path,
            reference,
            "external",
            format!(
                "{pack}: declarative macro {provider}::{}",
                reference.expression
            )
            .into(),
        );
        return true;
    }
    false
}

fn extract_flow_trait_object<'a>(
    target: &crate::linker::value_flow::TypeTarget<'a>,
) -> Option<&'a Node> {
    match target {
        crate::linker::value_flow::TypeTarget::Local(node)
            if node.kind == crate::models::tags::NodeKind::Trait =>
        {
            Some(*node)
        }
        crate::linker::value_flow::TypeTarget::RustReference { target, .. }
        | crate::linker::value_flow::TypeTarget::RustDeref { target, .. } => {
            extract_flow_trait_object(target)
        }
        _ => None,
    }
}

pub(in crate::linker) fn trait_object_call<'a>(
    profile: Option<&dyn LanguageProfile>,
    reference: &Reference,
    owner: Option<&'a Node>,
    path: &str,
    value_flow: &crate::linker::value_flow::ValueFlowIndex<'a>,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
    graph: &mut CompactGraph,
) -> bool {
    if !profile.is_some_and(|profile| profile.id() == "rust") {
        return false;
    }
    if resolve_rust_constant(reference, owner, path, value_flow, semantic_context, graph) {
        return true;
    }
    if reference.kind != "calls" {
        return false;
    }
    if let Some(ReceiverHint::CallResult { callee, .. }) = &reference.receiver_hint {
        if callee == "macro_invocation"
            && resolve_local_macro_call(profile, reference, owner, path, semantic_context, graph)
        {
            return true;
        }
    }
    let Some(owner) = owner else {
        return false;
    };
    let Some((receiver, member)) = reference.expression.split_once('.') else {
        return false;
    };
    if reference
        .receiver_hint
        .as_ref()
        .is_some_and(|hint| matches!(hint, ReceiverHint::CallResult { .. }))
        || member.contains(['.', '(', ')'])
    {
        return false;
    }
    let flow_trait_object = value_flow
        .lookup(owner, receiver, reference.position())
        .and_then(extract_flow_trait_object);
    let param_dyn_trait = owner
        .parameter_type(receiver)
        .and_then(extract_dyn_trait_name);
    if param_dyn_trait.is_none() && flow_trait_object.is_none() {
        return false;
    }

    let trait_node = flow_trait_object.or_else(|| {
        let trait_name = param_dyn_trait?;
        match semantic_context.resolve_symbol(
            owner,
            trait_name,
            reference.position(),
            crate::linker::value_flow::SymbolRole::Type,
        ) {
            crate::linker::value_flow::Symbol::Type(
                crate::linker::value_flow::TypeTarget::Local(node),
            ) if node.kind == crate::models::tags::NodeKind::Trait => Some(node),
            _ => None,
        }
    });
    let dispatched =
        trait_node.and_then(|trait_node| semantic_context.dynamic_dispatch(trait_node, member));
    let bounded_resolved = dispatched.as_ref().is_some_and(|(_, implementors)| {
        !implementors.is_empty()
            && implementors.len() <= crate::linker::value_flow::types::MAX_CANDIDATE_BRANCH_JOINS
    });
    graph.push_coverage(
        path,
        reference.line,
        "trait_object_dispatch",
        if bounded_resolved {
            "resolved"
        } else {
            "unresolved"
        },
        format!(
            "analysis gap: Rust trait-object call through {} may dispatch to multiple implementations; concrete runtime target is unknown",
            receiver
        ),
    );
    if let Some((declaration, implementors)) = dispatched {
        graph.reference_edge(
            path,
            reference,
            declaration.id.clone(),
            crate::models::tags::EdgeKind::Calls,
            crate::models::tags::EdgeConfidence::Inferred,
        );
        for target in implementors {
            graph.reference_edge(
                path,
                reference,
                target.id.clone(),
                crate::models::tags::EdgeKind::PossibleCalls,
                crate::models::tags::EdgeConfidence::Possible,
            );
        }
    }
    true
}

fn extract_dyn_trait_name(ty: &str) -> Option<&str> {
    let mut s = ty.trim();
    loop {
        if let Some(rest) = s.strip_prefix('&') {
            s = rest.trim_start();
            if s.starts_with('\'') {
                s = s.split_once(char::is_whitespace)?.1.trim_start();
            }
            s = s.strip_prefix("mut ").unwrap_or(s).trim_start();
            continue;
        }
        if let Some(inner) = s.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
            s = inner.trim();
            continue;
        }
        let mut unwrapped = None;
        for wrapper in ["Box", "Arc", "Rc", "Pin"] {
            if let Some(rest) = s.strip_prefix(wrapper).map(str::trim_start) {
                if let Some(inner) = rest.strip_prefix('<').and_then(|r| r.strip_suffix('>')) {
                    unwrapped = Some(inner.trim());
                    break;
                }
            }
        }
        if let Some(inner) = unwrapped {
            s = inner;
            continue;
        }
        break;
    }
    let rest = s
        .strip_prefix("dyn")
        .filter(|rest| rest.starts_with(char::is_whitespace))?
        .trim_start();
    let mut depth = 0usize;
    let mut end_idx = rest.len();
    for (idx, ch) in rest.char_indices() {
        match ch {
            '<' | '(' => depth += 1,
            '>' | ')' => {
                if depth == 0 {
                    end_idx = idx;
                    break;
                }
                depth -= 1;
            }
            '+' if depth == 0 => {
                end_idx = idx;
                break;
            }
            _ if ch.is_whitespace() && depth == 0 => {
                end_idx = idx;
                break;
            }
            _ => {}
        }
    }
    let candidate = rest[..end_idx].trim();
    (!candidate.is_empty()).then_some(candidate)
}

pub(in crate::linker) fn macro_analysis_gap(
    profile: Option<&dyn LanguageProfile>,
    reference: &Reference,
    candidates: &[&Node],
    path: &str,
    graph: &mut CompactGraph,
) {
    if reference.kind != "calls"
        || !profile.is_some_and(|profile| profile.id() == "rust")
        || !candidates
            .iter()
            .any(|candidate| candidate.kind == crate::models::tags::NodeKind::Macro)
        || candidates.iter().any(|candidate| {
            candidate.kind == crate::models::tags::NodeKind::Macro
                && candidate
                    .detail_entry(crate::models::details::NodeDetailKey::RUST_MACRO_PROJECTED)
                    == true
        })
    {
        return;
    }
    graph.push_coverage(
        path,
        reference.line,
        "macro_expansion_not_analyzed",
        "unresolved",
        format!(
            "analysis gap: Rust macro invocation {} is linked to its declaration, but its expansion is not analyzed",
            reference.expression
        ),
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
    let raw = implementation
        .name
        .split('<')
        .next()
        .unwrap_or(&implementation.name)
        .trim();
    let clean: std::borrow::Cow<'_, str> = if raw.contains("::") {
        std::borrow::Cow::Owned(raw.replace("::", "."))
    } else {
        std::borrow::Cow::Borrowed(raw)
    };
    let (head, rest) = clean.split_once('.').unwrap_or((clean.as_ref(), ""));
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
            .get(clean.as_ref())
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
