//! `arch.unresolved_import`: imports that no workspace symbol, standard library, or manifest dependency explains.

use crate::languages::dependency_registry::{
    provenance::{ImportProvenance, ModuleDefinition},
    DependencyRegistry,
};
use crate::languages::profile::imports::normalize_import_with_prefixes;
use crate::languages::types::{workspace_path, Ecosystem, LanguageFamily};
use crate::lint_contract::{ArchitectureConfig, BuiltinRuleId};
use crate::spectrum::lint::design_depth::common::push_violation;
use crate::spectrum::lint::types::{LintIndexData, LintViolation};
use crate::store::lattice::LintLattice;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

/// Reports each import with no indexed provider that names no module reachable from the importing file, is no
/// standard-library module, and is declared by no manifest of the importing file's nearest manifest scope; languages
/// without ecosystem manifests and scopes with an unparsable manifest are never reported.
pub(crate) fn collect_unresolved_import_violations(
    conn: &dyn LintLattice,
    index: &mut LintIndexData,
    cfg: &ArchitectureConfig,
    out: &mut Vec<LintViolation>,
) -> Result<()> {
    index.ensure_nodes(conn)?;
    index.ensure_external(conn)?;
    let root = index.workspace_root();
    let collected = index.dependency_registry(conn);
    let fallback = DependencyRegistry::default();
    let registry = collected.unwrap_or(&fallback);
    let nodes = index.nodes.iter().flat_map(|nodes| nodes.values());
    // Modules by language family and by every head segment an import of them can start with: each directory and
    // file name of the path, or the namespace the source declares. A class or type explains nothing.
    let mut definitions: HashMap<(LanguageFamily, &str), Vec<ModuleDefinition<'_>>> =
        HashMap::new();
    for node in nodes.filter(|n| {
        matches!(
            n.kind.as_str(),
            "module" | "module_declaration" | "namespace"
        ) && !(n.is_test || n.generated || index.is_test_location(&n.path, n.line))
    }) {
        let Some(profile) = node
            .language
            .and_then(|l| crate::languages::by_id(l.as_str()))
        else {
            continue;
        };
        let (path, is_file) = (
            node.path.as_str(),
            node.kind == crate::models::tags::NodeKind::Module,
        );
        let (workspace, local) = workspace_path(path);
        let declared = if is_file {
            let qualname = node.qualname.strip_prefix(workspace);
            let qualname = qualname.map(|name| name.trim_start_matches('.'));
            qualname.filter(|name| *name != profile.module_name(local))
        } else {
            Some(node.name.as_str())
        };
        let segments = local.split('/').filter(|_| is_file).chain(declared);
        for head in segments.filter_map(|segment| {
            segment
                .split(['.', '/', ':', '\\'])
                .find(|part| !part.is_empty())
        }) {
            let family = (profile.family(), head);
            let definition = ModuleDefinition { path, declared };
            definitions.entry(family).or_default().push(definition);
        }
    }
    let mut seen = HashSet::new();
    let occurrences = index.external_occurrences.as_deref().unwrap_or_default();
    for occurrence in occurrences {
        let Some(module) = occurrence.import_module.as_deref() else {
            continue;
        };
        let path = occurrence.path.as_str();
        let Some(profile) = index.file_language(path).and_then(crate::languages::by_id) else {
            continue;
        };
        let family = profile.family();
        if !index.scope.in_scope(path)
            || index.is_test_location(path, occurrence.line.unwrap_or(1))
            || Ecosystem::from_family(family.0).is_none()
            || profile.is_stdlib(module)
            || !seen.insert((path, module.to_owned()))
        {
            continue;
        }
        let unmapped = profile
            .normalize_import_with_root(root, path, module)
            .map(|ip| ip.namespace);
        let mapped = normalize_import_with_prefixes(profile, path, module, root, registry)
            .map(|ip| ip.namespace);
        let fallback_coord;
        let declared_coord = match unmapped.as_deref() {
            Some(ns) => ns,
            None => {
                fallback_coord = module
                    .trim_start_matches('\\')
                    .replace("::", ".")
                    .replace(['/', '\\'], ".");
                fallback_coord.as_str()
            }
        };
        let coordinate = mapped.as_deref().unwrap_or(declared_coord);
        fn head_of<'a>(coord: &'a str, fallback: &'a str) -> &'a str {
            coord
                .split(['.', '/', ':', '\\'])
                .find(|seg| !seg.is_empty())
                .unwrap_or(fallback)
        }
        let mapped_head = head_of(coordinate, module);
        let declared_head = head_of(declared_coord, module);
        let defined_buf;
        let defined = if declared_head == mapped_head {
            definitions
                .get(&(family, mapped_head))
                .map_or(&[][..], Vec::as_slice)
        } else {
            defined_buf = definitions
                .get(&(family, mapped_head))
                .into_iter()
                .flatten()
                .chain(
                    definitions
                        .get(&(family, declared_head))
                        .into_iter()
                        .flatten(),
                )
                .copied()
                .collect::<Vec<_>>();
            defined_buf.as_slice()
        };
        let ImportProvenance::Unresolved(manifest) = registry.import_provenance(
            family,
            |file| profile.module_name(file),
            module,
            (coordinate, declared_coord),
            path,
            defined,
        ) else {
            continue;
        };
        let message = format!(
            "import '{module}' resolves to no workspace symbol, is no standard-library module, and is not declared by the nearest manifest ({manifest})"
        );
        let loc = (
            path.to_owned(),
            occurrence.line,
            None,
            Some(module.to_owned()),
        );
        let rule = BuiltinRuleId::UnresolvedImport;
        push_violation(out, cfg, rule, loc, message, rule.decl().fix);
    }
    Ok(())
}
