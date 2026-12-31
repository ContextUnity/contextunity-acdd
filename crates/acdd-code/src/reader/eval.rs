//! In-memory rule evaluation over per-rule `fail` / `pass` / `skip` example fixtures.

use super::edit_pulse::types::EditPulseLinkFn;
use crate::languages::dependency_registry::{
    is_dependency_manifest_filename, DependencyRegistry, ManifestSource, WorkspaceManifestSources,
};
use crate::lint_contract::{
    ArchRuleKind, ArchitectureConfig, BuiltinRuleId, RuleExampleFixture, RuleExamples,
};
use crate::models::details::NodeDetailKey;
use crate::models::FileEntry;
use crate::models::{compact_graph::CompactGraph, stable_hash64};
use crate::semantic::typed_facts::TypedFacts;
use crate::spectrum::lint::arch;
use crate::spectrum::lint::catalog::embedded_examples::embedded_examples;
use crate::spectrum::lint::catalog::rules::{self, LoadedRule};
use crate::spectrum::lint::docs_lint::{self, DocIntegrityFinding};
use crate::spectrum::lint::hygiene::baseline_source::BaselineSource;
use crate::spectrum::lint::registry;
use crate::spectrum::lint::types::{ArchSourceProvider, LintIndexData, LintScope, LintViolation};
use crate::store::schema::SCHEMA_DDL;
use crate::store::writer::graph_persistence::prepare_dependencies;
use acdd_core::path_policy::normalize_rel_path;
use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

/// Request parameters for evaluating rule example fixtures strictly in memory.
pub struct RuleEvalRequest<'a> {
    pub reader: Option<&'a crate::reader::codemap::CodeMapReader>,
    pub architecture: Option<&'a ArchitectureConfig>,
    pub rule_ids: Option<&'a [String]>,
    pub link_fn: EditPulseLinkFn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum FixtureExpectation {
    Fail,
    Pass,
    Skip,
}

impl FixtureExpectation {
    fn as_str(self) -> &'static str {
        match self {
            Self::Fail => "fail",
            Self::Pass => "pass",
            Self::Skip => "skip",
        }
    }

    fn matches(self, violations: usize) -> bool {
        match self {
            Self::Fail => violations > 0,
            Self::Pass | Self::Skip => violations == 0,
        }
    }
}

/// `expected` and `actual` of an item reporting embedded examples that do not apply to the resolved settings.
const NOT_APPLICABLE: &str = "not_applicable";

#[derive(Debug, Clone, Serialize)]
struct FixtureEvalResult {
    rule_id: acdd_core::contracts::ids::RuleId,
    expected: &'static str,
    actual: &'static str,
    passed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    paths: Vec<String>,
    violations_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

impl FixtureEvalResult {
    fn not_applicable(rule_id: &str, reason: String) -> Result<Self> {
        Ok(Self {
            rule_id: acdd_core::contracts::ids::RuleId::new(rule_id)
                .map_err(|e| anyhow::anyhow!("invalid rule_id '{rule_id}': {e}"))?,
            expected: NOT_APPLICABLE,
            actual: NOT_APPLICABLE,
            passed: true,
            name: None,
            paths: Vec::new(),
            violations_count: 0,
            detail: Some(reason),
        })
    }

    fn applicable(&self) -> bool {
        self.actual != NOT_APPLICABLE
    }
}

/// The rule a fixture is evaluated for: a repository rule, or a built-in rule through the evaluator registry.
#[derive(Clone, Copy)]
enum Target<'a> {
    Repository(&'a LoadedRule),
    Builtin(BuiltinRuleId),
}

impl Target<'_> {
    fn id(&self) -> &str {
        match self {
            Self::Repository(rule) => &rule.spec.id,
            Self::Builtin(id) => id.as_str(),
        }
    }
}

struct EvalCx<'a> {
    arch: &'a ArchitectureConfig,
    known_zones: BTreeSet<String>,
    link_fn: EditPulseLinkFn,
}

/// Evaluate all `examples` fixtures of repository rules and built-in rules strictly in memory via SQLite `:memory:`.
///
/// A built-in rule runs its repository-declared `settings:` examples and its embedded examples (built here, from its
/// resolved settings, and only for enabled rules), with or without a code map.
pub fn eval_rules(request: &RuleEvalRequest<'_>) -> Result<Value> {
    let conn_opt = request.reader.map(|r| r.conn());
    let arch_owned = rules::resolve_architecture(request.architecture).into_owned();
    let loaded = match conn_opt {
        Some(conn) => rules::load_all_rules(conn, &arch_owned)?.rules,
        None => rules::enabled_config_rules(&arch_owned),
    };
    let selected = |id: &str| {
        let ids = request.rule_ids;
        ids.is_none_or(|ids| ids.is_empty() || ids.iter().any(|r| r == id))
    };
    let cx = EvalCx {
        known_zones: arch_owned.zone_names(),
        arch: &arch_owned,
        link_fn: request.link_fn,
    };

    let mut results = Vec::new();
    let (mut rules_evaluated, mut rules_without_examples) = (0usize, 0usize);
    for plan in example_plans(&loaded, &arch_owned, selected) {
        let rule_results = evaluate_plan(&cx, plan)?;
        match rule_results.len() {
            0 => rules_without_examples += 1,
            _ => rules_evaluated += usize::from(rule_results.iter().any(|r| r.applicable())),
        }
        results.extend(rule_results);
    }

    let fixtures_total = results.iter().filter(|r| r.applicable()).count();
    let fixtures_passed = results
        .iter()
        .filter(|r| r.applicable() && r.passed)
        .count();

    Ok(json!({
        "mode": "lint_eval",
        "summary": {
            "rules_evaluated": rules_evaluated,
            "rules_without_examples": rules_without_examples,
            "fixtures_total": fixtures_total,
            "fixtures_passed": fixtures_passed,
            "fixtures_not_applicable": results.len() - fixtures_total,
            "errors": fixtures_total - fixtures_passed,
        },
        "items": results,
    }))
}

/// A rule with its example sets (declared, then embedded), or the reason its embedded examples do not apply.
type Plan<'a> = (Target<'a>, Vec<RuleExamples>, Option<String>);

/// The plans of the selected repository rules and enabled built-in rules; embedded examples are built here.
fn example_plans<'a>(
    loaded: &'a [LoadedRule],
    arch: &ArchitectureConfig,
    selected: impl Fn(&str) -> bool,
) -> Vec<Plan<'a>> {
    let repository = loaded
        .iter()
        .filter(|r| r.spec.kind != ArchRuleKind::Builtin && selected(&r.spec.id));
    let mut plans: Vec<Plan<'a>> = repository
        .map(|rule| {
            let examples = rule.spec.examples.iter().cloned().collect();
            (Target::Repository(rule), examples, None)
        })
        .collect();
    let declares = |path: &str, code: &str, name: &str| {
        let facts = fixture_file_facts(path, code, false, &BTreeSet::new());
        facts.is_ok_and(|(_, t)| {
            t.facts.errors.is_empty() && t.facts.nodes.iter().any(|n| n.name == name)
        })
    };
    for &id in BuiltinRuleId::ALL {
        let rule = arch.settings.rule(id);
        if !rule.enabled() || !selected(id.as_str()) {
            continue;
        }
        let mut examples: Vec<RuleExamples> = rule.examples().into_iter().cloned().collect();
        let mut reason = None;
        match embedded_examples(arch, id, &declares) {
            Some(Ok(embedded)) => examples.push(embedded),
            Some(Err(why)) => reason = Some(why),
            None => {}
        }
        plans.push((Target::Builtin(id), examples, reason));
    }
    plans
}

/// Evaluates every fixture of one rule, with one `not_applicable` item when its embedded examples do not apply.
fn evaluate_plan(
    cx: &EvalCx<'_>,
    (target, example_sets, reason): Plan<'_>,
) -> Result<Vec<FixtureEvalResult>> {
    let mut results = Vec::new();
    for examples in &example_sets {
        let buckets = [
            (FixtureExpectation::Fail, &examples.fail),
            (FixtureExpectation::Pass, &examples.pass),
            (FixtureExpectation::Skip, &examples.skip),
        ];
        for (expectation, fixtures) in buckets {
            for fixture in fixtures {
                results.push(eval_single_fixture(cx, target, expectation, fixture)?);
            }
        }
    }
    if let Some(why) = reason {
        results.push(FixtureEvalResult::not_applicable(target.id(), why)?);
    }
    Ok(results)
}

fn eval_single_fixture(
    cx: &EvalCx<'_>,
    target: Target<'_>,
    expectation: FixtureExpectation,
    fixture: &RuleExampleFixture,
) -> Result<FixtureEvalResult> {
    let mut catalog: BTreeMap<String, TypedFacts> = BTreeMap::new();
    let mut in_memory_sources: BTreeMap<String, String> = BTreeMap::new();
    let mut file_langs: Vec<(String, String, bool)> = Vec::new();
    let mut paths = Vec::new();

    for file in &fixture.baseline_files {
        normalize_rel_path(&file.path).with_context(|| {
            format!(
                "baseline path '{}' is not a workspace-relative path",
                file.path
            )
        })?;
    }
    for (raw_path, code) in fixture.resolved_files() {
        let norm = normalize_rel_path(raw_path).with_context(|| {
            format!("example path '{raw_path}' is not a workspace-relative path")
        })?;
        paths.push(norm.clone());
        in_memory_sources.insert(norm.clone(), code.to_owned());
        let is_doc = norm.ends_with(".md") || norm.ends_with(".mdx");
        let (language, facts) = fixture_file_facts(&norm, code, is_doc, &cx.known_zones)?;
        file_langs.push((norm.clone(), language, is_doc));
        catalog.insert(norm, facts);
    }

    let manifests: Vec<ManifestSource<'_>> = (in_memory_sources.iter())
        .filter(|(path, _)| {
            is_dependency_manifest_filename(path.rsplit('/').next().unwrap_or(path))
        })
        .map(|(path, source)| ManifestSource { path, source })
        .collect();
    let workspace = WorkspaceManifestSources {
        name: "",
        manifests: &manifests,
    };
    let registry = DependencyRegistry::try_collect_from_sources([workspace])?;
    let graph = (cx.link_fn)(&catalog, None, None, &registry);
    let mut conn = Connection::open_in_memory()?;
    populate_eval_db(&mut conn, &file_langs, &catalog, &graph)?;

    let scope = LintScope::from_request(&conn, None, None)?;
    let mut index = LintIndexData::load_base(&conn, scope)?.with_public_surface_roots(
        crate::spectrum::lint::types::collect_public_surface_roots(cx.arch),
    );
    index.preset_dependency_registry(registry);
    let arch = cx.arch;
    let sources = ArchSourceProvider::InMemory(&in_memory_sources);
    let mut violations = Vec::new();
    match target {
        Target::Repository(rule) => {
            let doc_findings = if rule.spec.kind == ArchRuleKind::DocIntegrity {
                let enforced = rules::enforced_set_from_rules(arch, std::slice::from_ref(rule));
                docs_lint::collect_scoped_doc_findings(&conn, &index, &enforced)?
            } else {
                Vec::new()
            };
            let rules = [rule];
            arch::evaluate_arch_rules(
                &conn,
                &mut index,
                arch,
                &rules,
                &doc_findings,
                sources,
                &mut violations,
            )?;
        }
        Target::Builtin(id) => {
            let (findings, rule_loading) = builtin_doc_inputs(&conn, &index, arch, id)?;
            let covered = HashSet::new();
            let mut run = registry::Cx {
                conn: &conn,
                index: &mut index,
                arch,
                sources,
                diff: None,
                baseline: if fixture.baseline_files.is_empty() {
                    BaselineSource::None
                } else {
                    BaselineSource::Files(&fixture.baseline_files)
                },
                docs: registry::DocInputs {
                    findings: &findings,
                    covered: &covered,
                    rule_loading: &rule_loading,
                },
                reuse_hints: Vec::new(),
                partial: Vec::new(),
            };
            registry::run(&mut run, [id], &mut violations)?;
        }
    }

    let matched: Vec<&LintViolation> = violations
        .iter()
        .filter(|v| v.rule_id.as_str() == target.id())
        .collect();
    let count = matched.len();
    let passed = expectation.matches(count);
    let actual = if count > 0 { "fail" } else { "pass" };
    let detail = (!passed).then(|| {
        if count == 0 {
            format!(
                "expected at least 1 violation for '{}' fixture, got 0",
                expectation.as_str()
            )
        } else {
            let msgs = matched
                .iter()
                .map(|v| format!("{}:{}: {}", v.path, v.line.unwrap_or(1), v.message))
                .collect::<Vec<_>>()
                .join("; ");
            format!(
                "expected 0 violations for '{}' fixture, got {count}: {msgs}",
                expectation.as_str()
            )
        }
    });

    Ok(FixtureEvalResult {
        rule_id: acdd_core::contracts::ids::RuleId::new(target.id())
            .map_err(|e| anyhow::anyhow!("invalid rule_id '{}': {e}", target.id()))?,
        expected: expectation.as_str(),
        actual,
        passed,
        name: fixture.name.clone(),
        paths,
        violations_count: count,
        detail,
    })
}

/// The document and rule-loading findings built-in rule `id` reports, each collected only for the family reporting it
/// (the registry's family selection, as in live lint), so a fixture of another rule never runs those passes.
fn builtin_doc_inputs(
    conn: &Connection,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    id: BuiltinRuleId,
) -> Result<(Vec<DocIntegrityFinding>, Vec<LintViolation>)> {
    let loaded = matches!(
        registry::evaluator(id),
        registry::Evaluator::DocFindings | registry::Evaluator::RuleLoading
    )
    .then(|| rules::load_all_rules(conn, arch))
    .transpose()?;
    let findings = if registry::evaluator(id) == registry::Evaluator::DocFindings {
        let enforced = rules::enforced_set_from_rules(
            arch,
            loaded.as_ref().map_or(&[], |l| l.rules.as_slice()),
        );
        docs_lint::collect_scoped_doc_findings(conn, index, &enforced)?
    } else {
        Vec::new()
    };
    let violations = if registry::evaluator(id) == registry::Evaluator::RuleLoading {
        loaded.map(|l| l.violations).unwrap_or_default()
    } else {
        Vec::new()
    };
    Ok((findings, violations))
}

/// The language and facts of one fixture file, extracted by the producer live indexing uses (so its diagnostics,
/// document sections, and invariants match); files without a language profile have none.
fn fixture_file_facts(
    norm: &str,
    code: &str,
    is_doc: bool,
    zones: &BTreeSet<String>,
) -> Result<(String, TypedFacts)> {
    let profile = crate::languages::for_path(Path::new(norm)).map(|p| p.id());
    let Some(language) = is_doc
        .then_some(crate::models::tags::LanguageId::Markdown.as_str())
        .or(profile)
    else {
        return Ok(("unknown".to_owned(), TypedFacts::default()));
    };
    let file = FileEntry {
        path: norm.to_owned(),
        digest: "eval".to_owned(),
        bytes: code.len() as u64,
        mtime_ns: 0,
        identity: [0; 3],
        language: language.to_owned(),
        is_doc,
        role: acdd_core::file_roles::classify_path(norm),
    };
    let typed = crate::pipeline::extract_source_facts(&file, code, Some(zones))?;
    Ok((language.to_owned(), typed))
}

fn intern_str_id(
    tx: &rusqlite::Transaction<'_>,
    map: &mut BTreeMap<String, i64>,
    next_id: &mut i64,
    insert_sql: &str,
    value: &str,
) -> Result<i64> {
    if let Some(&id) = map.get(value) {
        return Ok(id);
    }
    let id = *next_id;
    *next_id += 1;
    tx.execute(insert_sql, params![id, value])?;
    map.insert(value.to_owned(), id);
    Ok(id)
}

pub(crate) fn populate_eval_db(
    conn: &mut Connection,
    files: &[(String, String, bool)],
    catalog: &BTreeMap<String, TypedFacts>,
    graph: &CompactGraph,
) -> Result<()> {
    const INSERT_PATH: &str = "INSERT INTO path_dictionary(path_id, path) VALUES (?1, ?2)";
    const INSERT_EV: &str = "INSERT INTO coverage_evidence(evidence_id, evidence) VALUES (?1, ?2)";
    const INSERT_EXPR: &str =
        "INSERT INTO coverage_expressions(expression_id, expression) VALUES (?1, ?2)";

    conn.execute_batch(SCHEMA_DDL)?;
    let tx = conn.transaction()?;
    let (mut path_ids, mut next_path_id) = (BTreeMap::new(), 1i64);
    for (path, lang, _is_doc) in files {
        intern_str_id(&tx, &mut path_ids, &mut next_path_id, INSERT_PATH, path)?;
        let role = acdd_core::file_roles::classify_path(path);
        let file_is_test = i64::from(role.is_test());
        tx.execute(
            "INSERT INTO files(path, status, digest, size, language, is_test, generated, path_hash, file_role)
             VALUES (?1, 'indexed', 'eval', 0, ?2, ?3, 0, ?4, ?5)",
            params![path, lang, file_is_test, stable_hash64(path) as i64, role.as_str()],
        )?;
        tx.execute(
            "INSERT INTO local_facts(path, source_digest, language, is_test, generated, facts_blob)
             VALUES (?1, 'eval', ?2, ?3, 0, ?4)",
            params![
                path,
                lang,
                file_is_test,
                crate::semantic::typed_facts::encode_facts(&catalog[path])?
            ],
        )?;
        for error in &catalog[path].facts.errors {
            tx.execute(
                "INSERT INTO errors VALUES(?1, ?2, ?3)",
                params![error.path, error.line, error.message],
            )?;
        }
    }
    let mut node_id_seq = 1i64;
    let graph_ranks = crate::store::writer::entrypoints::cold_ranks(graph, catalog);
    for (path, typed) in catalog {
        let pid = intern_str_id(&tx, &mut path_ids, &mut next_path_id, INSERT_PATH, path)?;
        for node in &typed.facts.nodes {
            let nh = stable_hash64(&node.id) as i64;
            let category = crate::store::writer::entrypoints::effective_category(
                node.detail_get(NodeDetailKey::ENTRYPOINT_BASE),
                graph_ranks.get(node.id.as_str()).copied().flatten(),
            );
            let details = serde_json::to_string(
                &node
                    .navigation_details_with_documentation(&node.details)
                    .persisted(None, category, false),
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO nodes(node_id, id, kind, name, qualname, path_id, line, end_line, is_test, language, generated, details, node_hash, owner_path_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?6)",
                params![
                    node_id_seq,
                    node.id,
                    node.kind.as_str(),
                    node.name,
                    node.qualname,
                    pid,
                    node.line,
                    node.end_line,
                    node.is_test as i64,
                    node.language.as_str(),
                    node.generated as i64,
                    details,
                    nh,
                ],
            )?;
            node_id_seq += 1;
        }
        for sec in &typed.facts.docs {
            tx.execute(
                "INSERT OR IGNORE INTO doc_sections(doc_id, path, section_title, doc_type, content, invariants, referenced_symbols, mtime, size, is_invariant)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    sec.doc_id.as_str(),
                    sec.path,
                    sec.section_title,
                    sec.doc_type,
                    sec.content,
                    serde_json::to_string(&sec.invariants)?,
                    serde_json::to_string(&sec.referenced_symbols)?,
                    sec.mtime,
                    sec.size,
                    i64::from(sec.is_invariant),
                ],
            )?;
        }
    }
    let (mut ev_ids, mut next_ev) = (BTreeMap::new(), 1i64);
    for (ordinal, edge) in (0i64..).zip(&graph.edges) {
        let pid = intern_str_id(
            &tx,
            &mut path_ids,
            &mut next_path_id,
            INSERT_PATH,
            edge.path.as_ref(),
        )?;
        let ev_id = intern_str_id(
            &tx,
            &mut ev_ids,
            &mut next_ev,
            INSERT_EV,
            edge.evidence.as_str(),
        )?;
        let conf_id = intern_str_id(
            &tx,
            &mut ev_ids,
            &mut next_ev,
            INSERT_EV,
            edge.confidence.as_str(),
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO edges(src_hash, kind, dst_hash, path_id, line, evidence_id, confidence_id, occurrence_count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
            params![
                stable_hash64(edge.src.as_ref()) as i64,
                edge.kind.as_str(),
                stable_hash64(edge.dst.as_ref()) as i64,
                pid,
                edge.line,
                ev_id,
                conf_id,
            ],
        )?;
        tx.execute(
            "INSERT INTO edge_occurrences(owner_id, ordinal, src_hash, dst_hash, kind, line, evidence_id, confidence_id, in_loop)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                pid,
                ordinal,
                stable_hash64(edge.src.as_ref()) as i64,
                stable_hash64(edge.dst.as_ref()) as i64,
                edge.kind.as_str(),
                edge.line,
                ev_id,
                conf_id,
                i64::from(edge.in_loop),
            ],
        )?;
    }
    let (mut expr_ids, mut next_expr) = (BTreeMap::new(), 1i64);
    for cov in &graph.coverage {
        let pid = intern_str_id(
            &tx,
            &mut path_ids,
            &mut next_path_id,
            INSERT_PATH,
            cov.path.as_ref(),
        )?;
        let ev_id = intern_str_id(
            &tx,
            &mut ev_ids,
            &mut next_ev,
            INSERT_EV,
            cov.evidence.as_ref(),
        )?;
        let expr_id = intern_str_id(
            &tx,
            &mut expr_ids,
            &mut next_expr,
            INSERT_EXPR,
            &cov.expression,
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO resolution_coverage(path_id, line, span, expression_id, status, evidence_id, reason_id, in_loop)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                pid,
                cov.line,
                cov.span,
                expr_id,
                cov.status.as_str(),
                ev_id,
                cov.reason.id(),
                i64::from(cov.in_loop),
            ],
        )?;
    }
    let endpoint = |id: &str| Some(stable_hash64(id) as i64);
    let resolved: Vec<_> = graph
        .edges
        .iter()
        .map(|e| (endpoint(e.src.as_ref()), endpoint(e.dst.as_ref())))
        .collect();
    let dependencies = prepare_dependencies(graph, catalog, None, &resolved)?;
    for rows in dependencies.chunk_by(|a, b| a.owner == b.owner) {
        let owner = intern_str_id(
            &tx,
            &mut path_ids,
            &mut next_path_id,
            INSERT_PATH,
            rows[0].owner,
        )?;
        for (ordinal, row) in rows.iter().enumerate() {
            tx.execute(
                "INSERT INTO dependencies VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    owner,
                    ordinal,
                    row.target_hash,
                    row.kind,
                    row.symbol,
                    row.resolution
                ],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Built-in eval runs the document-findings and rule-loading passes only for a fixture of the family reporting
    /// them: with the tables those passes read dropped, preparing another rule's fixture still succeeds.
    #[test]
    fn builtin_eval_skips_document_passes_of_other_families() -> Result<()> {
        let mut conn = Connection::open_in_memory()?;
        populate_eval_db(&mut conn, &[], &BTreeMap::new(), &CompactGraph::default())?;
        let index = LintIndexData::load_base(&conn, LintScope::from_request(&conn, None, None)?)?;
        conn.execute_batch("DROP TABLE errors; DROP TABLE nodes")?;
        let arch = ArchitectureConfig::default();
        for (id, runs) in [
            (BuiltinRuleId::SyntaxCognitiveComplexityExceeded, false),
            (BuiltinRuleId::DuplicatesExact, false),
            (BuiltinRuleId::DocsStoredError, true),
            (BuiltinRuleId::DocsUnusedArchZone, true),
        ] {
            let prepared = builtin_doc_inputs(&conn, &index, &arch, id);
            assert_eq!(prepared.is_err(), runs, "{id}");
        }
        Ok(())
    }
}
