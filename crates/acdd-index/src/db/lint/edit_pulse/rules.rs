//! Live single-file architectural rule evaluation for `evaluate_edit_pulse`.
//!
//! Evaluates `AstPattern`, `ForbidDependency`, `AllowOnlyDependencies`, and `SingleOwner`
//! rules via canonical `crate::linker::link_compact_with_typed_registry` and shared
//! predicates in `db::lint::arch` without global graph traversals.

use super::super::arch::{
    check_dependency_edge_violation, check_external_rule_violation,
    check_single_owner_edge_violation, external_source_matches_selector,
    run_ast_pattern_rules_on_files, AstPatternFileCandidate,
};
use super::super::catalog::rules::{
    edge_kind_and_confidence_match_rule, load_all_rules, selector_has_internal_criteria,
    selector_matches_node, LoadedRule,
};
use super::super::types::{extract_external_module_from_evidence, ExternalOccurrence, IndexedNode};
use super::types::{
    is_test_line, severity_priority, EditPulseFinding, EditPulseLinkFn, LiveCodeFile,
};
use crate::languages::dependency_registry::{is_dependency_manifest_filename, DependencyRegistry};
use crate::models::details::NodeDetailKey;
use crate::models::tags::{CoverageStatus, LanguageId, NodeKind};
use crate::models::{Facts, Node};
use crate::typed_facts::TypedFacts;
use acdd_core::lint::{ArchRuleKind, ArchRuleSpec, ArchitectureConfig};
use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(super) fn resolve_live_rules(
    conn: Option<&Connection>,
    explicit: Option<&ArchitectureConfig>,
) -> Result<(ArchitectureConfig, Vec<LoadedRule>)> {
    let mut cfg = explicit.cloned().unwrap_or_default();
    if let Some(c) = conn {
        if explicit.is_none() {
            if let Ok(adapter_json) = c.query_row(
                "SELECT value FROM metadata WHERE key = 'adapter'",
                [],
                |row| row.get::<_, String>(0),
            ) {
                if let Ok(val) = serde_json::from_str::<Value>(&adapter_json) {
                    if let Some(arch_val) = val.get("architecture") {
                        if let Ok(arch) =
                            serde_json::from_value::<ArchitectureConfig>(arch_val.clone())
                        {
                            cfg = arch;
                        }
                    }
                }
            }
        }
        let loaded = load_all_rules(c, &cfg)?;
        return Ok((cfg, loaded.rules));
    }
    let loaded = cfg
        .rules
        .iter()
        .cloned()
        .map(|spec| LoadedRule {
            spec,
            source: super::super::types::RuleSource {
                path: "acdd.yaml".to_owned(),
                line: 1,
            },
        })
        .collect();
    Ok((cfg, loaded))
}

pub(super) fn node_to_indexed(node: &Node) -> IndexedNode {
    let decorators = node
        .details
        .get("decorators")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let explicit_is_public = node.details.get("is_public").and_then(Value::as_bool);
    let receiver_type = node
        .details
        .get(NodeDetailKey::RECEIVER_TYPE)
        .and_then(Value::as_str)
        .map(str::to_owned);
    let impl_trait = node
        .details
        .get(NodeDetailKey::IMPL_TRAIT)
        .and_then(Value::as_str)
        .map(str::to_owned);
    IndexedNode {
        hash: 0,
        id: node.id.clone(),
        path: node.path.clone(),
        kind: node.kind.as_str().to_owned(),
        name: node.name.clone(),
        qualname: node.qualname.clone(),
        language: node.language.as_str().to_owned(),
        line: node.line.max(1),
        end_line: node.end_line.max(node.line).max(1),
        is_test: node.is_test,
        generated: node.generated,
        decorators,
        explicit_is_public,
        receiver_type,
        impl_trait,
    }
}

fn format_rule_msg(spec: &ArchRuleSpec, detail: &str) -> String {
    match spec
        .invariant
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty())
    {
        Some(inv) => format!("[{} ({inv})] {detail}", spec.id),
        None => format!("[{}] {detail}", spec.id),
    }
}

fn load_bounded_dependency_registry(root: &Path, live_code: &[LiveCodeFile]) -> DependencyRegistry {
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    let mut manifests: BTreeSet<PathBuf> = BTreeSet::new();
    for live in live_code {
        let mut dir = Path::new(&live.path)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        loop {
            if visited_dirs.insert(dir.clone()) {
                let abs_dir = if dir.as_os_str().is_empty() {
                    root.to_path_buf()
                } else {
                    root.join(&dir)
                };
                if let Ok(entries) = std::fs::read_dir(&abs_dir) {
                    for entry in entries.flatten() {
                        let name = entry.file_name();
                        let Some(name_str) = name.to_str() else {
                            continue;
                        };
                        if !is_dependency_manifest_filename(name_str) {
                            continue;
                        }
                        let rel = if dir.as_os_str().is_empty() {
                            PathBuf::from(name_str)
                        } else {
                            dir.join(name_str)
                        };
                        if let Ok(checked) = acdd_core::fs::checked_child(root, &rel) {
                            if let Ok(meta) = std::fs::symlink_metadata(&checked) {
                                if meta.is_file() && !meta.file_type().is_symlink() {
                                    manifests.insert(checked);
                                }
                            }
                        }
                    }
                }
            }
            if !dir.pop() {
                break;
            }
        }
    }
    if manifests.is_empty() {
        return DependencyRegistry::bundled_framework_rules();
    }
    let manifest_vec: Vec<PathBuf> = manifests.into_iter().collect();
    DependencyRegistry::try_collect_with_paths(root, None, &manifest_vec)
        .unwrap_or_else(|_| DependencyRegistry::bundled_framework_rules())
}

fn build_live_link_catalog(
    root: &Path,
    conn: Option<&Connection>,
    registry: &DependencyRegistry,
    live_code: &[LiveCodeFile],
    adapter: Option<&crate::scanner::Adapter>,
) -> Result<BTreeMap<String, TypedFacts>> {
    let mut catalog: BTreeMap<String, TypedFacts> = BTreeMap::new();
    let mut live_paths: BTreeSet<&str> = BTreeSet::new();
    let mut ref_keys: BTreeSet<String> = BTreeSet::new();

    for live in live_code {
        live_paths.insert(live.path.as_str());
        catalog.insert(live.path.clone(), live.typed.clone());
        for key in live.typed.reference_keys() {
            if !key.is_empty() {
                ref_keys.insert(key.to_owned());
            }
        }
    }

    if let Some(conn) = conn {
        let keys_json = serde_json::to_string(&ref_keys.iter().collect::<Vec<_>>())?;
        let live_json = serde_json::to_string(&live_paths.iter().collect::<Vec<_>>())?;
        let mut stmt = conn.prepare(
            "SELECT p.path, f.language, n.id, n.kind, n.name, n.qualname,
                    n.line, n.end_line, n.is_test, n.details
             FROM nodes n
             JOIN path_dictionary p ON p.path_id = n.path_id
             JOIN files f ON f.path = p.path
             WHERE p.path NOT IN (SELECT value FROM json_each(?2))
               AND (
                   n.kind IN ('module', 'module_declaration')
                   OR n.name IN (SELECT value FROM json_each(?1))
                   OR n.qualname IN (SELECT value FROM json_each(?1))
                   OR EXISTS (
                       SELECT 1 FROM shared_owners so
                       WHERE so.owner_id = n.path_id AND so.kind_id = 2
                   )
               )",
        )?;
        let rows = stmt.query_map([&keys_json, &live_json], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, Option<String>>(9)?,
            ))
        })?;
        let mut by_path: BTreeMap<String, Vec<Node>> = BTreeMap::new();
        for row in rows {
            let (path, lang, id, kind_str, name, qualname, line, end_line, is_test, details_raw) =
                row?;
            let Some(kind) = NodeKind::parse(&kind_str) else {
                continue;
            };
            let details = match details_raw.as_deref() {
                Some(raw) if !raw.is_empty() => {
                    serde_json::from_str::<Value>(raw).unwrap_or(Value::Null)
                }
                _ => Value::Null,
            };
            let Some(language) = lang.as_deref().and_then(LanguageId::parse) else {
                continue;
            };
            by_path.entry(path.clone()).or_default().push(Node {
                id,
                kind,
                name,
                qualname,
                path,
                language,
                line: line.max(1) as usize,
                end_line: end_line.max(line).max(1) as usize,
                is_test: is_test != 0,
                generated: false,
                details,
                native_semantic: None,
            });
        }
        for (path, nodes) in by_path {
            let facts = Facts {
                nodes,
                ..Default::default()
            };
            catalog.insert(path, TypedFacts::from_public(facts));
        }
        return Ok(catalog);
    }

    // RAM-only mode: discover non-live confined regular non-ignored files via registry import
    // candidates and crate/package roots.
    let mut candidate_paths: BTreeSet<String> = BTreeSet::new();
    const ROOT_FILES: &[&str] = &[
        "src/lib.rs",
        "src/main.rs",
        "lib.rs",
        "main.rs",
        "mod.rs",
        "index.ts",
        "index.js",
        "__init__.py",
    ];
    for live in live_code {
        for r in &live.typed.facts.references {
            if !r.expression.is_empty() {
                for cand in registry.import_file_candidates(Some(root), &live.path, &r.expression) {
                    candidate_paths.insert(cand);
                }
            }
        }
        let mut dir = Path::new(&live.path)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        loop {
            for root_file in ROOT_FILES {
                let rel = if dir.as_os_str().is_empty() {
                    (*root_file).to_owned()
                } else {
                    format!("{}/{}", dir.to_string_lossy().replace('\\', "/"), root_file)
                };
                candidate_paths.insert(rel);
            }
            if !dir.pop() {
                break;
            }
        }
    }
    for cand in candidate_paths {
        if live_paths.contains(cand.as_str())
            || crate::scanner::is_rel_path_ignored(root, &cand, adapter)
        {
            continue;
        }
        let Some(lang) = crate::languages::for_path(Path::new(&cand)).map(|p| p.id()) else {
            continue;
        };
        let Ok(src) = acdd_core::fs::read_confined_regular_utf8(root, Path::new(&cand)) else {
            continue;
        };
        if let Ok(typed) = crate::ast::extract_typed(&cand, lang, &src) {
            catalog.insert(cand, typed);
        }
    }
    Ok(catalog)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn evaluate_live_rules(
    root: &Path,
    conn: Option<&Connection>,
    arch: &ArchitectureConfig,
    loaded_rules: &[LoadedRule],
    live_code: &[LiveCodeFile],
    adapter: Option<&crate::scanner::Adapter>,
    link_fn: Option<EditPulseLinkFn>,
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    if loaded_rules.is_empty() || live_code.is_empty() {
        return Ok(());
    }
    evaluate_ast_pattern_rules(arch, loaded_rules, live_code, out)?;
    evaluate_dependency_and_owner_rules(
        root,
        conn,
        arch,
        loaded_rules,
        live_code,
        adapter,
        link_fn,
        out,
    )
}

fn evaluate_ast_pattern_rules(
    arch: &ArchitectureConfig,
    loaded_rules: &[LoadedRule],
    live_code: &[LiveCodeFile],
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    let ast_rules: Vec<&LoadedRule> = loaded_rules
        .iter()
        .filter(|r| r.spec.kind == ArchRuleKind::AstPattern)
        .collect();
    if ast_rules.is_empty() {
        return Ok(());
    }
    let live_by_path: HashMap<&str, &LiveCodeFile> =
        live_code.iter().map(|f| (f.path.as_str(), f)).collect();
    let candidates: Vec<AstPatternFileCandidate<'_>> = live_code
        .iter()
        .map(|f| AstPatternFileCandidate {
            path: f.path.as_str(),
            lang: f.lang,
            file_is_test: f.file_is_test,
        })
        .collect();

    run_ast_pattern_rules_on_files(
        arch,
        &ast_rules,
        &candidates,
        64,
        std::time::Duration::from_millis(500),
        false,
        |path| {
            let file = live_by_path[path];
            Ok(Cow::Borrowed(file.source.as_str()))
        },
        |path, line| {
            let file = live_by_path[path];
            is_test_line(&file.test_spans, file.file_is_test, line)
        },
        |loaded, path, line, matched_text| {
            let spec = &loaded.spec;
            if let Some(from_sel) = &spec.from {
                if !from_sel.symbols.is_empty() || !from_sel.decorators.is_empty() {
                    let file = live_by_path[path];
                    let matched_node = file.typed.facts.nodes.iter().any(|n| {
                        line >= n.line.max(1)
                            && line <= n.end_line.max(n.line).max(1)
                            && selector_matches_node(
                                from_sel,
                                &node_to_indexed(n),
                                &arch.zones,
                                Some(file.lang),
                            )
                    });
                    if !matched_node {
                        return;
                    }
                }
            }
            out.push(EditPulseFinding::new(
                severity_priority(spec.severity),
                "rule",
                path,
                line,
                format_rule_msg(spec, &format!("forbidden AST pattern `{matched_text}`")),
            ));
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn evaluate_dependency_and_owner_rules(
    root: &Path,
    conn: Option<&Connection>,
    arch: &ArchitectureConfig,
    loaded_rules: &[LoadedRule],
    live_code: &[LiveCodeFile],
    adapter: Option<&crate::scanner::Adapter>,
    link_fn: Option<EditPulseLinkFn>,
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    let Some(link) = link_fn else {
        return Ok(());
    };
    let dep_rules: Vec<&LoadedRule> = loaded_rules
        .iter()
        .filter(|r| {
            matches!(
                r.spec.kind,
                ArchRuleKind::ForbidDependency
                    | ArchRuleKind::AllowOnlyDependencies
                    | ArchRuleKind::SingleOwner
            )
        })
        .collect();
    if dep_rules.is_empty() {
        return Ok(());
    }

    let registry = load_bounded_dependency_registry(root, live_code);
    let catalog = build_live_link_catalog(root, conn, &registry, live_code, adapter)?;
    let owners: BTreeSet<String> = live_code.iter().map(|f| f.path.clone()).collect();
    let graph = link(&catalog, Some(&owners), Some(root), &registry);

    let live_by_path: HashMap<&str, &LiveCodeFile> =
        live_code.iter().map(|f| (f.path.as_str(), f)).collect();
    let mut nodes_by_id: HashMap<&str, IndexedNode> = HashMap::new();
    let mut lang_by_path: HashMap<&str, &str> = HashMap::new();
    for (path, typed) in &catalog {
        for node in &typed.facts.nodes {
            if !node.language.as_str().is_empty() {
                lang_by_path
                    .entry(path.as_str())
                    .or_insert(node.language.as_str());
            }
            nodes_by_id.insert(node.id.as_str(), node_to_indexed(node));
        }
    }

    let is_test_loc = |path: &str, line: usize| -> bool {
        if let Some(live) = live_by_path.get(path) {
            return is_test_line(&live.test_spans, live.file_is_test, line);
        }
        false
    };

    for edge in &graph.edges {
        let src_id: &str = edge.src.as_ref();
        let dst_id: &str = edge.dst.as_ref();
        let (Some(src), Some(dst)) = (nodes_by_id.get(src_id), nodes_by_id.get(dst_id)) else {
            continue;
        };
        if !live_by_path.contains_key(src.path.as_str()) {
            continue;
        }
        let src_lang = lang_by_path.get(src.path.as_str()).copied();
        let dst_lang = lang_by_path.get(dst.path.as_str()).copied();
        let edge_kind: &str = edge.kind.as_str();
        let edge_path: &str = edge.path.as_ref();

        for loaded in &dep_rules {
            let spec = &loaded.spec;
            if !edge_kind_and_confidence_match_rule(edge_kind, edge.confidence.as_str(), spec) {
                continue;
            }
            if !spec.include_tests
                && (src.is_test
                    || dst.is_test
                    || is_test_loc(&src.path, src.line)
                    || is_test_loc(&dst.path, dst.line)
                    || is_test_loc(edge_path, edge.line))
            {
                continue;
            }
            let detail = match spec.kind {
                ArchRuleKind::ForbidDependency => {
                    check_dependency_edge_violation(arch, spec, false, src, src_lang, dst, dst_lang)
                }
                ArchRuleKind::AllowOnlyDependencies => {
                    check_dependency_edge_violation(arch, spec, true, src, src_lang, dst, dst_lang)
                }
                ArchRuleKind::SingleOwner => {
                    if spec.to.as_ref().is_some_and(selector_has_internal_criteria) {
                        check_single_owner_edge_violation(arch, spec, src, src_lang, dst, dst_lang)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(detail) = detail {
                out.push(EditPulseFinding::new(
                    severity_priority(spec.severity),
                    "rule",
                    src.path.clone(),
                    edge.line.max(1),
                    format_rule_msg(spec, &detail),
                ));
            }
        }
    }

    for cov in &graph.coverage {
        let cov_path: &str = cov.path.as_ref();
        if cov.status != CoverageStatus::External.as_str() || !live_by_path.contains_key(cov_path) {
            continue;
        }
        let module_symbol =
            extract_external_module_from_evidence(&cov.evidence).filter(|m| m != &cov.expression);
        let ext = ExternalOccurrence {
            path: cov_path.to_owned(),
            line: Some(cov.line.max(1)),
            symbol: cov.expression.clone(),
            module_symbol,
        };
        let src_lang = lang_by_path.get(cov_path).copied();

        for loaded in &dep_rules {
            let spec = &loaded.spec;
            if !spec.include_tests && is_test_loc(cov_path, cov.line.max(1)) {
                continue;
            }
            if let Some(from_sel) = &spec.from {
                let path_nodes: Vec<&IndexedNode> = nodes_by_id
                    .values()
                    .filter(|n| n.path == cov_path)
                    .collect();
                if !external_source_matches_selector(
                    from_sel,
                    arch,
                    cov_path,
                    src_lang,
                    Some(cov.line.max(1)),
                    path_nodes,
                ) {
                    continue;
                }
            }
            let (allow_only, single_owner) = match spec.kind {
                ArchRuleKind::ForbidDependency => (false, false),
                ArchRuleKind::AllowOnlyDependencies => (true, false),
                ArchRuleKind::SingleOwner => (false, true),
                _ => continue,
            };
            if let Some((detail, _display)) =
                check_external_rule_violation(spec, allow_only, single_owner, &ext)
            {
                out.push(EditPulseFinding::new(
                    severity_priority(spec.severity),
                    "rule",
                    cov_path,
                    cov.line.max(1),
                    format_rule_msg(spec, &detail),
                ));
            }
        }
    }

    Ok(())
}
