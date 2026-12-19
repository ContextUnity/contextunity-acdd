//! `macro_rules!` item projection: per-file extraction persists templates and unresolved
//! module-level invocations; `project_cross_module_macros` resolves them across the crate pre-link.
//! Known library macros are classified from `declarative_macros.toml`.

pub(in crate::languages::programming::rust) mod attributes;
pub(in crate::languages::programming::rust) mod derives;
pub(in crate::languages::programming::rust) mod templates;
pub(in crate::languages::programming::rust) mod tokens;

use self::derives::{
    push_synthetic_constant, push_synthetic_method, synthesize_derive_methods, SyntheticOwner,
};
use self::templates::{
    collect_templates, extract_invocation_name_and_variants, extract_invocation_target_path,
    parse_macro_definition, MacroItemKind, MacroTemplate, PendingInvocation,
};
use crate::ast::syntax::text;
use crate::languages::types::{module_stem, SyntaxContext};
use crate::models::details::{is_macro_use_module, NodeDetailKey};
use crate::models::node_id::NodeId;
use crate::models::tags::{LanguageId, NodeKind};
use crate::models::{Edge, Facts, Node, Reference};
use crate::typed_facts::TypedFacts;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tree_sitter::Node as TsNode;

thread_local! {
    static FILE_MACRO_TEMPLATES: RefCell<Option<(usize, HashMap<String, MacroTemplate>)>> =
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
        macro_node.set_detail(NodeDetailKey::RUST_MACRO_PROJECTED, json!(true));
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

/// Projects the item a `macro_rules!` template generates for one invocation, owned by `owner`.
/// Shared by file-local extraction and the crate-wide pre-link pass; returns whether nodes were added.
fn apply_macro_template_projection(
    template: &MacroTemplate,
    owner: &Node,
    invocation: &PendingInvocation,
    facts: &mut Facts,
) -> bool {
    let item_name = invocation.item_name.as_str();
    let item_public = template.visibility.resolve(invocation.public);
    let item_qualname = format!("{}.{item_name}", owner.qualname);
    let item_kind = match template.kind {
        MacroItemKind::Struct => NodeKind::Struct,
        MacroItemKind::Enum => NodeKind::Enum,
        MacroItemKind::Function => NodeKind::Function,
    };
    if facts
        .nodes
        .iter()
        .any(|node| node.qualname == item_qualname && node.kind == item_kind)
    {
        return false;
    }
    let (line, end_line) = (invocation.line, invocation.end_line);
    let item_id = NodeId::new("rs", &owner.path, line, item_name).to_string();
    if facts.nodes.iter().any(|node| node.id == item_id) {
        return false;
    }
    facts.push_node(Node {
        native_semantic: None,
        id: item_id.clone(),
        kind: item_kind,
        name: item_name.to_owned(),
        qualname: item_qualname.clone(),
        path: owner.path.clone(),
        line,
        end_line,
        is_test: owner.is_test,
        language: LanguageId::Rust,
        generated: true,
        details: json!({
            "is_public": item_public,
            "rust_macro_generated": true,
        }),
    });
    facts.push_edge(Edge {
        src: owner.id.clone(),
        dst: item_id.clone(),
        kind: "contains".into(),
        path: owner.path.clone(),
        line,
        evidence: "macro_rules".into(),
        confidence: "exact".into(),
    });

    if template.kind != MacroItemKind::Function {
        let synth_owner = SyntheticOwner {
            id: &item_id,
            qualname: &item_qualname,
            name: item_name,
            path: &owner.path,
            line,
            end_line,
            is_public: item_public,
            is_test: owner.is_test,
        };
        if template.kind == MacroItemKind::Enum && template.has_variant_repetition {
            for variant in &invocation.variants {
                push_synthetic_constant(facts, &synth_owner, variant, item_public, true);
            }
        }

        for c in &template.consts {
            push_synthetic_constant(
                facts,
                &synth_owner,
                &c.name,
                c.visibility.resolve(invocation.public),
                false,
            );
        }

        for method in &template.methods {
            push_synthetic_method(
                facts,
                &synth_owner,
                &method.name,
                method.is_static,
                method.visibility.resolve(invocation.public),
                method.synth_return.as_deref(),
                None,
            );
        }
        if template.has_from_str {
            push_synthetic_method(
                facts,
                &synth_owner,
                "from_str",
                true,
                item_public,
                Some("Result<Self>"),
                None,
            );
        }
        synthesize_derive_methods(&synth_owner, &template.derives, facts);
    }
    true
}

pub(super) fn project_macro_invocation(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    let Some(owner) = facts
        .nodes
        .iter()
        .find(|node| node.id == ctx.owner)
        .filter(|node| matches!(node.kind.as_str(), "module" | "module_declaration"))
        .cloned()
    else {
        return;
    };
    let Some(macro_node) = ctx.node.child_by_field_name("macro") else {
        return;
    };
    let macro_raw = text(macro_node, ctx.source).trim();
    let macro_name = macro_raw.rsplit("::").next().unwrap_or(macro_raw);
    let template: Option<MacroTemplate> = FILE_MACRO_TEMPLATES.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|(_, map)| map.get(macro_name).cloned())
    });
    let Some(args_tree) = ctx
        .node
        .children(&mut ctx.node.walk())
        .find(|child| child.kind() == "token_tree")
    else {
        return;
    };
    let invocation = extract_invocation_name_and_variants(args_tree, ctx.source, true).map(
        |(item_name, public, variants)| PendingInvocation {
            macro_path: macro_raw.to_owned(),
            item_name,
            public,
            variants,
            line: ctx.line(),
            end_line: ctx.node.end_position().row + ctx.offset + 1,
        },
    );
    let Some(template) = template else {
        if let Some(target_name) = extract_invocation_target_path(args_tree, ctx.source) {
            let key = NodeDetailKey::RUST_MACRO_TYPE_INVOCATIONS;
            push_owner_entry(facts, ctx.owner, key, json!([macro_raw, target_name]));
        }
        if let Some(pending) = invocation {
            let entry = serde_json::to_value(pending).expect("pending macro invocation serializes");
            push_owner_entry(
                facts,
                ctx.owner,
                NodeDetailKey::RUST_PENDING_MACRO_INVOCATIONS,
                entry,
            );
        }
        return;
    };
    if invocation.is_some_and(|invocation| {
        apply_macro_template_projection(&template, &owner, &invocation, facts)
    }) {
        if let Some(macro_def) = facts
            .nodes
            .iter_mut()
            .find(|node| node.kind == NodeKind::Macro && node.name == template.name)
        {
            macro_def.set_detail(NodeDetailKey::RUST_MACRO_PROJECTED, json!(true));
        }
    }
}

/// A templated `macro_rules!` definition visible to cross-module resolution.
struct MacroDef {
    path: String,
    crate_root: String,
    /// Crate-relative module path of the defining file (`a::b`, empty at the crate root).
    module: String,
    exported: bool,
    /// Path-addressable: its module `use`s the macro name (`pub(crate) use name;`).
    reexported: bool,
    template: MacroTemplate,
}

/// Directory holding a file's child modules.
fn scope_dir(path: &str) -> &str {
    let stem = module_stem(path);
    let (dir, name) = stem.rsplit_once('/').unwrap_or(("", stem));
    if matches!(name, "lib" | "main" | "mod") {
        dir
    } else {
        stem
    }
}

fn crate_root(path: &str) -> &str {
    path.split_once("/src/").map_or("", |(prefix, _)| prefix)
}

/// Crate-relative module path (`a::b`) of a file, empty for the crate root.
fn module_path(path: &str) -> String {
    let dir = scope_dir(path);
    let relative = dir.strip_prefix(crate_root(path)).unwrap_or(dir);
    let relative = relative.trim_start_matches('/');
    let relative = relative.strip_prefix("src").unwrap_or(relative);
    relative.trim_start_matches('/').replace('/', "::")
}

/// Crate-relative module a macro path qualifier names from `invoker`; `None` for extern (`::x`) or
/// out-of-crate (`super` past the root) paths. A leading segment that is not `crate`/`self`/`super`
/// is a child module of the invoker, so dependency paths never match a local module.
fn qualified_module(invoker: &str, qualifier: &str) -> Option<String> {
    let base = module_path(invoker);
    let mut module: Vec<&str> = base
        .split("::")
        .filter(|segment| !segment.is_empty())
        .collect();
    for (index, segment) in qualifier.split("::").enumerate() {
        match segment {
            "crate" if index == 0 => module.clear(),
            "self" if index == 0 => {}
            "super" => {
                module.pop()?;
            }
            "" => return None,
            _ => module.push(segment),
        }
    }
    Some(module.join("::"))
}

/// Name an import binds: its alias, or the last path segment.
fn import_name(reference: &Reference) -> &str {
    reference.alias.as_deref().unwrap_or_else(|| {
        let path = reference.module.as_deref().unwrap_or(&reference.expression);
        path.rsplit("::").next().unwrap_or_default()
    })
}

fn binds_import(facts: &Facts, name: &str) -> bool {
    facts
        .references
        .iter()
        .any(|reference| reference.kind == "imports" && import_name(reference) == name)
}

/// Crate-wide view of templated macros and `#[macro_use] mod name;` declarations.
#[derive(Default)]
struct MacroIndex {
    defs: Vec<MacroDef>,
    /// `(declaring file, declaring scope directory, module name)` of every `#[macro_use] mod name;`;
    /// the scope directory includes inline parent modules.
    macro_use: Vec<(String, String, String)>,
}

impl MacroIndex {
    fn collect(all: &BTreeMap<String, TypedFacts>) -> Self {
        let mut index = Self::default();
        for (path, typed) in all {
            let nodes = || {
                typed
                    .facts
                    .nodes
                    .iter()
                    .filter(|node| node.language == LanguageId::Rust)
            };
            let file_qualname = nodes()
                .find(|node| node.kind == NodeKind::Module)
                .map_or("", |node| node.qualname.as_str());
            for node in nodes() {
                if let Some(template) = node
                    .detail_get(NodeDetailKey::RUST_MACRO_TEMPLATE)
                    .and_then(|value| serde_json::from_value::<MacroTemplate>(value.clone()).ok())
                {
                    index.defs.push(MacroDef {
                        path: path.clone(),
                        crate_root: crate_root(path).to_owned(),
                        module: module_path(path),
                        exported: node.detail_bool(NodeDetailKey::IS_PUBLIC) == Some(true),
                        reexported: binds_import(&typed.facts, &template.name),
                        template,
                    });
                } else if is_macro_use_module(node) {
                    // Inline parent modules sit between the file module and the declaration.
                    let parents = node
                        .qualname
                        .strip_prefix(file_qualname)
                        .and_then(|rest| rest.strip_suffix(node.name.as_str()))
                        .unwrap_or_default()
                        .trim_matches('.');
                    let dir = scope_dir(path);
                    let dir = match parents {
                        "" => dir.to_owned(),
                        parents => format!("{dir}/{}", parents.replace('.', "/")),
                    };
                    index.macro_use.push((path.clone(), dir, node.name.clone()));
                }
            }
        }
        index
    }

    /// `#[macro_use] mod name;` makes the macro visible in its declaring scope and everything below it.
    fn macro_use_reaches(&self, def: &MacroDef, invoker: &str) -> bool {
        self.macro_use.iter().any(|(declaring, dir, name)| {
            (def.path == format!("{dir}/{name}.rs") || def.path == format!("{dir}/{name}/mod.rs"))
                && ((declaring == invoker && dir == scope_dir(declaring))
                    || invoker.starts_with(&format!("{dir}/")))
        })
    }

    /// The single visible template for `invocation`, or `None` when absent or ambiguous.
    fn resolve(
        &self,
        invoker: &str,
        facts: &Facts,
        invocation: &PendingInvocation,
    ) -> Option<&MacroDef> {
        let (qualifier, name) = match invocation.macro_path.rsplit_once("::") {
            Some((qualifier, name)) => (Some(qualifier), name),
            None => (None, invocation.macro_path.as_str()),
        };
        let module = match qualifier {
            Some(qualifier) => Some(qualified_module(invoker, qualifier)?),
            None => None,
        };
        let root = crate_root(invoker);
        let mut visible = self.defs.iter().filter(|def| {
            def.template.name == name
                && def.crate_root == root
                && match &module {
                    // `#[macro_export]` places the macro at the crate root.
                    Some(module) => {
                        (def.exported && module.is_empty())
                            || (def.reexported && *module == def.module)
                    }
                    None => {
                        def.exported
                            || self.macro_use_reaches(def, invoker)
                            || (def.reexported && binds_import(facts, name))
                    }
                }
        });
        let found = visible.next()?;
        visible.next().is_none().then_some(found)
    }
}

fn is_projection_of(id: &str, item_ids: &[String]) -> bool {
    item_ids.iter().any(|item| {
        id == item
            || id
                .strip_prefix(item.as_str())
                .is_some_and(|rest| rest.starts_with("::"))
    })
}

/// Projects `macro_rules!` items invoked across modules of the same crate into the invoking file's
/// facts before linking, so linker, persistence and Merkle sealing see identical facts on cold and
/// delta builds. Only files accepted by `in_scope` (complete macro context) are re-projected, after
/// stripping their earlier projections, so the pass is idempotent. Resolution fails closed: only a
/// single visible template projects. Returns the files whose projected nodes or edges changed.
pub(crate) fn project_cross_module_macros(
    all: &mut BTreeMap<String, TypedFacts>,
    in_scope: &dyn Fn(&str) -> bool,
) -> BTreeSet<String> {
    let index = MacroIndex::collect(all);
    let mut changed = BTreeSet::new();
    for (path, typed) in all.iter_mut().filter(|(path, _)| in_scope(path)) {
        let pending: Vec<(Node, PendingInvocation)> = typed
            .facts
            .nodes
            .iter()
            .filter(|node| matches!(node.kind, NodeKind::Module | NodeKind::ModuleDeclaration))
            .filter_map(|node| {
                let entries: Vec<PendingInvocation> = serde_json::from_value(
                    node.detail_get(NodeDetailKey::RUST_PENDING_MACRO_INVOCATIONS)?
                        .clone(),
                )
                .ok()?;
                Some(entries.into_iter().map(|entry| (node.clone(), entry)))
            })
            .flatten()
            .collect();
        if pending.is_empty() {
            continue;
        }
        let item_ids: Vec<String> = pending
            .iter()
            .map(|(_, entry)| NodeId::new("rs", path, entry.line, &entry.item_name).to_string())
            .collect();
        let facts = &mut typed.facts;
        let stripped_nodes: Vec<Node> = facts
            .nodes
            .extract_if(.., |node| is_projection_of(&node.id, &item_ids))
            .collect();
        let stripped_edges: Vec<Edge> = facts
            .edges
            .extract_if(.., |edge| {
                is_projection_of(&edge.src, &item_ids) || is_projection_of(&edge.dst, &item_ids)
            })
            .collect();
        let (nodes_before, edges_before) = (facts.nodes.len(), facts.edges.len());
        for (owner, entry) in &pending {
            if let Some(def) = index.resolve(path, facts, entry) {
                apply_macro_template_projection(&def.template, owner, entry, facts);
            }
        }
        if json!([stripped_nodes, stripped_edges])
            != json!([&facts.nodes[nodes_before..], &facts.edges[edges_before..]])
        {
            changed.insert(path.clone());
        }
    }
    changed
}

#[derive(Debug, Clone, serde::Deserialize)]
struct DeclarativeMacroEntry {
    name: String,
    provider: String,
    pack: String,
    #[serde(default)]
    aliases: Vec<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct DeclarativeMacrosFile {
    macros: Vec<DeclarativeMacroEntry>,
}

static DECLARATIVE_MACRO_TABLE: std::sync::OnceLock<
    std::collections::HashMap<String, (&'static str, &'static str)>,
> = std::sync::OnceLock::new();

/// Classifies a known library macro (`declarative_macros.toml`) by provider and framework pack.
pub(crate) fn declarative_macro_classification(
    expression: &str,
) -> Option<(&'static str, &'static str)> {
    let table = DECLARATIVE_MACRO_TABLE.get_or_init(|| {
        let parsed: DeclarativeMacrosFile =
            ::toml::from_str(include_str!("../declarative_macros.toml"))
                .expect("declarative_macros.toml must be valid TOML");
        let mut map = std::collections::HashMap::new();
        for entry in parsed.macros {
            let provider: &'static str = Box::leak(entry.provider.into_boxed_str());
            let pack: &'static str = Box::leak(entry.pack.into_boxed_str());
            map.insert(entry.name.clone(), (provider, pack));
            if provider != "Rust standard library" {
                map.insert(format!("{provider}::{}", entry.name), (provider, pack));
            }
            for alias in entry.aliases {
                map.insert(alias, (provider, pack));
            }
        }
        map
    });
    let name = expression.strip_prefix("::").unwrap_or(expression);
    table.get(name).copied()
}
