use super::macro_lookup::resolve_local_macro_call;
use crate::languages::LanguageProfile;
use crate::linker::value_flow::SemanticResolver;
use crate::models::{compact_graph::CompactGraph, Node, ReceiverHint, Reference};
use acdd_core::contracts::facts::UnresolvedReason;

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
        let rest: Vec<&str> = segments.collect();
        return walk_module_scoped_constant(targets.clone(), &rest, semantic_context);
    }
    None
}

fn walk_module_scoped_constant<'a>(
    mut current: Vec<&'a Node>,
    rest: &[&str],
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    for (idx, seg) in rest.iter().enumerate() {
        if idx + 1 == rest.len() {
            return current.iter().find_map(|parent| {
                let q = format!("{}.{seg}", parent.qualname);
                semantic_context
                    .nodes_in_path(&q, &parent.path)
                    .find(|n| n.kind == crate::models::tags::NodeKind::Constant)
            });
        }
        let mut next = Vec::new();
        for parent in current
            .iter()
            .filter(|parent| matches!(parent.kind.as_str(), "module" | "module_declaration"))
        {
            if let Some(crate::linker::semantic_context::Imported::Nodes(sub, _, _)) =
                semantic_context.imported_alias(parent, seg)
            {
                next.extend(sub.iter().copied());
            }
        }
        current = next;
    }
    None
}

/// Whether `name` is an associated constant of the Rust primitive type `ty`.
fn is_primitive_constant(ty: &str, name: &str) -> bool {
    const FLOAT: [&str; 14] = [
        "EPSILON",
        "MIN",
        "MAX",
        "MIN_POSITIVE",
        "INFINITY",
        "NEG_INFINITY",
        "NAN",
        "DIGITS",
        "MANTISSA_DIGITS",
        "RADIX",
        "MIN_EXP",
        "MAX_EXP",
        "MIN_10_EXP",
        "MAX_10_EXP",
    ];
    let constants: &[&str] = match ty {
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128"
        | "usize" => &["MIN", "MAX", "BITS"],
        "f32" | "f64" => &FLOAT,
        "char" => &["MIN", "MAX", "REPLACEMENT_CHARACTER", "UNICODE_VERSION"],
        _ => &[],
    };
    constants.contains(&name)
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
    let head_type = semantic_context.resolve_symbol(
        owner,
        head,
        reference.position(),
        crate::linker::value_flow::SymbolRole::Type,
    );
    if let crate::linker::value_flow::Symbol::Type(crate::linker::value_flow::TypeTarget::Local(
        type_node,
    )) = head_type
    {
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
    } else if reference.kind == "references"
        && is_primitive_constant(head, member)
        && matches!(
            &head_type,
            crate::linker::value_flow::Symbol::Type(crate::linker::value_flow::TypeTarget::Builtin(
                builtin
            )) if builtin == head
        )
    {
        // A primitive associated constant (`usize::MAX`) whose type the site binds to the builtin.
        graph.reference_coverage_reason(
            path,
            reference,
            "external",
            UnresolvedReason::LanguageBuiltin,
            "Rust standard library".into(),
        );
        return true;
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
            .lookup(owner, expr, reference.position(), None)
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
        if let Some(target) = lookup_imported_scope_constant(
            cur_scope,
            expr,
            path,
            reference.position(),
            semantic_context,
        ) {
            return emit_rust_const_match(
                graph,
                path,
                reference,
                target,
                format!("Rust imported constant {}", target.qualname),
            );
        }
        cur_scope = cur_scope.rsplit_once('.').map_or("", |(p, _)| p);
    }
    false
}

fn lookup_imported_scope_constant<'a>(
    cur_scope: &str,
    expr: &str,
    path: &str,
    pos: crate::semantic::types::primitives::SourcePosition,
    semantic_context: &crate::linker::semantic_context::Context<'a>,
) -> Option<&'a Node> {
    let mod_node = semantic_context
        .nodes_in_path(cur_scope, path)
        .find(|n| matches!(n.kind.as_str(), "module" | "module_declaration"))?;
    let crate::linker::semantic_context::Imported::Nodes(targets, import_pos, _) =
        semantic_context.imported_alias(mod_node, expr)?
    else {
        return None;
    };
    if *import_pos > pos {
        return None;
    }
    targets
        .iter()
        .copied()
        .find(|n| n.kind == crate::models::tags::NodeKind::Constant)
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
    if reference.receiver_hint.as_ref().is_some_and(|hint| {
        matches!(
            hint,
            ReceiverHint::CallResult { .. } | ReceiverHint::TypedCallResult { .. }
        )
    }) || member.contains(['.', '(', ')'])
    {
        return false;
    }
    let flow_trait_object = value_flow
        .lookup(owner, receiver, reference.position(), None)
        .and_then(extract_flow_trait_object);
    let param_dyn_trait = owner
        .parameter_types()
        .find_map(|(key, annotation)| (key == receiver).then_some(annotation))
        .and_then(|annotation| extract_dyn_trait_name(&annotation.text));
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
    graph.push_coverage_reason(
        path,
        reference.position(),
        acdd_core::contracts::facts::TRAIT_OBJECT_DISPATCH_MARKER,
        if bounded_resolved {
            "resolved"
        } else {
            "unresolved"
        },
        UnresolvedReason::AnalysisGap,
        receiver,
    );
    if let Some((declaration, implementors)) = dispatched {
        graph.reference_edge(
            path,
            reference,
            declaration.id.clone(),
            crate::models::tags::EdgeKind::Calls,
            crate::models::tags::EdgeConfidence::Inferred,
        );
        // An inherited default body is the declaration the `calls` edge already names.
        for target in implementors
            .iter()
            .filter(|target| target.id != declaration.id)
        {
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

fn unwrap_dyn_wrapper_prefix(ty: &str) -> Option<&str> {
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
        let unwrapped = ["Box", "Arc", "Rc", "Pin"].iter().find_map(|wrapper| {
            s.strip_prefix(wrapper)?
                .trim_start()
                .strip_prefix('<')?
                .strip_suffix('>')
                .map(str::trim)
        });
        if let Some(inner) = unwrapped {
            s = inner;
            continue;
        }
        return Some(s);
    }
}

fn extract_dyn_trait_name(ty: &str) -> Option<&str> {
    let s = unwrap_dyn_wrapper_prefix(ty)?;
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
