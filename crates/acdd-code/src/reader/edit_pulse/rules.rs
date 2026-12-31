//! Live single-file architectural rule evaluation for `evaluate_edit_pulse`.
//!
//! Evaluates `AstPattern`, `ForbidDependency`, `AllowOnlyDependencies`, and `SingleOwner`
//! rules via canonical `crate::linker::link_compact_with_typed_registry` and shared
//! predicates in `spectrum::lint::arch` without global graph traversals.

use super::types::{
    severity_priority, EditPulseFinding, EditPulseLinkFn, LiveCodeFile, PRIORITY_WARN_RULE,
};
use crate::languages::dependency_registry::{is_dependency_manifest_filename, DependencyRegistry};
use crate::lint_contract::{ArchRuleKind, ArchRuleSpec, ArchitectureConfig};
use crate::models::details::live_detail_keys;
use crate::models::tags::{CoverageStatus, LanguageId, NodeKind};
use crate::models::{Facts, Node};
use crate::semantic::typed_facts::TypedFacts;
use crate::spectrum::lint::arch::membership::RuleSelectors;
use crate::spectrum::lint::arch::{
    check_dependency_edge_violation, check_external_rule_violation,
    check_single_owner_edge_violation, external_source_matches_selector,
};
use crate::spectrum::lint::ast_pattern::{
    compile_rules, run_ast_pattern_rules_on_files, scoped_node_covers, AstPatternFileCandidate,
};
use crate::spectrum::lint::catalog::rules::{
    edge_kind_and_confidence_match_rule, load_all_rules, resolve_architecture,
    selector_has_internal_criteria, LoadedRule,
};
use crate::spectrum::lint::types::{
    is_external_symbol_reason, is_test_line, ExternalOccurrence, IndexedNode, NodeLintDetails,
};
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
    let Some(c) = conn else {
        let cfg = explicit.cloned().unwrap_or_default();
        let loaded = crate::spectrum::lint::catalog::rules::enabled_config_rules(&cfg);
        return Ok((cfg, loaded));
    };
    let cfg = resolve_architecture(explicit).into_owned();
    let loaded = load_all_rules(c, &cfg)?;
    Ok((cfg, loaded.rules))
}

pub(super) fn node_to_indexed(node: &Node) -> IndexedNode {
    let details = NodeLintDetails::from_value(&node.details);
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
        decorators: details.decorators,
        pass_through_exempt: details.pass_through_exempt,
        explicit_is_public: details.explicit_is_public,
        receiver_type: details.receiver_type,
        impl_trait: details.impl_trait,
        test_role: details.test_role,
        entrypoint: details.entrypoint,
        details_keys: live_detail_keys(&node.details, node.native_semantic.as_deref()),
        field_type: details.field_type,
        params: details.params,
        param_types: details.param_types,
        return_type: details.return_type,
    }
}

fn rule_finding(
    spec: &ArchRuleSpec,
    path: impl Into<String>,
    line: usize,
    detail: &str,
) -> EditPulseFinding {
    let message = match spec.common.invariant.as_deref() {
        Some(inv) => format!("[{} ({inv})] {detail}", spec.id),
        None => format!("[{}] {detail}", spec.id),
    };
    EditPulseFinding::new(
        severity_priority(spec.severity(), PRIORITY_WARN_RULE),
        "rule",
        path,
        line,
        message,
    )
}

fn load_bounded_dependency_registry(root: &Path, live_code: &[LiveCodeFile]) -> DependencyRegistry {
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    let mut manifests: BTreeSet<PathBuf> = BTreeSet::new();
    for live in live_code {
        let parent = Path::new(&live.path).parent().unwrap_or(Path::new(""));
        for dir in parent.ancestors() {
            if !visited_dirs.insert(dir.to_path_buf()) {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name_str) = name.to_str().filter(|n| is_dependency_manifest_filename(n))
                else {
                    continue;
                };
                let Ok(checked) =
                    acdd_core::fs::confined_io::checked_child(root, &dir.join(name_str))
                else {
                    continue;
                };
                if std::fs::symlink_metadata(&checked)
                    .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
                {
                    manifests.insert(checked);
                }
            }
        }
    }
    let manifest_vec: Vec<PathBuf> = manifests.into_iter().collect();
    DependencyRegistry::try_collect_with_paths(root, None, &manifest_vec) // allow-discard: fall back to bundled framework rules
        .unwrap_or_else(|_| DependencyRegistry::bundled_framework_rules().clone())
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
        ref_keys.extend(
            live.typed
                .reference_keys()
                .into_iter()
                .filter(|key| !key.is_empty())
                .map(str::to_owned),
        );
    }

    let Some(conn) = conn else {
        extract_unindexed_link_neighbors(
            root,
            registry,
            live_code,
            &live_paths,
            adapter,
            &mut catalog,
        );
        return Ok(catalog);
    };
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
        let kind = NodeKind::parse(&row.get::<_, String>(3)?);
        let language = row
            .get::<_, Option<String>>(1)?
            .as_deref()
            .and_then(LanguageId::parse);
        let (Some(kind), Some(language)) = (kind, language) else {
            return Ok(None);
        };
        let details = row
            .get::<_, Option<String>>(9)?
            .filter(|raw| !raw.is_empty())
            .map_or(Value::Null, |raw| {
                serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null)
            });
        let line: i64 = row.get(6)?;
        let end_line: i64 = row.get(7)?;
        Ok(Some(Node {
            id: row.get(2)?,
            kind,
            name: row.get(4)?,
            qualname: row.get(5)?,
            path: row.get(0)?,
            language,
            line: crate::models::sql_usize(line, 1),
            end_line: crate::models::sql_usize(end_line.max(line), 1),
            is_test: row.get::<_, i64>(8)? != 0,
            generated: false,
            details,
            native_semantic: None,
        }))
    })?;
    let mut by_path: BTreeMap<String, Vec<Node>> = BTreeMap::new();
    for node in rows {
        if let Some(node) = node? {
            by_path.entry(node.path.clone()).or_default().push(node);
        }
    }
    for (path, nodes) in by_path {
        let facts = Facts {
            nodes,
            ..Default::default()
        };
        catalog.insert(path, TypedFacts::from_public(facts));
    }
    Ok(catalog)
}

/// RAM-only mode: extract non-live confined regular non-ignored files reached through registry
/// import candidates and crate/package roots.
fn extract_unindexed_link_neighbors(
    root: &Path,
    registry: &DependencyRegistry,
    live_code: &[LiveCodeFile],
    live_paths: &BTreeSet<&str>,
    adapter: Option<&crate::scanner::Adapter>,
    catalog: &mut BTreeMap<String, TypedFacts>,
) {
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
    let mut candidate_paths: BTreeSet<String> = BTreeSet::new();
    for live in live_code {
        for r in &live.typed.facts.references {
            if !r.expression.is_empty() {
                candidate_paths.extend(registry.import_file_candidates(
                    Some(root),
                    &live.path,
                    &r.expression,
                ));
            }
        }
        let parent = Path::new(&live.path).parent().unwrap_or(Path::new(""));
        for dir in parent.ancestors() {
            let prefix = dir.to_string_lossy().replace('\\', "/");
            candidate_paths.extend(ROOT_FILES.iter().map(|root_file| {
                if prefix.is_empty() {
                    (*root_file).to_owned()
                } else {
                    format!("{prefix}/{root_file}")
                }
            }));
        }
    }
    let mut ignores = crate::scanner::IgnoreCache::default();
    for cand in candidate_paths {
        if live_paths.contains(cand.as_str())
            || crate::scanner::is_rel_path_ignored(root, &cand, adapter, &mut ignores)
        {
            continue;
        }
        let Some(lang) = crate::languages::for_path(Path::new(&cand)).map(|p| p.id()) else {
            continue;
        };
        let Ok(src) =
            acdd_core::fs::confined_io::read_confined_regular_utf8(root, Path::new(&cand))
        else {
            continue;
        };
        // allow-discard: skip unparseable neighbor file
        if let Ok(typed) = crate::ast::extract_typed(&cand, lang, &src) {
            catalog.insert(cand, typed);
        }
    }
}

/// Workspace, index, and live-edit inputs every live architecture rule evaluates against.
#[derive(Clone, Copy)]
pub(super) struct LiveRuleContext<'a> {
    pub(super) root: &'a Path,
    pub(super) conn: Option<&'a Connection>,
    pub(super) arch: &'a ArchitectureConfig,
    pub(super) loaded_rules: &'a [LoadedRule],
    pub(super) live_code: &'a [LiveCodeFile],
    pub(super) adapter: Option<&'a crate::scanner::Adapter>,
    pub(super) link_fn: Option<EditPulseLinkFn>,
}

pub(super) fn evaluate_live_rules(
    ctx: &LiveRuleContext<'_>,
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    if ctx.live_code.is_empty() {
        return Ok(());
    }
    if !ctx.loaded_rules.is_empty() {
        evaluate_ast_pattern_rules(ctx.arch, ctx.loaded_rules, ctx.live_code, out)?;
    }
    evaluate_dependency_and_owner_rules(ctx, out)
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
        compile_rules(arch, &ast_rules, &candidates, false)?,
        (
            64,
            acdd_core::contracts::limits::QueryBudgetClass::LiveEditPulse.duration(),
            false,
        ),
        |path| {
            let file = live_by_path[path];
            Ok(Cow::Borrowed(file.source.as_str()))
        },
        |path, line| {
            let file = live_by_path[path];
            is_test_line(&file.test_spans, file.file_is_test, line)
        },
        |from, path, lines| {
            let file = live_by_path[path];
            let covers = scoped_node_covers(from, &arch.zones, Some(file.lang), lines);
            file.typed
                .facts
                .nodes
                .iter()
                .any(|n| covers(&node_to_indexed(n)))
        },
        |loaded, path, line, matched_text| {
            out.push(rule_finding(
                &loaded.spec,
                path,
                line,
                &format!("forbidden AST pattern `{matched_text}`"),
            ));
        },
    )
}

/// A dependency-family rule with its selectors compiled once for the live pass.
type LiveDepRule<'a> = (&'a LoadedRule, RuleSelectors<'a>);

fn check_dep_rule_edge(
    (loaded, sels): &LiveDepRule<'_>,
    src: &IndexedNode,
    src_lang: Option<&str>,
    dst: &IndexedNode,
    dst_lang: Option<&str>,
) -> Option<String> {
    let spec = &loaded.spec;
    match spec.kind {
        ArchRuleKind::ForbidDependency | ArchRuleKind::AllowOnlyDependencies => {
            let allow_only = spec.kind == ArchRuleKind::AllowOnlyDependencies;
            check_dependency_edge_violation(sels, allow_only, src, src_lang, dst, dst_lang)
        }
        ArchRuleKind::SingleOwner
            if spec.to.as_ref().is_some_and(selector_has_internal_criteria) =>
        {
            check_single_owner_edge_violation(sels, src, src_lang, dst, dst_lang)
        }
        _ => None,
    }
}

fn evaluate_live_dependency_edges(
    dep_rules: &[LiveDepRule<'_>],
    edges: &[crate::models::compact_graph::CompactEdge],
    nodes_by_id: &HashMap<&str, IndexedNode>,
    lang_by_path: &HashMap<&str, &str>,
    live_by_path: &HashMap<&str, &LiveCodeFile>,
    out: &mut Vec<EditPulseFinding>,
) {
    let is_test_loc = |path: &str, line: usize| -> bool {
        live_by_path
            .get(path)
            .is_some_and(|live| is_test_line(&live.test_spans, live.file_is_test, line))
    };
    for edge in edges {
        let (Some(src), Some(dst)) = (
            nodes_by_id.get(edge.src.as_ref() as &str),
            nodes_by_id.get(edge.dst.as_ref() as &str),
        ) else {
            continue;
        };
        if !live_by_path.contains_key(src.path.as_str()) {
            continue;
        }
        let src_lang = lang_by_path.get(src.path.as_str()).copied();
        let dst_lang = lang_by_path.get(dst.path.as_str()).copied();
        let edge_in_tests = src.is_test
            || dst.is_test
            || is_test_loc(&src.path, src.line)
            || is_test_loc(&dst.path, dst.line)
            || is_test_loc(edge.path.as_ref(), edge.line);

        for rule in dep_rules {
            let spec = &rule.0.spec;
            if !edge_kind_and_confidence_match_rule(edge.kind, edge.confidence, spec)
                || (!spec.include_tests && edge_in_tests)
            {
                continue;
            }
            if let Some(detail) = check_dep_rule_edge(rule, src, src_lang, dst, dst_lang) {
                out.push(rule_finding(
                    spec,
                    src.path.clone(),
                    edge.line.max(1),
                    &detail,
                ));
            }
        }
    }
}

fn evaluate_live_external_coverage(
    dep_rules: &[LiveDepRule<'_>],
    coverage: &[crate::models::compact_graph::CompactCoverage],
    nodes_by_id: &HashMap<&str, IndexedNode>,
    lang_by_path: &HashMap<&str, &str>,
    live_by_path: &HashMap<&str, &LiveCodeFile>,
    out: &mut Vec<EditPulseFinding>,
) {
    for cov in coverage {
        let cov_path: &str = cov.path.as_ref();
        if cov.status != CoverageStatus::External.as_str()
            || !is_external_symbol_reason(cov.reason)
            || !live_by_path.contains_key(cov_path)
        {
            continue;
        }
        let line = cov.line.max(1);
        let ext = ExternalOccurrence::from_coverage(
            cov_path.to_owned(),
            line,
            cov.expression.clone(),
            cov.reason,
            &cov.evidence,
            cov.in_loop,
        );
        let src_lang = lang_by_path.get(cov_path).copied();
        let cov_in_tests = live_by_path
            .get(cov_path)
            .is_some_and(|live| is_test_line(&live.test_spans, live.file_is_test, line));

        for (loaded, sels) in dep_rules {
            let spec = &loaded.spec;
            let source_excluded = sels.from.as_ref().is_some_and(|from| {
                let path_nodes = nodes_by_id.values().filter(|n| n.path == cov_path);
                !external_source_matches_selector(from, cov_path, src_lang, Some(line), path_nodes)
            });
            if (!spec.include_tests && cov_in_tests) || source_excluded {
                continue;
            }
            let allow_only = spec.kind == ArchRuleKind::AllowOnlyDependencies;
            let single_owner = spec.kind == ArchRuleKind::SingleOwner;
            if let Some((detail, _display)) =
                check_external_rule_violation(spec, sels, allow_only, single_owner, &ext)
            {
                out.push(rule_finding(spec, cov_path, line, &detail));
            }
        }
    }
}

fn evaluate_dependency_and_owner_rules(
    ctx: &LiveRuleContext<'_>,
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    let LiveRuleContext {
        root,
        conn,
        arch,
        loaded_rules,
        live_code,
        adapter,
        link_fn,
    } = *ctx;
    let Some(link) = link_fn else {
        return Ok(());
    };
    // Suppress `in_loop` rules here until live edit evaluates the ADR 0017 site/occurrence predicate;
    // `type_contract` rules are likewise evaluated only by full `acdd lint` over persisted facts.
    let dep_rules: Vec<LiveDepRule<'_>> = loaded_rules
        .iter()
        .filter(|r| {
            r.spec.in_loop.is_none()
                && matches!(
                    r.spec.kind,
                    ArchRuleKind::ForbidDependency
                        | ArchRuleKind::AllowOnlyDependencies
                        | ArchRuleKind::SingleOwner
                )
        })
        .map(|r| (r, RuleSelectors::new(&r.spec, &arch.zones)))
        .collect();
    let stub_rule = arch
        .settings
        .rule(crate::lint_contract::BuiltinRuleId::SyntaxReachableStub);
    let check_stub = stub_rule.enabled()
        && live_code.iter().any(|f| {
            f.typed.facts.nodes.iter().any(|n| {
                n.detail_get(acdd_core::contracts::facts::NodeDetailKey::STUB_KIND)
                    .is_some()
            })
        });
    let check_perf = arch
        .settings
        .rule(crate::lint_contract::BuiltinRuleId::PerfNoIoInLoop)
        .enabled()
        && !live_code.is_empty();
    if dep_rules.is_empty() && !check_stub && !check_perf {
        return Ok(());
    }

    let registry = load_bounded_dependency_registry(root, live_code);
    let catalog = build_live_link_catalog(root, conn, &registry, live_code, adapter)?;
    let owners: BTreeSet<String> = live_code.iter().map(|f| f.path.clone()).collect();
    let graph = link(&catalog, Some(&owners), Some(root), &registry);
    let graph_ranks = crate::store::writer::entrypoints::cold_ranks(&graph, &catalog);

    if !dep_rules.is_empty() {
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
                let mut indexed = node_to_indexed(node);
                indexed.entrypoint = crate::store::writer::entrypoints::effective_category(
                    node.detail_get(acdd_core::contracts::facts::NodeDetailKey::ENTRYPOINT_BASE),
                    graph_ranks.get(node.id.as_str()).copied().flatten(),
                )
                .and_then(crate::models::tags::EntrypointCategory::parse);
                nodes_by_id.insert(node.id.as_str(), indexed);
            }
        }
        evaluate_live_dependency_edges(
            &dep_rules,
            &graph.edges,
            &nodes_by_id,
            &lang_by_path,
            &live_by_path,
            out,
        );
        evaluate_live_external_coverage(
            &dep_rules,
            &graph.coverage,
            &nodes_by_id,
            &lang_by_path,
            &live_by_path,
            out,
        );
    }
    if check_stub || check_perf {
        let (at, built) = ((arch, root), (&catalog, &graph));
        evaluate_live_index_rules(at, built, (owners, registry), (check_stub, check_perf), out)?;
    }
    Ok(())
}

/// The live link graph of `catalog` loaded into an in-memory index, evaluated by the index-backed built-in rules named
/// by `checks` (`syntax.reachable_stub`, `perf.no_io_in_loop`).
fn evaluate_live_index_rules(
    (arch, root): (&ArchitectureConfig, &Path),
    (catalog, graph): (
        &BTreeMap<String, TypedFacts>,
        &crate::models::compact_graph::CompactGraph,
    ),
    (owners, registry): (BTreeSet<String>, DependencyRegistry),
    (check_stub, check_perf): (bool, bool),
    out: &mut Vec<EditPulseFinding>,
) -> Result<()> {
    let files: Vec<(String, String, bool)> = catalog
        .iter()
        .map(|(p, tf)| {
            let lang = tf.facts.nodes.first().map_or("", |n| n.language.as_str());
            (p.clone(), lang.to_owned(), false)
        })
        .collect();
    let mut eval_conn = Connection::open_in_memory()?;
    let eval_catalog = with_text_only_neighbor_annotations(catalog, &owners);
    super::super::eval::populate_eval_db(&mut eval_conn, &files, &eval_catalog, graph)?;
    let scope_paths: Vec<String> = owners.into_iter().collect();
    let scope = crate::spectrum::lint::types::LintScope::from_request(
        &eval_conn,
        None,
        Some(&scope_paths),
    )?;
    let mut index = crate::spectrum::lint::types::LintIndexData::load_base(&eval_conn, scope)?
        .with_workspace_root(Some(root));
    index.preset_dependency_registry(registry);
    let mut violations = Vec::new();
    if check_stub {
        crate::spectrum::lint::hygiene::stub_and_equality::collect_stub_and_equality_violations(
            &eval_conn,
            &index,
            &[crate::lint_contract::BuiltinRuleId::SyntaxReachableStub],
            &mut violations,
        )?;
    }
    if check_perf {
        crate::spectrum::lint::arch::collect_perf_io_violations(
            &eval_conn,
            &mut index,
            arch,
            &mut violations,
        )?;
    }
    for v in violations {
        let rule = (v.rule_id.as_str().parse()).map_or(
            arch.settings
                .rule(crate::lint_contract::BuiltinRuleId::SyntaxReachableStub),
            |id| arch.settings.rule(id),
        );
        out.push(EditPulseFinding::new(
            severity_priority(rule.severity(), PRIORITY_WARN_RULE),
            "rule",
            v.path,
            v.line.unwrap_or(1),
            format!("[{}] {}", v.rule_id, v.message),
        ));
    }
    Ok(())
}

/// `catalog` with the type annotations of persisted neighbor nodes (outside `owners`) removed: the persisted
/// `nodes.details` keeps them as text only, which the strict `local_facts` decoder of the eval index rejects.
fn with_text_only_neighbor_annotations(
    catalog: &BTreeMap<String, TypedFacts>,
    owners: &BTreeSet<String>,
) -> BTreeMap<String, TypedFacts> {
    use acdd_core::contracts::facts::NodeDetailKey as Key;
    let mut out = catalog.clone();
    for typed in out
        .iter_mut()
        .filter_map(|(p, t)| (!owners.contains(p)).then_some(t))
    {
        for map in typed
            .facts
            .nodes
            .iter_mut()
            .filter_map(|n| n.details.as_object_mut())
        {
            for key in [
                Key::RECEIVER_TYPE,
                Key::IMPL_TRAIT,
                "field_type",
                Key::RETURN_TYPE,
                Key::PARAM_TYPES,
            ] {
                map.remove(key);
            }
        }
    }
    out
}
