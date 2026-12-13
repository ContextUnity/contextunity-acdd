//! In-memory rule evaluation over per-rule `fail` / `pass` / `skip` example fixtures.

use super::arch;
use super::catalog::rules::{self, LoadedRule};
use super::docs_lint;
use super::edit_pulse::types::EditPulseLinkFn;
use super::syntax;
use super::types::{ArchSourceProvider, LintIndexData, LintScope, LintViolation};
use crate::db::schema::SCHEMA_DDL;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::models::details::NodeDetailKey;
use crate::models::{
    compact_graph::CompactGraph, stable_hash64, tags::LanguageId, tags::NodeKind, Facts, Node,
};
use crate::typed_facts::TypedFacts;
use acdd_core::lint::{ArchRuleKind, ArchitectureConfig, BuiltinRuleId, RuleExampleFixture};
use acdd_core::path_policy::normalize_rel_path;
use anyhow::Result;
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Request parameters for evaluating rule example fixtures strictly in memory.
pub struct RuleEvalRequest<'a> {
    pub reader: Option<&'a crate::db::CodeMapReader>,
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

#[derive(Debug, Clone, Serialize)]
struct FixtureEvalResult {
    rule_id: String,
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

/// Evaluate all `examples` fixtures on loaded rules strictly in memory via SQLite `:memory:`.
pub fn eval_rules(request: &RuleEvalRequest<'_>) -> Result<Value> {
    let conn_opt = request.reader.map(|r| r.conn());
    let arch_owned = match (conn_opt, request.architecture) {
        (Some(conn), explicit) => rules::resolve_architecture(conn, explicit)?.into_owned(),
        (None, Some(explicit)) => explicit.clone(),
        (None, None) => ArchitectureConfig::default(),
    };
    let loaded = match conn_opt {
        Some(conn) => rules::load_all_rules(conn, &arch_owned)?.rules,
        None => rules::enabled_config_rules(&arch_owned),
    };

    let selected: Vec<&LoadedRule> = loaded
        .iter()
        .filter(|r| {
            request
                .rule_ids
                .is_none_or(|ids| ids.is_empty() || ids.iter().any(|id| id == &r.spec.id))
        })
        .collect();

    let known_zones = arch_owned.zone_names();
    let mut results = Vec::new();
    let mut rules_evaluated = 0usize;
    let mut rules_without_examples = 0usize;

    for loaded_rule in selected {
        let Some(examples) = &loaded_rule.spec.examples else {
            rules_without_examples += 1;
            continue;
        };
        rules_evaluated += 1;
        for (expectation, list) in [
            (FixtureExpectation::Fail, &examples.fail),
            (FixtureExpectation::Pass, &examples.pass),
            (FixtureExpectation::Skip, &examples.skip),
        ] {
            for fixture in list {
                results.push(eval_single_fixture(
                    &arch_owned,
                    &known_zones,
                    loaded_rule,
                    expectation,
                    fixture,
                    request.link_fn,
                )?);
            }
        }
    }

    let fixtures_total = results.len();
    let fixtures_passed = results.iter().filter(|r| r.passed).count();

    Ok(json!({
        "mode": "lint_eval",
        "summary": {
            "rules_evaluated": rules_evaluated,
            "rules_without_examples": rules_without_examples,
            "fixtures_total": fixtures_total,
            "fixtures_passed": fixtures_passed,
            "errors": fixtures_total - fixtures_passed,
        },
        "items": results,
    }))
}

fn eval_single_fixture(
    arch: &ArchitectureConfig,
    known_zones: &BTreeSet<String>,
    loaded_rule: &LoadedRule,
    expectation: FixtureExpectation,
    fixture: &RuleExampleFixture,
    link_fn: EditPulseLinkFn,
) -> Result<FixtureEvalResult> {
    let mut catalog: BTreeMap<String, TypedFacts> = BTreeMap::new();
    let mut in_memory_sources: BTreeMap<String, String> = BTreeMap::new();
    let mut file_langs: Vec<(String, String, bool)> = Vec::new();
    let mut paths = Vec::new();

    for (raw_path, code) in fixture.resolved_files() {
        let norm = normalize_rel_path(raw_path).unwrap_or_else(|| raw_path.to_owned());
        paths.push(norm.clone());
        in_memory_sources.insert(norm.clone(), code.to_owned());
        let is_doc = norm.ends_with(".md") || norm.ends_with(".mdx");
        let (language, facts) = if is_doc {
            let sections = crate::docs::extract_with_details_with_zones(
                &norm,
                code,
                0.0,
                &[],
                Some(known_zones),
            )?;
            let mut docs = Vec::with_capacity(sections.len());
            let mut nodes = Vec::with_capacity(sections.len());
            for (doc, details) in sections {
                let line = details["line"].as_u64().unwrap_or(1) as usize;
                let end_line = details["end_line"].as_u64().unwrap_or(line as u64) as usize;
                nodes.push(Node {
                    native_semantic: None,
                    id: doc.doc_id.clone(),
                    kind: NodeKind::Document,
                    name: doc.section_title.clone(),
                    qualname: doc.doc_id.clone(),
                    path: doc.path.clone(),
                    line,
                    end_line,
                    is_test: false,
                    language: LanguageId::Markdown,
                    generated: false,
                    details,
                });
                docs.push(doc);
            }
            let f = Facts {
                docs,
                nodes,
                ..Default::default()
            };
            ("markdown".to_owned(), TypedFacts::from_public(f))
        } else if let Some(lang) = crate::languages::for_path(Path::new(&norm)).map(|p| p.id()) {
            (
                lang.to_owned(),
                crate::ast::extract_typed(&norm, lang, code)?,
            )
        } else {
            ("unknown".to_owned(), TypedFacts::default())
        };
        file_langs.push((norm.clone(), language, is_doc));
        catalog.insert(norm, facts);
    }

    let graph = link_fn(&catalog, None, None, &DependencyRegistry::default());
    let mut conn = Connection::open_in_memory()?;
    populate_eval_db(&mut conn, &file_langs, &catalog, &graph)?;

    let scope = LintScope::from_request(&conn, None, None)?;
    let mut index = LintIndexData::load_base(&conn, scope)?;
    let doc_findings = if loaded_rule.spec.kind == ArchRuleKind::DocIntegrity {
        let enforced = rules::enforced_set_from_rules(arch, std::slice::from_ref(loaded_rule));
        docs_lint::collect_scoped_doc_findings(&conn, &index, &enforced, None)?
    } else {
        Vec::new()
    };
    let mut violations = Vec::new();
    arch::evaluate_arch_rules(
        &conn,
        &mut index,
        arch,
        &[loaded_rule],
        &doc_findings,
        ArchSourceProvider::InMemory(&in_memory_sources),
        &mut violations,
    )?;
    if loaded_rule.spec.id == BuiltinRuleId::SyntaxCognitiveComplexityExceeded.as_str() {
        let mut scores = syntax::CognitiveScores::new();
        for file in &fixture.baseline_files {
            let norm = normalize_rel_path(&file.path).unwrap_or_else(|| file.path.clone());
            syntax::insert_cognitive_scores(&mut scores, &norm, &file.code);
        }
        let baseline = (!fixture.baseline_files.is_empty()).then_some(&scores);
        syntax::evaluate_builtin_complexity_rule(&conn, &index, arch, baseline, &mut violations)?;
    }

    let matched: Vec<&LintViolation> = violations
        .iter()
        .filter(|v| v.rule_id == loaded_rule.spec.id)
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
        rule_id: loaded_rule.spec.id.clone(),
        expected: expectation.as_str(),
        actual,
        passed,
        name: fixture.name.clone(),
        paths,
        violations_count: count,
        detail,
    })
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

fn populate_eval_db(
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
        let file_is_test = i64::from(crate::models::is_test(path));
        tx.execute(
            "INSERT INTO files(path, status, digest, size, language, is_test, generated, path_hash)
             VALUES (?1, 'indexed', 'eval', 0, ?2, ?3, 0, ?4)",
            params![path, lang, file_is_test, stable_hash64(path) as i64],
        )?;
    }
    let mut node_id_seq = 1i64;
    let graph_ranks = crate::db::writer::entrypoints::cold_ranks(graph, catalog);
    for (path, typed) in catalog {
        let pid = intern_str_id(&tx, &mut path_ids, &mut next_path_id, INSERT_PATH, path)?;
        for node in &typed.facts.nodes {
            let nh = stable_hash64(&node.id) as i64;
            let category = crate::db::writer::entrypoints::effective_category(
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
                    node.line as i64,
                    node.end_line as i64,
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
                    sec.doc_id,
                    sec.path,
                    sec.section_title,
                    sec.doc_type,
                    sec.content,
                    serde_json::to_string(&sec.invariants)?,
                    serde_json::to_string(&sec.referenced_symbols)?,
                    sec.mtime,
                    sec.size as i64,
                    i64::from(sec.is_invariant),
                ],
            )?;
        }
    }
    let (mut ev_ids, mut next_ev) = (BTreeMap::new(), 1i64);
    for edge in &graph.edges {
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
                edge.line as i64,
                ev_id,
                conf_id,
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
            "INSERT OR IGNORE INTO resolution_coverage(path_id, line, expression_id, status, evidence_id)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![pid, cov.line as i64, expr_id, cov.status.as_str(), ev_id],
        )?;
    }
    tx.commit()?;
    Ok(())
}
