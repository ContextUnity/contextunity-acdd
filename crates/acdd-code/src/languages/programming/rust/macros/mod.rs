//! `macro_rules!` item projection: per-file extraction persists templates and unresolved
//! module-level invocations; `project_cross_module_macros` resolves them across crates pre-link.
//! `index` resolves macro paths to definitions; known library macros are classified in `library`
//! from `declarative_macros.toml`.

pub(in crate::languages::programming::rust) mod attributes;
pub(in crate::languages::programming::rust) mod derives;
mod expansion;
mod index;
pub(crate) mod library;
pub(in crate::languages::programming::rust) mod templates;
pub(in crate::languages::programming::rust) mod tokens;

use self::derives::{
    push_synthetic_constant, push_synthetic_method, synthesize_derive_methods, SyntheticOwner,
};
use self::expansion::{expand, Expanded};
use self::index::{MacroIndex, TLS};
use self::templates::{
    collect_templates, is_plain_ident, parse_macro_definition, FileTemplates, MacroItemKind,
    PendingInvocation,
};
use self::tokens::{extract_invocation_target_path, Tok};
use crate::ast::syntax::text;
use crate::languages::types::SyntaxContext;
use crate::models::details::NodeDetailKey;
use crate::models::node_id::NodeId;
use crate::models::tags::{LanguageId, NodeKind};
use crate::models::{Edge, Facts, Node, ReceiverHint};
use crate::semantic::typed_facts::TypedFacts;
use serde::Deserialize;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use tree_sitter::Node as TsNode;

/// `ReceiverHint::CallResult` member stamped on a macro invocation's call reference once its
/// expansion completed, so the linker reports `macro_expansion_not_analyzed` for every other one.
pub(crate) const EXPANDED_MACRO_MEMBER: &str = "expanded";
pub(crate) const MACRO_INVOCATION_CALLEE: &str = "macro_invocation";

thread_local! {
    static FILE_MACRO_TEMPLATES: RefCell<Option<(usize, FileTemplates)>> =
        const { RefCell::new(None) };
}

pub(super) fn prepare(root: TsNode<'_>, source: &str) {
    let templates = collect_templates(root, source);
    let root_id = root.id();
    FILE_MACRO_TEMPLATES.with(|cell| {
        *cell.borrow_mut() = Some((root_id, templates));
    });
}

pub(super) fn clear() {
    FILE_MACRO_TEMPLATES.with(|cell| {
        *cell.borrow_mut() = None;
    });
}

/// Persists on the macro node declared at `ctx` its parsed item template and the traits its
/// transcription implements, so other modules can project and link it.
pub(in crate::languages::programming::rust) fn persist_definition(
    ctx: &SyntaxContext<'_, '_>,
    impl_traits: Vec<String>,
    facts: &mut Facts,
) {
    let line = ctx.line();
    let Some(macro_node) = facts
        .nodes
        .iter_mut()
        .find(|node| node.kind == NodeKind::Macro && node.line == line)
    else {
        return;
    };
    if let Some(template) = parse_macro_definition(ctx.node, ctx.source) {
        macro_node.set_detail(
            NodeDetailKey::RUST_MACRO_TEMPLATE,
            serde_json::to_value(template).expect("macro template serializes"),
        );
    }
    if !impl_traits.is_empty() {
        macro_node.set_detail(NodeDetailKey::RUST_MACRO_IMPL_TRAITS, json!(impl_traits));
    }
}

fn push_owner_entry(facts: &mut Facts, owner_id: &str, key: &'static str, entry: Value) {
    if let Some(owner) = facts.nodes.iter_mut().find(|node| node.id == owner_id) {
        let list = owner.detail_entry_mut(key);
        if !list.is_array() {
            *list = json!([]);
        }
        if let Some(entries) = list.as_array_mut() {
            entries.push(entry);
        }
    }
}

/// Node identity `(id, qualname, kind)` of an item a macro declares in module `owner` at `line`.
type ItemIdentity = (String, String, NodeKind);

fn generated_item_identity(owner: &Node, kind: NodeKind, name: &str, line: usize) -> ItemIdentity {
    let id = NodeId::new("rs", &owner.path, line, name).to_string();
    (id, format!("{}.{name}", owner.qualname), kind)
}

/// Whether a node in `facts` or an identity already `planned` shares the id, or the qualname and
/// kind, of `identity`.
fn identity_taken(facts: &Facts, planned: &[ItemIdentity], identity: &ItemIdentity) -> bool {
    let existing = facts.nodes.iter();
    let existing = existing.map(|node| (&node.id, &node.qualname, &node.kind));
    let mut all = existing.chain(
        planned
            .iter()
            .map(|(id, qualname, kind)| (id, qualname, kind)),
    );
    all.any(|(id, qualname, kind)| {
        *id == identity.0 || (*qualname == identity.1 && *kind == identity.2)
    })
}

/// Adds a macro-declared item contained by module `owner` unless a node with its identity exists.
fn push_generated_item(
    facts: &mut Facts,
    owner: &Node,
    kind: NodeKind,
    (name, is_public): (&str, bool),
    span: (usize, usize),
) {
    let identity = generated_item_identity(owner, kind, name, span.0);
    if !identity_taken(facts, &[], &identity) {
        insert_generated_item(facts, owner, identity, (name, is_public), span);
    }
}

/// Inserts an item whose `identity` is known to be free, returning a copy of its node.
fn insert_generated_item(
    facts: &mut Facts,
    owner: &Node,
    (id, qualname, kind): ItemIdentity,
    (name, is_public): (&str, bool),
    (line, end_line): (usize, usize),
) -> Node {
    let node = Node {
        native_semantic: None,
        id,
        kind,
        name: name.to_owned(),
        qualname,
        path: owner.path.clone(),
        line,
        end_line,
        is_test: owner.is_test,
        language: LanguageId::Rust,
        generated: true,
        details: json!({
            "is_public": is_public,
            "rust_macro_generated": true,
        }),
    };
    facts.push_node(node.clone());
    facts.push_edge(Edge {
        src: owner.id.clone(),
        dst: node.id.clone(),
        kind: "contains".into(),
        path: owner.path.clone(),
        line,
        evidence: "macro_rules".into(),
        confidence: "exact".into(),
        in_loop: false,
    });
    node
}

/// Synthetic-member owner for type `node`, with members placed at the invocation `span`.
fn member_owner(node: &Node, (line, end_line): (usize, usize)) -> SyntheticOwner<'_> {
    SyntheticOwner {
        id: &node.id,
        qualname: &node.qualname,
        name: &node.name,
        path: &node.path,
        line,
        end_line,
        is_public: node.detail_bool(NodeDetailKey::IS_PUBLIC) == Some(true),
        is_test: node.is_test,
    }
}

/// What one expansion projects: new items with their identities, and impl-only parts whose members
/// attach to a unique existing `struct`/`enum` of the invoking module.
struct ExpansionPlan<'e, 't> {
    new_items: Vec<(&'e Expanded<'t>, ItemIdentity)>,
    existing_impls: Vec<(&'e Expanded<'t>, Node)>,
}

/// Whether `part` is impl-only and its expansion generates no same-named `struct`/`enum` for it.
fn extends_existing(expanded: &[Expanded<'_>], part: &Expanded<'_>) -> bool {
    part.item.kind == MacroItemKind::Impl
        && !expanded.iter().any(|item| {
            let nominal = matches!(item.item.kind, MacroItemKind::Struct | MacroItemKind::Enum);
            nominal && item.name == part.name
        })
}

/// Preflight of [`project_expansion`], mutating nothing: `None` unless the expansion is non-empty,
/// every impl-only part attaches to a sibling new `struct`/`enum` or exactly one existing
/// same-module type, and no new identity collides with an existing node or another planned item.
fn plan_expansion<'e, 't>(
    expanded: &'e [Expanded<'t>],
    owner: &Node,
    line: usize,
    facts: &Facts,
) -> Option<ExpansionPlan<'e, 't>> {
    let (mut impls, items): (Vec<_>, Vec<_>) =
        (expanded.iter()).partition(|part| part.item.kind == MacroItemKind::Impl);
    impls.retain(|part| extends_existing(expanded, part));
    let mut existing_impls = Vec::new();
    for part in impls {
        let qualname = format!("{}.{}", owner.qualname, part.name);
        let mut targets = facts.nodes.iter().filter(|node| {
            node.qualname == qualname && matches!(node.kind, NodeKind::Struct | NodeKind::Enum)
        });
        let target = targets.next()?;
        targets.next().is_none().then_some(())?;
        existing_impls.push((part, target.clone()));
    }
    let mut planned: Vec<ItemIdentity> = Vec::new();
    for generated in &items {
        let kind = match generated.item.kind {
            MacroItemKind::Struct => NodeKind::Struct,
            MacroItemKind::Enum => NodeKind::Enum,
            MacroItemKind::Function | MacroItemKind::Impl => NodeKind::Function,
        };
        let identity = generated_item_identity(owner, kind, &generated.name, line);
        if identity_taken(facts, &planned, &identity) {
            return None;
        }
        planned.push(identity);
    }
    let new_items = items.into_iter().zip(planned).collect();
    (!expanded.is_empty()).then_some(ExpansionPlan {
        new_items,
        existing_impls,
    })
}

/// Projects the consts, methods, `FromStr`, and derived methods `parts` declare onto `owner`.
fn project_impl_members<'p, 't: 'p>(
    facts: &mut Facts,
    owner: &SyntheticOwner<'_>,
    parts: impl Iterator<Item = &'p Expanded<'t>>,
) {
    let from_str = ("from_str", true, owner.is_public, Some("Result<Self>"));
    for part in parts {
        for c in &part.item.consts {
            let is_public = c.visibility.resolve(part.public);
            push_synthetic_constant(facts, owner, &c.name, is_public, false);
        }
        let methods = part.item.methods.iter().map(|method| {
            let is_public = method.visibility.resolve(part.public);
            let returns = method.synth_return.as_deref();
            (method.name.as_str(), method.is_static, is_public, returns)
        });
        let methods = methods.chain(part.item.has_from_str.then_some(from_str));
        for (name, is_static, is_public, ret) in methods {
            push_synthetic_method(facts, owner, name, is_static, is_public, ret, None);
        }
        synthesize_derive_methods(owner, &part.item.derives, facts);
    }
}

/// Projects the items one completed invocation expands to, owned by `owner`; impl-only arms attach
/// their members to the same-named generated item or existing type. Shared by file-local extraction
/// and the pre-link pass. Commits only a full [`plan_expansion`], so an expansion projects whole or
/// not at all; returns whether it projected.
fn project_expansion(
    expanded: &[Expanded<'_>],
    owner: &Node,
    span: (usize, usize),
    facts: &mut Facts,
) -> bool {
    let Some(plan) = plan_expansion(expanded, owner, span.0, facts) else {
        return false;
    };
    for (generated, identity) in plan.new_items {
        let (is_fn, named) = (identity.2 == NodeKind::Function, generated.name.as_str());
        let item_public = generated.item.visibility.resolve(generated.public);
        let item = insert_generated_item(facts, owner, identity, (named, item_public), span);
        if is_fn {
            continue;
        }
        let synth_owner = member_owner(&item, span);
        for variant in &generated.variants {
            push_synthetic_constant(facts, &synth_owner, variant, item_public, true);
        }
        let impls = expanded
            .iter()
            .filter(|part| part.item.kind == MacroItemKind::Impl && part.name == generated.name);
        project_impl_members(facts, &synth_owner, std::iter::once(generated).chain(impls));
    }
    for (part, target) in &plan.existing_impls {
        project_impl_members(facts, &member_owner(target, span), std::iter::once(*part));
    }
    true
}

/// `std::thread_local! { [pub] static NAME: T = …; }` declares addressable module-level statics.
fn project_thread_locals(
    ctx: &SyntaxContext<'_, '_>,
    owner: &Node,
    args: TsNode<'_>,
    facts: &mut Facts,
) {
    let mut cursor = args.walk();
    let children: Vec<_> = args.children(&mut cursor).collect();
    for (index, keyword) in children.iter().enumerate() {
        let Some(name) = children.get(index + 1).filter(|name| {
            text(*keyword, ctx.source) == "static" && is_plain_ident(text(**name, ctx.source))
        }) else {
            continue;
        };
        let is_public = index > 0 && text(children[index - 1], ctx.source) == "pub";
        let line = name.start_position().row + ctx.offset + 1;
        let name = text(*name, ctx.source);
        push_generated_item(
            facts,
            owner,
            NodeKind::Constant,
            (name, is_public),
            (line, line),
        );
    }
}

/// `[pub] static NAME` declarations in bare `thread_local!` arguments, as `(public, name)`.
fn thread_local_statics(args: &[Tok]) -> impl Iterator<Item = (bool, &str)> {
    let leaf = |index: usize| match args.get(index) {
        Some(Tok::Leaf(tok)) => tok.as_str(),
        _ => "",
    };
    let statics =
        (0..args.len()).filter(move |&i| leaf(i) == "static" && is_plain_ident(leaf(i + 1)));
    statics.map(move |i| (i > 0 && leaf(i - 1) == "pub", leaf(i + 1)))
}

/// Projects an invocation from file-local definitions, or records it as pending for the pre-link
/// pass; returns whether it expanded completely here.
pub(super) fn project_macro_invocation(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) -> bool {
    let Some(owner) = facts
        .nodes
        .iter()
        .find(|node| node.id == ctx.owner)
        .filter(|node| matches!(node.kind.as_str(), "module" | "module_declaration"))
        .cloned()
    else {
        return false;
    };
    let Some(macro_node) = ctx.node.child_by_field_name("macro") else {
        return false;
    };
    let macro_raw = text(macro_node, ctx.source).trim();
    let Some(args_tree) = ctx
        .node
        .children(&mut ctx.node.walk())
        .find(|child| child.kind() == "token_tree")
    else {
        return false;
    };
    // A bare `thread_local!` may name a workspace macro, so it reaches the pre-link pass as pending.
    if macro_raw.trim_start_matches("::") == "std::thread_local" {
        project_thread_locals(ctx, &owner, args_tree, facts);
        return false;
    }
    let args = tokens::macro_tokens(args_tree, ctx.source);
    let (line, column) = (ctx.line(), ctx.node.start_position().column);
    let span = (line, ctx.node.end_position().row + ctx.offset + 1);
    // `None`: no file-local definition (qualified paths never use one) or an expansion extending an
    // existing type, which the pre-link pass resolves against the module's complete facts;
    // `Some(None)`: an opaque, ambiguous, unmatched or partial local expansion, or bad arguments;
    // `Some(Some(deferred))`: expanded, deferred when a nested macro is not file-local so the
    // pre-link pass expands it. Textual scope makes a file-local definition win over imports.
    let local = FILE_MACRO_TEMPLATES.with(|cell| {
        let cell = cell.borrow();
        let templates = &cell.as_ref()?.1;
        let template = templates.get(macro_raw)?.as_ref();
        let lookup = |path: &str| templates.get(path)?.as_ref();
        let mut expanded = Vec::new();
        let outcome = template
            .zip(args.as_ref())
            .and_then(|(template, args)| expand(template, args, &lookup, &mut expanded));
        let extends = (expanded.iter()).any(|part| extends_existing(&expanded, part));
        match outcome {
            Some(false) => Some(Some(true)),
            Some(true) if extends => None,
            Some(true) => Some(project_expansion(&expanded, &owner, span, facts).then(|| {
                let entry = json!([line, column, macro_raw]);
                push_owner_entry(facts, ctx.owner, NodeDetailKey::RUST_MACRO_PROJECTED, entry);
                false
            })),
            None => Some(None),
        }
    });
    match local {
        Some(Some(false)) => return true,
        Some(Some(true)) => {}
        // Trait impls an unexpanded or existing-type invocation declares attach to its target type.
        _ => {
            if let Some(target_name) = extract_invocation_target_path(args_tree, ctx.source) {
                let key = NodeDetailKey::RUST_MACRO_TYPE_INVOCATIONS;
                push_owner_entry(facts, ctx.owner, key, json!([macro_raw, target_name]));
            }
            if local.is_some() {
                return false;
            }
        }
    }
    let Some(args) = args else {
        return false;
    };
    let pending = PendingInvocation {
        macro_path: macro_raw.to_owned(),
        args,
        line,
        column,
        end_line: span.1,
    };
    let entry = serde_json::to_value(pending).expect("pending macro invocation serializes");
    let key = NodeDetailKey::RUST_PENDING_MACRO_INVOCATIONS;
    push_owner_entry(facts, ctx.owner, key, entry);
    false
}

/// Invocation positions `(module, line, column, macro path)`.
type Positions = BTreeSet<(String, usize, usize, String)>;

/// Stamps the call reference of every invocation in `completed` as an expanded macro and clears
/// stale stamps; returns whether any stamp changed.
fn stamp_expanded_invocations(facts: &mut Facts, completed: &Positions) -> bool {
    let mut changed = false;
    for reference in facts.references_mut() {
        let stamped = match &reference.receiver_hint {
            Some(ReceiverHint::CallResult { callee, member })
                if callee == MACRO_INVOCATION_CALLEE =>
            {
                member == EXPANDED_MACRO_MEMBER
            }
            _ => continue,
        };
        let key = (
            reference.source.clone(),
            reference.line,
            reference.column,
            reference.expression.clone(),
        );
        let expanded = completed.contains(&key);
        if expanded != stamped {
            let member = if expanded { EXPANDED_MACRO_MEMBER } else { "" };
            reference.set_receiver_hint(ReceiverHint::CallResult {
                callee: MACRO_INVOCATION_CALLEE.to_owned(),
                member: member.to_owned(),
            });
            changed = true;
        }
    }
    changed
}

/// Persisted per-module records: pending invocations with their module, and file-local completed
/// positions. Unreadable records decode as empty, so they project nothing.
fn invocation_records(facts: &Facts) -> (Vec<(Node, PendingInvocation)>, Positions) {
    let (mut pending, mut completed) = (Vec::new(), Positions::new());
    for owner in facts
        .nodes
        .iter()
        .filter(|node| matches!(node.kind, NodeKind::Module | NodeKind::ModuleDeclaration))
    {
        let records = |key| owner.detail_get(key).unwrap_or(&Value::Null);
        let local = Vec::<(usize, usize, String)>::deserialize(records(
            NodeDetailKey::RUST_MACRO_PROJECTED,
        ));
        completed.extend(
            local
                .unwrap_or_default()
                .into_iter()
                .map(|(line, column, macro_path)| (owner.id.clone(), line, column, macro_path)),
        );
        let entries = Vec::<PendingInvocation>::deserialize(records(
            NodeDetailKey::RUST_PENDING_MACRO_INVOCATIONS,
        ));
        let entries = entries.unwrap_or_default().into_iter();
        pending.extend(entries.map(|entry| (owner.clone(), entry)));
    }
    (pending, completed)
}

/// Removes the nodes earlier passes projected (marked `rust_macro_projected`) and their edges.
fn strip_projected(facts: &mut Facts) -> (Vec<Node>, Vec<Edge>) {
    let nodes: Vec<Node> = facts
        .nodes
        .extract_if(.., |node| {
            node.generated && node.detail_entry(NodeDetailKey::RUST_MACRO_PROJECTED) == true
        })
        .collect();
    let ids: HashSet<&str> = nodes.iter().map(|node| node.id.as_str()).collect();
    let edges = facts
        .edges
        .extract_if(.., |edge| {
            ids.contains(edge.src.as_str()) || ids.contains(edge.dst.as_str())
        })
        .collect();
    (nodes, edges)
}

/// Re-projects one file's pending invocations; returns whether its projected nodes, edges, or
/// stamps changed. Extraction already stamped file-local expansions, so a file without pending
/// invocations cannot change.
fn project_file_macros(index: &MacroIndex, path: &str, facts: &mut Facts) -> bool {
    let (pending, mut completed) = invocation_records(facts);
    if pending.is_empty() {
        return false;
    }
    let (stripped_nodes, stripped_edges) = strip_projected(facts);
    let (nodes_before, edges_before) = (facts.nodes.len(), facts.edges.len());
    for (owner, entry) in &pending {
        let span = (entry.line, entry.end_line);
        let scope = (&*facts, owner.id.as_str());
        if entry.macro_path == TLS {
            let shadowed = index.shadows_std_thread_local(path, scope);
            for (public, name) in thread_local_statics(&entry.args).filter(|_| !shadowed) {
                push_generated_item(facts, owner, NodeKind::Constant, (name, public), span);
            }
            continue;
        }
        let mut expanded = Vec::new();
        let lookup = |nested: &str| index.resolve(path, scope, nested).flatten();
        let outcome = (index.resolve(path, scope, &entry.macro_path).flatten())
            .and_then(|template| expand(template, &entry.args, &lookup, &mut expanded));
        if outcome == Some(true) && project_expansion(&expanded, owner, span, facts) {
            let macro_path = entry.macro_path.clone();
            completed.insert((owner.id.clone(), entry.line, entry.column, macro_path));
        }
    }
    for node in &mut facts.nodes_mut()[nodes_before..] {
        node.set_detail(NodeDetailKey::RUST_MACRO_PROJECTED, json!(true));
    }
    let stamps_changed = stamp_expanded_invocations(facts, &completed);
    stamps_changed
        || json!([stripped_nodes, stripped_edges])
            != json!([&facts.nodes[nodes_before..], &facts.edges[edges_before..]])
}

/// Projects `macro_rules!` items invoked across modules and workspace crates into the invoking
/// file's facts before linking, so linker, persistence and Merkle sealing see identical facts on cold
/// and delta builds. Only files accepted by `in_scope` (complete macro context) are re-projected,
/// after stripping exactly the nodes and edges earlier passes projected (marked
/// `rust_macro_projected`), so the pass is idempotent. Resolution fails closed: only a single
/// visible template projects, only fully represented expansions project, and nested invocations
/// resolve from the invoking module. Every completed invocation, file-local or cross-module, is
/// stamped on its call reference. Returns the files whose projected nodes, edges, or stamps changed.
pub(crate) fn project_cross_module_macros(
    all: &mut BTreeMap<String, TypedFacts>,
    in_scope: &dyn Fn(&str) -> bool,
) -> BTreeSet<String> {
    let index = MacroIndex::collect(all);
    let mut changed = BTreeSet::new();
    for (path, typed) in all.iter_mut().filter(|(path, _)| in_scope(path)) {
        if project_file_macros(&index, path, &mut typed.facts) {
            changed.insert(path.clone());
        }
    }
    changed
}
