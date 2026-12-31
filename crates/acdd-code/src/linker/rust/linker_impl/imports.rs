//! Rust import normalization and resolution of imported paths and members.

use super::super::forwarding::{
    crate_namespace, declared_module_file, integration_tests_dir, is_inline_module_declaration,
    is_module_scope, is_test_binary_root, item_visible, module_namespace, resolve_crate_namespace,
    within, WorkspaceCrateMatch,
};
use crate::languages::{
    profile::language_profile::LanguageProfile,
    programming::rust::RUST,
    types::{self as languages, ImportPath, LanguageFamily},
};
use crate::linker::profile::import_context::CrateRoot;
use crate::models::interner::LinkerInterner;

use crate::linker::profile::traits::{
    package_export, resolve_default_import, ImportContext, ImportNormalizationContext,
    ImportResolution, PackageExports,
};
use crate::models::{
    details::NodeDetailKey,
    tags::{EdgeKind, LanguageId, NodeKind},
    Facts, Node,
};

fn relative_import(namespace: String) -> ImportPath {
    ImportPath {
        namespace,
        relative: true,
        symbol_path: true,
    }
}

fn normalize_inline_child_module(
    path: &str,
    first: &str,
    tail: &str,
    facts: &Facts,
) -> Option<ImportPath> {
    let root_mod = facts
        .nodes
        .iter()
        .find(|n| n.kind == crate::models::tags::NodeKind::Module)?;
    let expected = format!("{}.{}", root_mod.qualname, first);
    if !facts
        .nodes
        .iter()
        .any(|n| is_inline_module_declaration(n) && n.qualname == expected)
    {
        return None;
    }
    let mut namespace = RUST.module_name(languages::workspace_path(path).1);
    namespace.push('.');
    namespace.push_str(first);
    if !tail.is_empty() && tail != "*" {
        namespace.push('.');
        namespace.push_str(&tail.replace("::", "."));
    }
    Some(relative_import(namespace))
}

fn normalize_declared_child_module(
    path: &str,
    module: &str,
    facts: &Facts,
    ctx: &ImportNormalizationContext<'_, '_>,
) -> Option<ImportPath> {
    // The per-file key reads `self` as the file module, so only its own declarations apply here;
    // inline modules resolve theirs per reference.
    let file = facts
        .nodes
        .iter()
        .find(|node| node.kind == NodeKind::Module)?;
    let indexed = |path: &str| is_indexed_rust(ctx, path);
    let declared = |binding: &str| {
        facts.references.iter().find_map(|reference| {
            (reference.kind == EdgeKind::Imports.as_str()
                && reference.source == file.id
                && reference.module.as_deref() == Some(binding))
            .then(|| declared_module_file(path, reference, (file, file), &facts.nodes, &indexed))
            .flatten()
        })
    };
    if let Some(file) = declared(module) {
        return file.map(|file| file_import(&file, ""));
    }
    let local_import = module.strip_prefix("self::").unwrap_or(module);
    let (first, tail) = local_import.split_once("::").unwrap_or((local_import, ""));
    if let Some(inline) = normalize_inline_child_module(path, first, tail, facts) {
        return Some(inline);
    }
    Some(file_import(&declared(&format!("self::{first}"))??, tail))
}

/// The import of the `tail` member path inside the indexed Rust `file`.
fn file_import(file: &str, tail: &str) -> ImportPath {
    let mut namespace = RUST.module_name(languages::workspace_path(file).1);
    if !tail.is_empty() && tail != "*" {
        namespace.push('.');
        namespace.push_str(&tail.replace("::", "."));
    }
    relative_import(namespace)
}

/// The rest of `path` after its leading whole component `head` (`self`, `super`, `crate`).
fn strip_component<'r>(path: &'r str, head: &str) -> Option<&'r str> {
    let rest = path.strip_prefix(head)?;
    if rest.is_empty() {
        Some(rest)
    } else {
        rest.strip_prefix("::")
    }
}

fn is_indexed_rust(ctx: &ImportNormalizationContext<'_, '_>, file: &str) -> bool {
    ctx.profiles
        .get(file)
        .is_some_and(|profile| profile.id() == LanguageId::Rust.as_str())
}

fn normalize_single_rust_import(
    profile: &dyn LanguageProfile,
    path: &str,
    module: &str,
    facts: &Facts,
    ctx: &ImportNormalizationContext<'_, '_>,
    root_rust_crate: Option<&str>,
) -> Option<ImportPath> {
    if let Some(child_import) = normalize_declared_child_module(path, module, facts, ctx) {
        return Some(child_import);
    }
    if let Some(tail) = strip_component(module, "crate")
        .filter(|_| integration_tests_dir(ctx.dependencies, path).is_some())
    {
        // A binary root is its own `crate`. Other test files keep the bare crate-relative path,
        // which names no indexed module: only `resolve_import`, from the module graph, binds it.
        if tail.is_empty() || !is_test_binary_root(ctx.dependencies, path) {
            return (!tail.is_empty()).then(|| relative_import(tail.replace("::", ".")));
        }
        let module = format!("self::{tail}");
        return normalize_single_rust_import(profile, path, &module, facts, ctx, root_rust_crate);
    }
    let (first, tail) = module.split_once("::").unwrap_or((module, ""));
    match resolve_crate_namespace(
        ctx.profiles.keys().copied(),
        |candidate| ctx.profiles.contains_key(candidate),
        ctx.dependencies,
        path,
        first,
        tail,
    ) {
        WorkspaceCrateMatch::Resolved(namespace, _) => return Some(relative_import(namespace)),
        WorkspaceCrateMatch::Isolated => return None,
        WorkspaceCrateMatch::Missing => {}
    }
    if ctx
        .dependencies
        .rust_package_for_path(path)
        .is_some_and(|(_, own_lib)| own_lib == first)
        && !ctx.dependencies.is_rust_sibling_target_path(path)
        && !ctx.dependencies.declares_for_path(
            LanguageFamily(LanguageId::Rust.as_str()),
            path,
            first,
        )
    {
        return None;
    }
    if let Some(normalized) =
        root_rust_crate.and_then(|name| ImportPath::root_crate_import(name, module))
    {
        return Some(normalized);
    }
    profile.normalize_import_with_root(ctx.root, path, module)
}

fn resolve_same_file_import_fallback<'a>(context: &mut ImportContext<'_, 'a, '_>) -> bool {
    let Some(normalized) = context.normalized else {
        return false;
    };
    if let Some(nodes) = context.by_qual.get(normalized.namespace.as_str()) {
        let path = context.path;
        context.extend_candidates(nodes.iter().copied().filter(|n| n.path == path));
        if !context.candidates.is_empty() {
            return true;
        }
    }
    let Some(owner) = context
        .by_module
        .get(context.path)
        .into_iter()
        .flatten()
        .find(|n| n.id == context.reference.source)
    else {
        return false;
    };
    let owner_qual = format!(
        "{}.{}",
        owner.qualname,
        context.reference.expression.replace("::", ".")
    );
    if let Some(nodes) = context.by_qual.get(owner_qual.as_str()) {
        let path = context.path;
        context.extend_candidates(nodes.iter().copied().filter(|n| n.path == path));
        if !context.candidates.is_empty() {
            if context.modules.is_empty() {
                context.push_module(owner);
            }
            return true;
        }
    }
    false
}

fn resolve_forwarding_import_fallback<'a>(
    context: &mut ImportContext<'_, 'a, '_>,
    forwarding: &'a dyn crate::linker::profile::import_context::LanguageImportState,
    requester: &str,
    resolution: ImportResolution<'a>,
) -> ImportResolution<'a> {
    let requester_node = context
        .by_module
        .get(context.path)
        .into_iter()
        .flatten()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module);
    if context.modules.is_empty() && context.normalized.is_none() {
        let raw = context
            .reference
            .module
            .as_deref()
            .unwrap_or(&context.reference.expression);
        if let Some(req_mod) = requester_node.filter(|_| raw.contains("::")) {
            let resolved = forwarding.resolve_path(
                req_mod,
                &raw.replace("::", "."),
                requester,
                Some(context.by_qual),
            );
            if !resolved.is_empty() {
                context.push_module(req_mod);
                context.extend_candidates(resolved);
                return ImportResolution {
                    reexport_symbol: true,
                    ..resolution
                };
            }
        }
        return resolution;
    }
    let Some(name) = context
        .tail()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
    else {
        return resolution;
    };
    if context.modules.len() != 1 {
        return resolution;
    }
    let module = context.modules[0];
    if module.language != crate::models::tags::LanguageId::Rust {
        return resolution;
    }
    let requester = if requester.is_empty() {
        requester_node.map_or(module.qualname.as_str(), |owner| owner.qualname.as_str())
    } else {
        requester
    };
    let by_qual = context.by_qual;
    context.extend_candidates(forwarding.resolve_path(module, &name, requester, Some(by_qual)));
    if !context.candidates.is_empty()
        && context.candidates.iter().all(|node| {
            node.kind != crate::models::tags::NodeKind::Module || node.path != module.path
        })
    {
        return ImportResolution {
            reexport_symbol: true,
            ..resolution
        };
    }
    resolution
}

/// The file module indexed at `path`.
fn file_module<'a>(
    by_module: &hashbrown::HashMap<&'a str, Vec<&'a Node>>,
    path: &str,
) -> Option<&'a Node> {
    (by_module.get(path)?.iter().copied()).find(|node| node.kind == NodeKind::Module)
}

/// The module a `self`/`super` path written in `owner` starts from, with the member tail: an
/// inline module's parent encloses it, a file module's parent declares it (`mod`).
fn relative_start<'a, 'r>(
    context: &ImportContext<'_, 'a, '_>,
    owner: &'a Node,
    raw: &'r str,
) -> Option<(&'a Node, &'r str)> {
    let (mut module, mut tail) = (owner, strip_component(raw, "self").unwrap_or(raw));
    while let Some(rest) = strip_component(tail, "super") {
        module = if module.kind == NodeKind::Module {
            let state = context.language_state?;
            state
                .resolve_path(module, "super", &module.qualname, None)
                .pop()?
        } else {
            let parent = module.qualname.rsplit_once('.')?.0;
            (context.by_qual.get(parent)?.iter().copied())
                .find(|node| node.path == module.path && is_module_scope(node))?
        };
        tail = rest;
    }
    Some((module, tail))
}

/// Resolves `tail` from the module `start` alone, never through the per-file normalization:
/// through `start`'s inline modules, then their items or the bindings `requester` may name,
/// under Rust privacy. An unresolved path selects nothing.
fn resolve_from_module<'a>(
    context: &mut ImportContext<'_, 'a, '_>,
    start: &'a Node,
    tail: &str,
    requester: &str,
) -> ImportResolution<'a> {
    let resolution = ImportResolution::default();
    let Some(state) = context.language_state else {
        return resolution;
    };
    // `start` is an ancestor of the requester; one reached across declared files need not
    // enclose it lexically, so the requester sees what `start` may name.
    let requester = if within(requester, module_namespace(&start.qualname)) {
        requester
    } else {
        start.qualname.as_str()
    };
    let by_qual = context.by_qual;
    // One segment at a time through `start`'s file, so no item, module or not, is reached past
    // an invisible one; an out-of-line `mod` is a binding to its file, which the bindings resolve.
    let qualified = |scope: &str, segment: &str| {
        (by_qual
            .get(format!("{scope}.{segment}").as_str())
            .into_iter()
            .flatten()
            .copied())
        .filter(|node| node.kind != NodeKind::ModuleDeclaration || is_module_scope(node))
        .filter(|node| node.path == start.path && item_visible(node, requester))
        .collect::<Vec<_>>()
    };
    let path = tail.replace("::", ".");
    let segments: Vec<&str> = path.split('.').collect();
    let (mut module, mut from, mut scope, mut hits) = (start, 0, start.qualname.clone(), vec![]);
    for (idx, segment) in segments.iter().enumerate() {
        hits = qualified(&scope, segment);
        let Some(first) = hits.first() else {
            break;
        };
        scope.clone_from(&first.qualname);
        // Inline modules lead the path; the module reached is where the bindings resolve from.
        if let Some(&inline) = (from == idx && idx + 1 < segments.len())
            .then(|| hits.iter().find(|node| is_inline_module_declaration(node)))
            .flatten()
        {
            (module, from) = (inline, idx + 1);
        }
    }
    context.push_module(module);
    let rest = segments[from..].join(".");
    if rest.is_empty() || rest == "*" {
        return resolution;
    }
    if !hits.is_empty() {
        context.extend_candidates(hits);
        return resolution;
    }
    let resolved = state.resolve_path(module, &rest, requester, Some(by_qual));
    if resolved.is_empty() {
        context.clear_selection();
    }
    // The declaring file, reached through the root's bindings, provides a single-file result.
    if let Some(provider) = (resolved.iter())
        .all(|node| node.path == resolved[0].path)
        .then(|| file_module(context.by_module, &resolved.first()?.path))
        .flatten()
    {
        context.select(vec![provider]);
    }
    context.set_candidates(resolved);
    resolution
}

/// The module (and member tail) a path written in `owner` starts from where the per-file
/// normalization, which reads paths from the file's location, cannot name it: `self`/`super`
/// inside an inline module, a file's `super` (the module whose `mod` declares it), and
/// `crate::` in an integration-test binary's `mod` tree (also from outside `tests/`).
/// `Some(None)` binds nothing, as do `crate::` and an unresolved `super` in a file whose crate
/// is ambiguous; `None` leaves the path to the per-file normalization.
fn module_graph_start<'a, 'r>(
    context: &ImportContext<'_, 'a, '_>,
    owner: Option<&'a Node>,
    raw: &'r str,
) -> Option<Option<(&'a Node, &'r str)>> {
    let dependencies = context.dependencies;
    let root = || {
        (context.language_state).map_or(CrateRoot::None, |state| {
            state.workspace_crate_root(dependencies, context.path, "crate")
        })
    };
    let inline = owner.is_some_and(is_inline_module_declaration);
    let upward = strip_component(strip_component(raw, "self").unwrap_or(raw), "super").is_some();
    if let Some(owner) = owner.filter(|owner| {
        upward && owner.kind == NodeKind::Module
            || inline && (upward || strip_component(raw, "self").is_some())
    }) {
        match relative_start(context, owner, raw) {
            None if !inline && !matches!(root(), CrateRoot::Ambiguous) => {}
            start => return Some(start),
        }
    }
    if let Some(tail) = strip_component(raw, "crate") {
        return match root() {
            CrateRoot::Unique(root) if is_test_binary_root(dependencies, &root.path) => {
                Some(Some((root, tail)))
            }
            CrateRoot::Ambiguous => Some(None),
            _ => integration_tests_dir(dependencies, context.path).map(|_| None),
        };
    }
    workspace_crate_start(context, raw)
}

fn workspace_crate_start<'a, 'r>(
    context: &ImportContext<'_, 'a, '_>,
    raw: &'r str,
) -> Option<Option<(&'a Node, &'r str)>> {
    if context.normalized.is_some() {
        return None;
    }
    let (head, tail) = raw.split_once("::")?;
    if matches!(head, "crate" | "self" | "super") {
        return None;
    }
    let state = context.language_state?;
    match state.workspace_crate_root(context.dependencies, context.path, head) {
        CrateRoot::Unique(lib_root) => Some(Some((lib_root, tail))),
        _ => None,
    }
}

pub(super) fn resolve_import<'a>(context: &mut ImportContext<'_, 'a, '_>) -> ImportResolution<'a> {
    let (by_module, reference) = (context.by_module, context.reference);
    let raw = reference.module.as_deref().unwrap_or(&reference.expression);
    let file = file_module(by_module, context.path);
    let owner = (by_module.get(context.path).into_iter().flatten().copied())
        .find(|node| node.id == reference.source);
    // A `mod` declaration binds exactly the file it names (a test-binary root and its `#[path]`
    // module can share a namespace: `tests/a.rs`, `tests/a/mod.rs`); an unindexed or escaping
    // `#[path]` target binds nothing.
    let indexed = |path: &str| by_module.contains_key(path);
    let nodes = by_module.get(context.path).into_iter().flatten().copied();
    if let Some(target) = file
        .zip(owner)
        .and_then(|owners| declared_module_file(context.path, reference, owners, nodes, &indexed))
    {
        let module = target.and_then(|target| file_module(by_module, &target));
        context.select(module.into_iter().collect());
        return ImportResolution::default();
    }
    let requester = owner.or(file).map_or("", |node| node.qualname.as_str());
    if let Some(start) = module_graph_start(context, owner, raw) {
        context.clear_selection();
        return match start {
            Some((start, tail)) => resolve_from_module(context, start, tail, requester),
            None => ImportResolution::default(),
        };
    }
    if context.language_state.is_some_and(|state| {
        context
            .normalized
            .is_some_and(|normalized| !state.module_path_visible(&normalized.namespace, requester))
    }) {
        context.clear_selection();
        return ImportResolution::default();
    }
    let resolution = resolve_default_import(context);
    let language_state = context.language_state;
    let visible = |node: &&Node| {
        node.kind != crate::models::tags::NodeKind::Impl
            && (node.kind == crate::models::tags::NodeKind::Module
                && language_state
                    .is_none_or(|state| state.module_path_visible(&node.qualname, requester))
                || item_visible(node, requester))
    };
    context.retain_candidates(visible);
    // The same-file fallback obeys the same item privacy as indexed providers (`macro_rules!`
    // scoping is textual, so macros keep their own rules).
    if context.candidates.is_empty() && resolve_same_file_import_fallback(context) {
        context.retain_candidates(|node| node.kind == NodeKind::Macro || visible(node));
    }
    if !context.candidates.is_empty() {
        return resolution;
    }
    if let Some(forwarding) = context.language_state {
        return resolve_forwarding_import_fallback(context, forwarding, requester, resolution);
    }
    resolution
}

pub(super) fn resolve_imported_member<'a>(
    interner: &LinkerInterner<'a>,
    module: &'a Node,
    member: &str,
    index: &crate::linker::model::types::LinkerIndex<'a>,
    exports: &PackageExports<'a>,
    lookup_key: &mut String,
) -> Vec<&'a Node> {
    let (by_module, by_qual) = (index.by_module, index.by_qual);
    if let Some(Some(target)) = package_export(exports, interner, module.path.as_str(), member) {
        return vec![target];
    }
    lookup_key.clear();
    lookup_key.push_str(&module.qualname);
    lookup_key.push('.');
    lookup_key.push_str(member);
    let direct: Vec<&'a Node> = by_module
        .get(module.path.as_str())
        .into_iter()
        .flatten()
        .copied()
        .filter(|node| {
            node.qualname == lookup_key.as_str()
                && !matches!(
                    node.kind,
                    crate::models::tags::NodeKind::Module
                        | crate::models::tags::NodeKind::ModuleDeclaration
                )
        })
        .collect();
    if !direct.is_empty() {
        return direct;
    }
    if member.contains('.') {
        let is_visible_imported = |node: &Node| {
            node.language == crate::models::tags::LanguageId::Rust
                && !matches!(node.kind.as_str(), "module" | "impl")
                && (node.detail_entry(crate::models::details::NodeDetailKey::IS_PUBLIC) == true
                    || (crate_namespace(&module.path) == crate_namespace(&node.path)
                        && node
                            .detail_entry(NodeDetailKey::RESTRICTED_VISIBILITY)
                            .is_string()))
        };
        let mut targets: Vec<&'a Node> = by_qual
            .get(lookup_key.as_str())
            .into_iter()
            .flatten()
            .copied()
            .filter(|node| is_visible_imported(node))
            .collect();
        if targets.is_empty() {
            let ns = module_namespace(&module.qualname);
            if ns != module.qualname {
                lookup_key.clear();
                lookup_key.push_str(ns);
                lookup_key.push('.');
                lookup_key.push_str(member);
                targets.extend(
                    by_qual
                        .get(lookup_key.as_str())
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|node| is_visible_imported(node)),
                );
            }
        }
        if !targets.is_empty() {
            return targets;
        }
    }
    let prefix = format!("{}.", module.qualname);
    let items: Vec<&'a Node> = by_module
        .get(module.path.as_str())
        .into_iter()
        .flatten()
        .copied()
        .filter(|node| {
            node.qualname.starts_with(&prefix) && matches!(node.kind.as_str(), "macro" | "function")
        })
        .collect();
    items
        .into_iter()
        .filter(|node| node.name == member)
        .collect()
}

/// The path a uniform `use head::tail` names when `head` is bound in the file's lexical scope by
/// another `use` or a local item (`use crate::a::Kind; use Kind::Variant;`). Expands one level and
/// yields nothing when two `use` declarations bind `head` to different paths.
fn expand_lexical_head(module: &str, facts: &Facts) -> Option<String> {
    let (head, tail) = module.split_once("::").unwrap_or((module, ""));
    if matches!(head, "" | "crate" | "self" | "super") {
        return None;
    }
    let mut bound = facts.references.iter().filter_map(|reference| {
        let path = reference.module.as_deref()?;
        (reference.kind == EdgeKind::Imports.as_str()
            && reference.alias.as_deref() == Some(head)
            && path != head
            && path.rsplit("::").next() == Some(head))
        .then_some(path)
    });
    let base = if let Some(path) = bound.next() {
        bound
            .all(|other| other == path)
            .then_some(path.to_owned())?
    } else {
        let file = facts.nodes.iter().find(|n| n.kind == NodeKind::Module)?;
        let local = format!("{}.{head}", file.qualname);
        facts
            .nodes
            .iter()
            .any(|n| {
                n.qualname == local
                    && !matches!(n.kind, NodeKind::Module | NodeKind::ModuleDeclaration)
            })
            .then(|| format!("self::{head}"))?
    };
    Some(if tail.is_empty() {
        base
    } else {
        format!("{base}::{tail}")
    })
}

pub(super) fn normalize_file_imports<'a>(
    profile: &dyn LanguageProfile,
    path: &'a str,
    facts: &'a Facts,
    ctx: &ImportNormalizationContext<'_, 'a>,
    out: &mut hashbrown::HashMap<(&'a str, &'a str), Option<ImportPath>>,
) {
    let root_rust_crate = ctx.dependencies.root_rust_crate_for_path(path).filter(|_| {
        let workspace = languages::workspace_path(path).0;
        if workspace.is_empty() {
            ctx.profiles.contains_key("src/lib.rs")
        } else {
            ctx.profiles
                .contains_key(format!("{workspace}/src/lib.rs").as_str())
        }
    });
    // Keyed per file, so `self`/`super` read as the file module; `resolve_import` re-reads them
    // from an inline owner.
    for reference in facts
        .references
        .iter()
        .filter(|reference| reference.kind == EdgeKind::Imports.as_str())
    {
        let module = reference.module.as_deref().unwrap_or(&reference.expression);
        out.entry((path, module)).or_insert_with(|| {
            let expanded = expand_lexical_head(module, facts);
            let module = expanded.as_deref().unwrap_or(module);
            normalize_single_rust_import(profile, path, module, facts, ctx, root_rust_crate)
        });
    }
}

pub(super) fn module_namespaces(
    profile: &dyn LanguageProfile,
    node: &Node,
    dependency_registry: &crate::languages::dependency_registry::DependencyRegistry,
    out: &mut Vec<String>,
) {
    if node.kind == crate::models::tags::NodeKind::ModuleDeclaration {
        push_inline_module_namespaces(profile, node, out);
        return;
    }
    let (_, local_path) = languages::workspace_path(&node.path);
    if local_path == "src/lib.rs" {
        let is_workspace_lib = dependency_registry
            .rust_library_for_path(&node.path)
            .is_some();
        if is_workspace_lib || !out.iter().any(|existing| existing == "src") {
            out.push("src".to_owned());
        }
    }
    if let Some(prefix) = node.path.strip_suffix("/src/lib.rs") {
        out.push(format!("{}.src", prefix.replace('/', ".")));
    }
}

fn push_inline_module_namespaces(
    profile: &dyn LanguageProfile,
    node: &Node,
    out: &mut Vec<String>,
) {
    let file_module = profile.module_name(&node.path);
    let file_stem = crate::languages::module_stem(&node.path).replace('/', ".");
    let Some(canonical) = node.qualname.strip_prefix(&file_stem).and_then(|rest| {
        rest.starts_with('.')
            .then(|| format!("{file_module}{rest}"))
    }) else {
        return;
    };
    if !out.iter().any(|existing| existing == &canonical) {
        out.push(canonical.clone());
    }
    let (workspace, _) = languages::workspace_path(&node.path);
    if workspace.is_empty() {
        return;
    }
    let prefix = format!("{}.", workspace.replace('/', "."));
    if let Some(local) = canonical.strip_prefix(&prefix) {
        if !out.iter().any(|existing| existing == local) {
            out.push(local.to_owned());
        }
    }
}
