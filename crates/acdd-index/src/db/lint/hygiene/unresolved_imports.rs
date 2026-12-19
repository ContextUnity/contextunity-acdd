//! `arch.unresolved_import`: imports that no workspace symbol, standard library, or manifest dependency explains.

use crate::db::lint::design_depth::common::{is_node_excluded, push_violation};
use crate::db::lint::types::{LintIndexData, LintViolation};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::types::Ecosystem;
use acdd_lint::{ArchitectureConfig, BuiltinRuleId};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashSet;
use std::path::Path;

/// Reports each import with no indexed provider whose root names no workspace namespace or type, is no
/// standard-library module, and is declared by no manifest of the importing file's nearest manifest scope; languages
/// without ecosystem manifests and scopes with an unparsable manifest are never reported.
pub(in crate::db::lint) fn collect_unresolved_import_violations(
    conn: &Connection,
    index: &mut LintIndexData,
    cfg: &ArchitectureConfig,
    root: Option<&Path>,
    out: &mut Vec<LintViolation>,
) -> Result<()> {
    index.ensure_nodes(conn)?;
    index.ensure_external(conn)?;
    let collected = index.dependency_registry(conn, root);
    let fallback = DependencyRegistry::default();
    let registry = collected.unwrap_or(&fallback);
    let nodes = index.nodes.iter().flat_map(|nodes| nodes.values());
    let workspace_names: HashSet<&str> = nodes
        .filter(|n| {
            matches!(
                n.kind.as_str(),
                "module"
                    | "module_declaration"
                    | "namespace"
                    | "class"
                    | "struct"
                    | "enum"
                    | "trait"
                    | "interface"
                    | "type"
                    | "impl"
            ) && !is_node_excluded(index, n)
        })
        .map(|n| n.name.as_str())
        .collect();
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
        let separator = profile.type_syntax().separator;
        // Indexed modules are dot-joined; restore the language's separator only when its symbol spells it.
        let restored = occurrence
            .symbol
            .contains(separator)
            .then(|| module.replace('.', separator));
        let module = restored.as_deref().unwrap_or(module);
        let head = module.split(separator).next();
        if !index.scope.in_scope(path)
            || index.is_test_location(path, occurrence.line.unwrap_or(1))
            || head.is_some_and(|head| workspace_names.contains(head))
            || Ecosystem::from_family(family.0).is_none()
            || profile.is_stdlib(module)
            || !seen.insert((path, module.to_owned()))
        {
            continue;
        }
        let Some(manifest) = registry.undeclared_by_nearest_manifest(family, module, path) else {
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
