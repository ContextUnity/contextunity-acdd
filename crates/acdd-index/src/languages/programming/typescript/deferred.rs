//! Per-file deferred identifier and member candidates and JavaScript prototype aliases, recorded
//! during the mutation walk and resolved once the whole file is known.
use super::prototypes::prototype_target;
use super::value_flow;
use crate::ast::relations;
use crate::ast::syntax::{text, Syntax};
use crate::languages::types::SyntaxContext;
use crate::models::{Facts, Node, ReceiverHint, Reference};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct TsCandidate {
    source: String,
    expression: String,
    line: usize,
    column: usize,
    is_member: bool,
}

#[derive(Default)]
struct JsPrototypeAlias {
    owner: String,
    member: String,
    implementation: String,
    line: usize,
    column: usize,
}

#[derive(Default)]
struct TypeScriptScratch {
    path: String,
    candidates: Vec<TsCandidate>,
    assigned: std::collections::HashSet<String>,
    assignment_overflow: bool,
    writes: std::collections::HashMap<String, u64>,
    write_overflow: bool,
    aliases: Vec<JsPrototypeAlias>,
    alias_overflow: bool,
}

impl TypeScriptScratch {
    fn reset(&mut self) {
        self.candidates.clear();
        self.assigned.clear();
        self.assignment_overflow = false;
        self.writes.clear();
        self.write_overflow = false;
        self.aliases.clear();
        self.alias_overflow = false;
    }
}

thread_local! {
    static TS_SCRATCH: std::cell::RefCell<TypeScriptScratch> = std::cell::RefCell::new(TypeScriptScratch::default());
}

/// Starts the scratch for the file at `path`, discarding state recorded for a different file.
pub(super) fn reset_for_file(path: &str) {
    TS_SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        if scratch.path != path {
            scratch.reset();
            scratch.path.clear();
            scratch.path.push_str(path);
        }
    });
}

/// Resolves the file's deferred candidates and, for JavaScript, its prototype aliases.
pub(super) fn finish(facts: &mut Facts, javascript: bool) {
    let candidates = TS_SCRATCH.with(|s| std::mem::take(&mut s.borrow_mut().candidates));
    finish_ts_identifier_candidates(facts, candidates);
    if javascript {
        finish_js_prototypes(facts);
    }
}

fn finish_ts_identifier_candidates(facts: &mut Facts, candidates: Vec<TsCandidate>) {
    if candidates.is_empty() {
        return;
    }
    let enums: HashSet<&str> = facts
        .nodes
        .iter()
        .filter(|node| node.kind == crate::models::tags::NodeKind::Enum)
        .map(|node| node.name.as_str())
        .collect();
    let imports: HashSet<String> = facts
        .references
        .iter()
        .filter(|reference| reference.kind == "imports")
        .filter_map(|reference| reference.alias.clone())
        .collect();
    let type_imports: HashSet<String> = facts
        .references
        .iter()
        .filter(|reference| {
            reference.kind == "imports"
                && matches!(
                    reference.receiver_hint.as_ref(),
                    Some(ReceiverHint::TypeOnlyImport)
                )
        })
        .filter_map(|reference| reference.alias.clone())
        .collect();
    let bindings: HashMap<&str, HashSet<&str>> = facts
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.binding_names().collect()))
        .collect();
    let mut added = Vec::new();
    for candidate in candidates {
        let Some(local_names) = bindings.get(candidate.source.as_str()) else {
            continue;
        };
        if !candidate.is_member {
            if type_imports.contains(&candidate.expression) {
                added.push(Reference::plain(
                    candidate.source,
                    candidate.expression,
                    "references",
                    candidate.line,
                    candidate.column,
                    Some(ReceiverHint::TypeOnlyImport),
                ));
            }
            continue;
        }
        let Some((receiver, _)) = candidate.expression.split_once('.') else {
            continue;
        };
        if enums.contains(receiver)
            || imports.contains(receiver)
            || local_names.contains(receiver)
            || matches!(
                receiver,
                "navigator" | "location" | "history" | "performance" | "crypto"
            )
        {
            let hint = type_imports
                .contains(receiver)
                .then_some(ReceiverHint::TypeOnlyImport);
            added.push(Reference::plain(
                candidate.source,
                candidate.expression,
                "references",
                candidate.line,
                candidate.column,
                hint,
            ));
        }
    }
    for reference in added {
        facts.push_reference(reference);
    }
}

fn class_declared_after_method(constructor: &Node, method: &Node) -> bool {
    if constructor.kind != crate::models::tags::NodeKind::Class {
        return false;
    }
    let ctor_col = constructor
        .detail_entry(crate::models::details::NodeDetailKey::COLUMN)
        .as_u64()
        .unwrap_or(0);
    let method_col = method
        .detail_entry(crate::models::details::NodeDetailKey::COLUMN)
        .as_u64()
        .unwrap_or(0);
    constructor.line > method.line || (constructor.line == method.line && ctor_col >= method_col)
}

fn collect_valid_prototype_methods(
    nodes: &[Node],
    module_qualname: &str,
    writes: &std::collections::HashMap<String, u64>,
    rebound: &std::collections::HashSet<String>,
    assigned: &std::collections::HashSet<String>,
    direct_constructors: &std::collections::HashMap<&str, Vec<&Node>>,
    found: &mut PrototypeFindings,
) {
    for method in nodes
        .iter()
        .filter(|node| *node.detail_entry(crate::models::details::NodeDetailKey::PROTOTYPE) == true)
    {
        let Some(owner) = method
            .detail_entry(crate::models::details::NodeDetailKey::RECEIVER_TYPE)
            .as_str()
        else {
            continue;
        };
        let key = format!("{owner}.{}", method.name);
        if writes.get(key.as_str()).copied() != Some(1)
            || rebound.contains(owner)
            || assigned.contains(owner)
        {
            continue;
        }
        let qualname = format!("{module_qualname}.{owner}");
        let Some([constructor]) = direct_constructors
            .get(qualname.as_str())
            .map(Vec::as_slice)
        else {
            continue;
        };
        if class_declared_after_method(constructor, method) {
            continue;
        }
        found.methods.insert(method.id.clone());
        if constructor.kind == crate::models::tags::NodeKind::Function {
            found.constructor_ids.insert(constructor.id.clone());
        }
    }
}

fn mark_prototype_lexical_this(
    node: &mut Node,
    parents: &std::collections::HashMap<String, String>,
    valid_methods: &std::collections::HashMap<String, String>,
) {
    if node.kind != crate::models::tags::NodeKind::Function
        || *node.detail_entry(crate::models::details::NodeDetailKey::RECEIVER_NAME) != "this"
    {
        return;
    }
    let receiver = node
        .detail_entry(crate::models::details::NodeDetailKey::RECEIVER_TYPE)
        .as_str();
    let mut ancestor = node.id.as_str();
    for _ in 0..16 {
        let Some(parent) = parents.get(ancestor).map(String::as_str) else {
            break;
        };
        if valid_methods
            .get(parent)
            .is_some_and(|owner| Some(owner.as_str()) == receiver)
        {
            node.set_detail(
                crate::models::details::NodeDetailKey::PROTOTYPE_LEXICAL_THIS,
                serde_json::json!(true),
            );
            break;
        }
        ancestor = parent;
    }
}

fn apply_prototype_findings(
    facts: &mut Facts,
    found: &PrototypeFindings,
    parents: &std::collections::HashMap<String, String>,
    valid_methods: &std::collections::HashMap<String, String>,
) {
    for node in facts.nodes_mut() {
        if let Some((_, owner, member, line, column)) =
            found.valid_aliases.iter().find(|(id, ..)| *id == node.id)
        {
            node.set_detail(
                crate::models::details::NodeDetailKey::PROTOTYPE,
                serde_json::json!(true),
            );
            node.set_detail(
                crate::models::details::NodeDetailKey::PROTOTYPE_MEMBER,
                serde_json::json!(member),
            );
            node.set_detail(
                crate::models::details::NodeDetailKey::RECEIVER_TYPE,
                serde_json::json!(owner),
            );
            node.set_detail(
                crate::models::details::NodeDetailKey::PROTOTYPE_ASSIGNMENT_LINE,
                serde_json::json!(line),
            );
            node.set_detail(
                crate::models::details::NodeDetailKey::PROTOTYPE_ASSIGNMENT_COLUMN,
                serde_json::json!(column),
            );
        }
        if found.methods.contains(&node.id) {
            node.set_detail(
                crate::models::details::NodeDetailKey::PROTOTYPE_VALID,
                serde_json::json!(true),
            );
        }
        if found.constructor_ids.contains(&node.id) {
            node.set_detail(
                crate::models::details::NodeDetailKey::PROTOTYPE_CONSTRUCTOR,
                serde_json::json!(true),
            );
        }
        mark_prototype_lexical_this(node, parents, valid_methods);
    }
}

fn finish_js_prototypes(facts: &mut Facts) {
    let (writes, write_overflow, prototype_aliases, alias_overflow, assigned, assignment_overflow) =
        TS_SCRATCH.with(|s| {
            let mut b = s.borrow_mut();
            let writes = std::mem::take(&mut b.writes);
            let write_overflow = b.write_overflow;
            let prototype_aliases = std::mem::take(&mut b.aliases);
            let alias_overflow = b.alias_overflow;
            let assigned = std::mem::take(&mut b.assigned);
            let assignment_overflow = b.assignment_overflow;
            b.reset();
            (
                writes,
                write_overflow,
                prototype_aliases,
                alias_overflow,
                assigned,
                assignment_overflow,
            )
        });
    if prototype_aliases.is_empty()
        && !facts.nodes.iter().any(|node| {
            *node.detail_entry(crate::models::details::NodeDetailKey::PROTOTYPE) == true
        })
    {
        relations::implicit_fields(facts);
        return;
    }
    let Some(module) = facts
        .nodes
        .iter_mut()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module)
    else {
        return;
    };
    let module_id = module.id.clone();
    let module_qualname = module.qualname.clone();
    let rebound: std::collections::HashSet<String> =
        module.rebinding_names().map(str::to_owned).collect();
    let declarations: std::collections::HashSet<&str> = facts
        .edges
        .iter()
        .filter(|edge| {
            edge.src == module_id
                && edge.kind == "contains"
                && matches!(
                    edge.evidence.as_str(),
                    "class_declaration" | "function_declaration"
                )
        })
        .map(|edge| edge.dst.as_str())
        .collect();
    let mut direct_constructors: std::collections::HashMap<&str, Vec<&Node>> =
        std::collections::HashMap::new();
    for node in facts
        .nodes
        .iter()
        .filter(|node| declarations.contains(node.id.as_str()))
    {
        direct_constructors
            .entry(node.qualname.as_str())
            .or_default()
            .push(node);
    }
    let parents: std::collections::HashMap<String, String> = facts
        .edges
        .iter()
        .filter(|edge| edge.kind == "contains")
        .map(|edge| (edge.dst.clone(), edge.src.clone()))
        .collect();
    let mut found = PrototypeFindings::default();
    if !write_overflow && !assignment_overflow {
        collect_valid_prototype_methods(
            &facts.nodes,
            &module_qualname,
            &writes,
            &rebound,
            &assigned,
            &direct_constructors,
            &mut found,
        );
        if !alias_overflow {
            collect_valid_prototype_aliases(
                &prototype_aliases,
                &module_qualname,
                &writes,
                &rebound,
                &assigned,
                &direct_constructors,
                &mut found,
            );
        }
    }
    let valid_methods: std::collections::HashMap<String, String> = facts
        .nodes
        .iter()
        .filter(|node| found.methods.contains(&node.id))
        .filter_map(|node| {
            node.detail_entry(crate::models::details::NodeDetailKey::RECEIVER_TYPE)
                .as_str()
                .map(|owner| (node.id.clone(), owner.to_owned()))
        })
        .collect();
    apply_prototype_findings(facts, &found, &parents, &valid_methods);
}

/// Prototype methods, constructors, and aliases proven valid for one module.
#[derive(Default)]
struct PrototypeFindings {
    methods: std::collections::HashSet<String>,
    constructor_ids: std::collections::HashSet<String>,
    valid_aliases: Vec<(String, String, String, usize, usize)>,
}

fn collect_valid_prototype_aliases(
    prototype_aliases: &[JsPrototypeAlias],
    module_qualname: &str,
    writes: &std::collections::HashMap<String, u64>,
    rebound: &std::collections::HashSet<String>,
    assigned: &std::collections::HashSet<String>,
    direct_constructors: &std::collections::HashMap<&str, Vec<&Node>>,
    found: &mut PrototypeFindings,
) {
    let mut target_counts = std::collections::HashMap::<&str, usize>::new();
    for alias in prototype_aliases {
        *target_counts
            .entry(alias.implementation.as_str())
            .or_default() += 1;
    }
    for alias in prototype_aliases {
        let key = format!("{}.{}", alias.owner, alias.member);
        if writes.get(key.as_str()).copied() != Some(1)
            || rebound.contains(&alias.owner)
            || assigned.contains(&alias.owner)
            || rebound.contains(&alias.implementation)
            || assigned.contains(&alias.implementation)
            || target_counts.get(alias.implementation.as_str()) != Some(&1)
        {
            continue;
        }
        let owner_qualname = format!("{module_qualname}.{}", alias.owner);
        let implementation_qualname = format!("{module_qualname}.{}", alias.implementation);
        let (Some([constructor]), Some([function])) = (
            direct_constructors
                .get(owner_qualname.as_str())
                .map(Vec::as_slice),
            direct_constructors
                .get(implementation_qualname.as_str())
                .map(Vec::as_slice),
        ) else {
            continue;
        };
        if function.kind != crate::models::tags::NodeKind::Function
            || (
                function.line,
                function
                    .detail_entry(crate::models::details::NodeDetailKey::COLUMN)
                    .as_u64()
                    .unwrap_or(0),
            ) >= (alias.line, alias.column as u64)
            || (
                constructor.line,
                constructor
                    .detail_entry(crate::models::details::NodeDetailKey::COLUMN)
                    .as_u64()
                    .unwrap_or(0),
            ) >= (alias.line, alias.column as u64)
        {
            continue;
        }
        found.methods.insert(function.id.clone());
        if constructor.kind == crate::models::tags::NodeKind::Function {
            found.constructor_ids.insert(constructor.id.clone());
        }
        found.valid_aliases.push((
            function.id.clone(),
            alias.owner.clone(),
            alias.member.clone(),
            alias.line,
            alias.column,
        ));
    }
}

pub(super) fn record_ts_identifier_candidate(ctx: &SyntaxContext<'_, '_>) {
    let runtime_value = ctx.parent().is_some_and(|parent| {
        let pkind = parent.kind();
        (pkind == "variable_declarator" && parent.child_by_field_name("value") == Some(ctx.node))
            || (pkind == "assignment_expression"
                && parent.child_by_field_name("right") == Some(ctx.node))
            || (matches!(pkind, "return_statement" | "arguments" | "array")
                && (0..parent.named_child_count())
                    .any(|index| parent.named_child(index) == Some(ctx.node)))
    });
    if runtime_value {
        TS_SCRATCH.with(|s| {
            s.borrow_mut().candidates.push(TsCandidate {
                source: ctx.owner.into(),
                expression: text(ctx.node, ctx.source).into(),
                line: ctx.line(),
                column: ctx.node.start_position().column,
                is_member: false,
            });
        });
    }
}

pub(super) fn record_ts_member_candidate(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    let (called, write_only) = ctx.parent().map_or((false, false), |parent| {
        let parent_kind = parent.kind();
        (
            parent_kind == "call_expression"
                && parent.child_by_field_name("function") == Some(ctx.node),
            (matches!(
                parent_kind,
                "assignment_expression" | "augmented_assignment_expression"
            ) && parent.child_by_field_name("left") == Some(ctx.node))
                || parent_kind == "update_expression"
                || (parent_kind == "unary_expression"
                    && text(parent, ctx.source).trim_start().starts_with("delete ")),
        )
    });
    if called || write_only {
        return;
    }
    if let Some(hint @ ReceiverHint::TypedCallResult { .. }) =
        value_flow::expressions::computed_member_hint(ctx.node, ctx.source, ctx.offset, true)
    {
        facts.push_reference(Reference::plain(
            ctx.owner,
            text(ctx.node, ctx.source),
            "references",
            ctx.line(),
            ctx.node.start_position().column,
            Some(hint),
        ));
    }
    if let (Some(object), Some(property)) = (
        ctx.node
            .child_by_field_name("object")
            .filter(|object| object.kind() == "identifier"),
        ctx.node
            .child_by_field_name("property")
            .filter(|property| property.kind() == "property_identifier"),
    ) {
        TS_SCRATCH.with(|s| {
            s.borrow_mut().candidates.push(TsCandidate {
                source: ctx.owner.into(),
                expression: format!(
                    "{}.{}",
                    text(object, ctx.source),
                    text(property, ctx.source)
                ),
                line: ctx.line(),
                column: ctx.node.start_position().column,
                is_member: true,
            });
        });
    }
}

fn is_js_mutation_node(node: Syntax<'_>) -> bool {
    matches!(
        node.kind(),
        "assignment_expression" | "augmented_assignment_expression"
    ) || (node.kind() == "unary_expression"
        && node
            .child(0)
            .is_some_and(|operator| operator.kind() == "delete"))
}

fn record_assigned_target(scratch: &mut TypeScriptScratch, left: Syntax<'_>, source: &str) {
    let Some(target) = (left.kind() == "identifier")
        .then(|| text(left, source))
        .or_else(|| direct_prototype_owner(left, source))
    else {
        return;
    };
    if scratch.assigned.contains(target) {
        return;
    }
    if target.len() <= 128 && scratch.assigned.len() < 64 {
        scratch.assigned.insert(target.to_owned());
    } else {
        scratch.assignment_overflow = true;
    }
}

fn record_prototype_write(scratch: &mut TypeScriptScratch, left: Syntax<'_>, source: &str) {
    if scratch.write_overflow {
        return;
    }
    let Some((owner, member)) = prototype_target(left, source) else {
        return;
    };
    let key = format!("{owner}.{member}");
    if let Some(count) = scratch.writes.get_mut(&key) {
        *count = 2;
    } else if scratch.writes.len() < 64 {
        scratch.writes.insert(key, 1);
    } else {
        scratch.writes.clear();
        scratch.write_overflow = true;
    }
}

fn record_prototype_alias(scratch: &mut TypeScriptScratch, ctx: &SyntaxContext<'_, '_>) {
    let Some((owner, member, implementation)) =
        prototype_identifier_assignment(ctx.node, ctx.source)
    else {
        return;
    };
    if scratch.aliases.len() < 64 && owner.len() + member.len() + implementation.len() <= 192 {
        scratch.aliases.push(JsPrototypeAlias {
            owner: owner.to_owned(),
            member: member.to_owned(),
            implementation: implementation.to_owned(),
            line: ctx.line(),
            column: ctx.node.start_position().column,
        });
    } else {
        scratch.alias_overflow = true;
    }
}

pub(super) fn record_js_mutation_target(ctx: &SyntaxContext<'_, '_>, facts: &Facts) {
    if !is_js_mutation_node(ctx.node)
        || !facts
            .nodes
            .first()
            .is_some_and(|node| node.kind == crate::models::tags::NodeKind::Module)
    {
        return;
    }
    let Some(left) = ctx
        .node
        .child_by_field_name("left")
        .or_else(|| ctx.node.child_by_field_name("argument"))
    else {
        return;
    };
    TS_SCRATCH.with(|scratch| {
        let mut s = scratch.borrow_mut();
        record_assigned_target(&mut s, left, ctx.source);
        record_prototype_write(&mut s, left, ctx.source);
        record_prototype_alias(&mut s, ctx);
    });
}

fn direct_prototype_owner<'a>(left: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    if left.kind() != "member_expression" {
        return None;
    }
    let property = left
        .child_by_field_name("property")
        .filter(|property| property.kind() == "property_identifier")?;
    let owner = left
        .child_by_field_name("object")
        .filter(|object| object.kind() == "identifier")?;
    (text(property, source) == "prototype").then(|| text(owner, source))
}

fn prototype_identifier_assignment<'a>(
    node: Syntax<'_>,
    source: &'a str,
) -> Option<(&'a str, &'a str, &'a str)> {
    if node.kind() != "assignment_expression"
        || !node.parent().is_some_and(|parent| {
            parent.kind() == "expression_statement"
                && parent.parent().is_some_and(|root| root.kind() == "program")
        })
        || node
            .child_by_field_name("operator")
            .is_some_and(|operator| text(operator, source) != "=")
    {
        return None;
    }
    let (owner, member) = prototype_target(node.child_by_field_name("left")?, source)?;
    let implementation = node
        .child_by_field_name("right")
        .filter(|right| right.kind() == "identifier")?;
    Some((owner, member, text(implementation, source)))
}
