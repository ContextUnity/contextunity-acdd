use crate::languages::module_name;
use crate::linker::model::compact::GraphPart;
use crate::linker::profile::ProfileLinker;
use crate::linker::semantic_context;
use crate::models::tags::{EdgeConfidence, EdgeKind, NodeKind};
use rayon::prelude::*;
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) mod context;
mod documentation;
mod imports;
pub(crate) mod input;
mod value_flow_phase;

use context::{FileResolver, LinkerContext};
pub(super) use input::ResolutionInput;

/// Files linked between two samples of the resident set.
const RSS_SAMPLE_FILES: usize = 64;

pub(super) fn resolve<'a>(input: ResolutionInput<'a>, memory_budget: u64) -> Vec<GraphPart> {
    let ResolutionInput {
        all,
        owners,
        dependency_registry,
        sort_per_file,
        occurrences,
        semantic_context,
        prepared_semantic_facts,
        ..
    } = input;
    let member_lookup = semantic_context::LanguageMemberLookup::new(semantic_context);

    let workspace = crate::linker::profile::traits::ReferenceWorkspace {
        all: input.all,
        flows: input.flows,
        interner: input.interner,
        dependencies: input.dependency_registry,
        imports: input.normalized_imports,
        modules: input.modules_by_namespace,
    };
    let extensions: Vec<_> = crate::languages::profiles()
        .filter_map(|profile| profile.linker().reference_extension_factory(&workspace))
        .collect();
    let linker_context = LinkerContext { member_lookup };

    let prepared_files: Vec<_> = all
        .iter_facts()
        .filter(|(path, _)| owners.is_none_or(|owner_paths| owner_paths.contains(*path)))
        .map(|(path, file)| {
            (
                path,
                file,
                dependency_registry.language_context_for_path(path),
            )
        })
        .collect();

    let over_budget = AtomicBool::new(false);
    let parts: Vec<GraphPart> = prepared_files
        .par_iter()
        .map(|(path, facts, file_language_context)| {
            let path = *path;
            let facts = *facts;
            let restored_references = occurrences.and_then(|files| files.get(path)).map(|bytes| {
                crate::semantic::typed_facts::decode_catalog_references(bytes, &facts.references)
            });
            let references = restored_references.as_deref().unwrap_or(&facts.references);
            let profile = input.profiles.get(path).copied();
            let file_module: Cow<'_, str> = facts
                .nodes
                .iter()
                .find(|node| node.kind == NodeKind::Module)
                .map(|node| Cow::Borrowed(node.qualname.as_str()))
                .unwrap_or_else(|| {
                    Cow::Owned(
                        profile
                            .map_or_else(|| module_name(path), |profile| profile.module_name(path)),
                    )
                });
            let mut file_resolver = FileResolver::new(
                &input,
                path,
                facts,
                references,
                file_module.as_ref(),
                file_language_context.as_ref(),
                &linker_context,
            );
            imports::phase_imports(&mut file_resolver);
            file_resolver.reference_extension = extensions.iter().find_map(|extension| {
                extension.prepare(
                    &input,
                    path,
                    references,
                    file_language_context,
                    &mut file_resolver.graph,
                )
            });
            let shadowed = value_flow_phase::phase_value_flow(&mut file_resolver);
            reference_imported_symbols(&mut file_resolver, &shadowed);
            documentation::phase_documentation(&input, path, facts, &mut file_resolver.graph);
            if let Some(profile) = profile {
                profile.linker().compose_file_relations(
                    &mut crate::linker::profile::traits::FileRelationContext {
                        path,
                        facts,
                        references,
                        dependencies: dependency_registry,
                        semantic_context,
                        by_module: input.by_module,
                        by_id: input.by_id,
                        prepared_semantic_facts,
                        graph: &mut file_resolver.graph,
                    },
                );
            }
            if sort_per_file {
                file_resolver.graph.sort();
            }
            debug_assert_eq!(file_resolver.path_arc.as_ref(), path);
            std::mem::take(&mut file_resolver.graph)
        })
        .enumerate()
        .map(|(index, graph)| {
            // Packing trades CPU for memory, so it pays only once the budget is exceeded. Reading
            // the resident set costs a syscall round trip, so it is sampled and then latched.
            if occurrences.is_some()
                && index % RSS_SAMPLE_FILES == 0
                && acdd_core::platform::sys::exceeds_memory_budget(memory_budget)
            {
                over_budget.store(true, Ordering::Relaxed);
            }
            GraphPart::new(graph, over_budget.load(Ordering::Relaxed))
        })
        .collect();
    parts
}

/// References to imported symbols that call resolution does not report:
/// - `Class.member()` on a workspace class that declares a base, whose member may be inherited from
///   an external one;
/// - a bare non-callable value handed to a call (`invoke(app)`), emitted with `ValuePosition`.
///
/// Type-only imports bind no runtime value.
fn reference_imported_symbols(
    resolver: &mut FileResolver<'_, '_>,
    shadowed: &std::collections::HashSet<(usize, usize)>,
) {
    for reference in resolver.references {
        let (name, member) = match reference.expression.split_once('.') {
            Some((receiver, member))
                if reference.kind == EdgeKind::Calls.as_str() && !member.contains(['.', '(']) =>
            {
                (receiver, true)
            }
            None if reference.kind == EdgeKind::Calls.as_str()
                && matches!(
                    reference.receiver_hint,
                    Some(crate::models::ReceiverHint::ValuePosition)
                )
                && !shadowed.contains(&(reference.line, reference.column)) =>
            {
                (reference.expression.as_str(), false)
            }
            _ => continue,
        };
        let scope = resolver.file_module;
        let type_only = resolver
            .type_only_aliases
            .get(scope)
            .is_some_and(|aliases| aliases.contains(name));
        let targets = resolver.aliases.get(scope).and_then(|s| s.get(name));
        if let Some([target]) = targets.map(Vec::as_slice).filter(|_| !type_only) {
            let emit = if member {
                target.kind == NodeKind::Class && target.detail_entry("bases").is_string()
            } else {
                !matches!(
                    target.kind,
                    NodeKind::Function | NodeKind::Method | NodeKind::Constructor
                )
            };
            if emit {
                resolver.graph.reference_edge(
                    resolver.path,
                    reference,
                    target.id.clone(),
                    EdgeKind::References,
                    EdgeConfidence::Inferred,
                );
            }
        }
    }
}
