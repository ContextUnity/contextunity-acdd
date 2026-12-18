//! Rust import normalization and resolution of imported paths and members.

use super::super::forwarding::{
    crate_namespace, is_crate_visible, is_inline_module_declaration, module_namespace,
    resolve_crate_namespace, within, WorkspaceCrateMatch,
};
use crate::interner::LinkerInterner;
use crate::languages::{
    profile::language_profile::LanguageProfile,
    programming::rust::{visibility::normalize_root_crate_import, RUST},
    types::{self as languages, ImportPath, LanguageFamily},
};
use crate::linker::traits::{
    package_export, resolve_default_import, ImportContext, ImportNormalizationContext,
    ImportResolution, PackageExports,
};
use crate::models::{
    details::NodeDetailKey,
    tags::{EdgeKind, LanguageId},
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
    let local_import = module.strip_prefix("self::").unwrap_or(module);
    let (first, tail) = local_import.split_once("::").unwrap_or((local_import, ""));
    if let Some(inline) = normalize_inline_child_module(path, first, tail, facts) {
        return Some(inline);
    }
    let declared = facts.references.iter().any(|reference| {
        reference.kind == EdgeKind::Imports.as_str()
            && reference.alias.as_deref() == Some(first)
            && reference.module.as_deref() == Some(format!("self::{first}").as_str())
    });
    if !declared {
        return None;
    }
    let (workspace, local) = languages::workspace_path(path);
    let source = std::path::Path::new(local);
    let parent = source.parent().unwrap_or_else(|| std::path::Path::new(""));
    let integration_root = parent.file_name().is_some_and(|name| name == "tests");
    let directory = if integration_root
        || matches!(
            source.file_name().and_then(|name| name.to_str()),
            Some("lib.rs" | "main.rs" | "mod.rs" | "build.rs")
        )
        || parent.file_name().is_some_and(|name| name == "bin")
    {
        parent.to_path_buf()
    } else {
        source.with_extension("")
    };
    for candidate in [
        directory.join(format!("{first}.rs")),
        directory.join(first).join("mod.rs"),
    ] {
        let local = candidate.to_string_lossy().replace('\\', "/");
        let indexed = if workspace.is_empty() {
            local.clone()
        } else {
            format!("{workspace}/{local}")
        };
        if ctx
            .profiles
            .get(indexed.as_str())
            .is_some_and(|profile| profile.id() == LanguageId::Rust.as_str())
        {
            let mut namespace = RUST.module_name(&local);
            if !tail.is_empty() && tail != "*" {
                namespace.push('.');
                namespace.push_str(&tail.replace("::", "."));
            }
            return Some(relative_import(namespace));
        }
    }
    None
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
        root_rust_crate.and_then(|name| normalize_root_crate_import(name, module))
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
    forwarding: &'a dyn crate::languages::import_context::LanguageImportState,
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

pub(super) fn resolve_import<'a>(context: &mut ImportContext<'_, 'a, '_>) -> ImportResolution<'a> {
    let requester = context
        .by_module
        .get(context.path)
        .into_iter()
        .flatten()
        .find(|node| node.id == context.reference.source)
        .or_else(|| {
            context
                .by_module
                .get(context.path)
                .into_iter()
                .flatten()
                .find(|node| node.kind == crate::models::tags::NodeKind::Module)
        })
        .map_or("", |node| node.qualname.as_str());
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
    context.retain_candidates(|node| {
        node.kind != crate::models::tags::NodeKind::Impl
            && (node.kind == crate::models::tags::NodeKind::Module
                && language_state
                    .is_none_or(|state| state.module_path_visible(&node.qualname, requester))
                || is_crate_visible(node, requester)
                || node
                    .qualname
                    .rsplit_once('.')
                    .is_some_and(|(scope, _)| within(requester, module_namespace(scope))))
    });
    if !context.candidates.is_empty() || resolve_same_file_import_fallback(context) {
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
    index: &crate::linker::LinkerIndex<'a>,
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
    for reference in facts
        .references
        .iter()
        .filter(|reference| reference.kind == EdgeKind::Imports.as_str())
    {
        let module = reference.module.as_deref().unwrap_or(&reference.expression);
        out.entry((path, module)).or_insert_with(|| {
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
