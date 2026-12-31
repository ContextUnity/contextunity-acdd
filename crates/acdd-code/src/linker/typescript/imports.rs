//! TypeScript/JavaScript import resolution: configured component modules, runtime modules paired with
//! their declaration files, and the package-export table.

use super::package_exports::target;
use crate::languages::{manifests, types::LanguageFamily};
use crate::linker::indexing::prefer_runtime_module;
use crate::linker::profile::traits::{resolve_default_import, ImportContext, ImportResolution};
use crate::models::Node;

fn component_module_paths(name: &str, root: &str, extension: &str) -> Vec<String> {
    if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Vec::new();
    }
    let mut boundaries = vec![0];
    boundaries.extend(name.char_indices().filter_map(|(index, character)| {
        (index > 0 && character.is_ascii_uppercase()).then_some(index)
    }));
    boundaries.sort_unstable();
    boundaries.dedup();
    boundaries
        .into_iter()
        .map(|boundary| {
            let mut path = String::with_capacity(root.len() + name.len() + 8);
            path.push_str(root);
            path.push('/');
            for (index, character) in name[..boundary].char_indices() {
                if index > 0 && character.is_ascii_uppercase() {
                    path.push('/');
                }
                path.push(character.to_ascii_lowercase());
            }
            if boundary > 0 {
                path.push('/');
            }
            path.push_str(&name[boundary..]);
            path.push_str(extension);
            path
        })
        .collect()
}

fn configured_component_modules<'a>(
    context: &ImportContext<'_, 'a, '_>,
    name: &str,
) -> Vec<&'a Node> {
    let rules = context.dependencies.language_context_for_path(context.path);
    let Some(scope) = context
        .dependencies
        .nearest_manifest_scope_for_path(LanguageFamily("javascript"), context.path)
    else {
        return Vec::new();
    };
    let mut modules = Vec::new();
    for rule in &rules.syntax_rules {
        let manifests::syntax::SyntaxOperation::ComponentEnvironment {
            package,
            directory: root,
            extension,
            virtual_module,
            ..
        } = &rule.operation
        else {
            continue;
        };
        if context.reference.module.as_deref() != Some(virtual_module)
            || !rule.activation_family().is_some_and(|family| {
                context
                    .dependencies
                    .declares_for_path(family, context.path, package)
            })
        {
            continue;
        }
        let root = if scope.is_empty() {
            root.to_owned()
        } else {
            format!("{scope}/{root}")
        };
        for relative in component_module_paths(name, &root, extension) {
            modules.extend(
                context
                    .by_module
                    .get(relative.as_str())
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|node| {
                        node.kind == crate::models::tags::NodeKind::Module
                            && node.language == crate::models::tags::LanguageId::Vue
                    }),
            );
        }
    }
    modules.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    modules.dedup_by(|left, right| left.id == right.id);
    modules
}

pub(super) fn resolve_module_specifier<'a>(
    context: &mut ImportContext<'_, 'a, '_>,
) -> ImportResolution<'a> {
    let paired_stub = prefer_runtime_module(context.modules);
    let mut result = resolve_default_import(context);
    result.paired_stub = paired_stub;
    {
        let imported_name = context
            .reference
            .alias
            .as_deref()
            .unwrap_or(context.reference.expression.as_str());
        let providers = configured_component_modules(context, imported_name);
        if !providers.is_empty() {
            context.select(providers);
            return result;
        }
    }
    let typescript_source = context
        .path
        .rsplit_once('.')
        .is_some_and(|(_, extension)| matches!(extension, "ts" | "tsx" | "mts" | "cts" | "vue"));
    if !typescript_source {
        context.retain_candidates(|node| !matches!(node.kind.as_str(), "type" | "interface"));
    }
    let name = context.tail().unwrap_or_default().to_owned();
    let (&[module], false) = (context.modules.as_slice(), name.is_empty()) else {
        return result;
    };
    let exported = target(context.package_exports, context.interner, module, &name);
    let direct_type_export = typescript_source
        && exported.is_none()
        && matches!(context.candidates.as_slice(), [node] if matches!(node.kind.as_str(), "type" | "interface")
        && module.detail_entry(crate::models::details::NodeDetailKey::EXPORTS).as_array().is_some_and(|bindings| bindings.iter().any(|binding| {
            binding["type_only"] == true
                && binding["name"].as_str() == Some(name.as_str())
                && binding["local"].as_str() == Some(node.name.as_str())
                && binding["module"].is_null()
        })));
    if (name != "default" || exported.is_some()) && !direct_type_export {
        context.clear_candidates();
    }
    if let Some(node) = exported {
        result.stub_symbol = paired_stub.is_some_and(|stub| stub.path == node.path);
        result.reexport_symbol =
            !result.stub_symbol && (node.path != module.path || node.name != name);
        context.push_candidate(node);
    }
    result
}
