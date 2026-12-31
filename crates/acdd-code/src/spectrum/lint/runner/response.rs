//! Lint cache keys, violation sorting/filtering, response paging, and runner tests.

use crate::lint_contract::{LintCategory, LintSeverity};
use crate::spectrum::lint::allow;
use crate::spectrum::lint::types::{
    LintDiffContext, LintReport, LintRequest, LintScope, LintViolation,
};
use crate::store::lattice::LintLattice;
use crate::store::paging;
use acdd_core::format::hash::sha256_serde_json_hex;
use anyhow::Result;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

pub(super) struct KeyBasis {
    pub(super) generation: String,
    /// Ratchet rules read blobs of the baseline ref (`HEAD` when unset), so its commit OID is key content.
    pub(super) baseline: Option<Result<String, String>>,
}

pub(super) fn key_basis(
    conn: &dyn LintLattice,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
) -> Result<KeyBasis> {
    let generation = conn.generation(request.page)?;
    let baseline = request.workspace_root.map(|root| {
        let rev = diff.and_then(|d| d.baseline_ref).unwrap_or("HEAD");
        acdd_core::git::resolve_git_commit(root, rev).map_err(|e| e.to_string())
    });
    Ok(KeyBasis {
        generation,
        baseline,
    })
}

/// The cache key of the unfiltered full 6-category workspace superset report.
pub(super) fn superset_key(
    basis: &KeyBasis,
    request: &LintRequest<'_>,
    persisted: bool,
) -> Result<String> {
    Ok(sha256_serde_json_hex(&json!({
        "kind": "superset",
        "generation": basis.generation,
        "baseline": basis.baseline,
        "categories": LintCategory::ALL.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "architecture": request.architecture,
        "workspace_root": request.workspace_root,
        "engine": persisted.then(engine_build),
    }))?)
}

/// The single cache key of a lint report request; `persisted` keys also bind the engine build.
pub(super) fn report_key(
    basis: &KeyBasis,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
    persisted: bool,
) -> Result<String> {
    Ok(sha256_serde_json_hex(&json!({
        "generation": basis.generation,
        "baseline": basis.baseline,
        "target": request.target,
        "paths": request.paths,
        "categories": request.categories.map(|c| c.iter().map(|c| c.as_str()).collect::<Vec<_>>()),
        "rule_ids": request.rule_ids,
        "minimum_severity": request.minimum_severity.map(|s| s.as_str()),
        "architecture": request.architecture,
        "workspace_root": request.workspace_root,
        "diff": diff.map(|d| json!([d.diff_paths, d.baseline_ref, d.deferred_public_seams, d.custom_allow_path, d.no_baseline, d.staged])),
        "engine": persisted.then(engine_build),
    }))?)
}

/// The package version and running executable's size and modification time.
fn engine_build() -> Value {
    let exe = std::env::current_exe().and_then(std::fs::metadata);
    let stamp = exe.ok().map(|m| (m.len(), m.modified().ok()));
    json!([env!("CARGO_PKG_VERSION"), format!("{stamp:?}")])
}

pub(crate) fn filter_and_sort_violations(
    violations: &mut Vec<LintViolation>,
    scope: &LintScope,
    request: &LintRequest<'_>,
    minimum_severity: LintSeverity,
) {
    violations.retain(|v| !scope.is_excluded_linked_workspace(&v.path));
    if request.paths.is_some() {
        violations.retain(|v| scope.in_scope(&v.path));
    }
    if let Some(rule_ids) = request.rule_ids.filter(|ids| !ids.is_empty()) {
        violations.retain(|v| rule_ids.iter().any(|id| id == v.rule_id.as_str()));
    }
    violations.retain(|v| v.severity.meets_threshold(minimum_severity));
    violations.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.unwrap_or(0).cmp(&b.line.unwrap_or(0)))
            .then_with(|| a.column.cmp(&b.column))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
            .then_with(|| a.message.cmp(&b.message))
            .then_with(|| a.symbol.cmp(&b.symbol))
            .then_with(|| a.category.cmp(&b.category))
    });
    violations.dedup();
}

pub(crate) fn build_lint_response(
    report: &LintReport,
    request: &LintRequest<'_>,
    partitioned: &allow::Partitioned,
) -> Result<Value> {
    let violations = partitioned.visible.as_slice();
    let LintReport {
        categories,
        rules_evaluated,
        reuse_hints: diff_reuse_hints,
        skipped_rules,
        partial_rules,
        generation,
        ..
    } = report;
    let minimum_severity = request.minimum_severity.unwrap_or(LintSeverity::Warn);
    let mut errors = 0usize;
    let mut warnings = 0usize;
    let mut by_category = Map::new();
    for cat in categories {
        by_category.insert(cat.as_str().to_owned(), json!(0));
    }
    for v in violations {
        match v.severity {
            LintSeverity::Error => errors += 1,
            LintSeverity::Warn => warnings += 1,
        }
        let key = v.category.as_str();
        let next = by_category.get(key).and_then(Value::as_u64).unwrap_or(0) + 1;
        by_category.insert(key.to_owned(), json!(next));
    }

    let total = violations.len();
    let start = request.page.offset.min(total);
    let end = start.saturating_add(request.page.limit).min(total);
    let paged_items: Vec<Value> = violations[start..end]
        .iter()
        .map(serde_json::to_value)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let page = paging::value(paged_items, total, request.page, generation);

    let mut response = json!({
        "mode": "lint",
        "target": request.target.unwrap_or(""),
        "categories": categories.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "minimum_severity": minimum_severity.as_str(),
        "summary": {
            "total": total,
            "errors": errors,
            "warnings": warnings,
            "rules_evaluated": rules_evaluated,
            "by_category": Value::Object(by_category),
        },
        "items": page["items"],
        "total": page["total"],
        "offset": page["offset"],
        "limit": page["limit"],
        "has_more": page["has_more"],
        "next_offset": page["next_offset"],
        "generation": page["generation"],
    });
    for (key, count) in [
        ("suppressed", partitioned.suppressed.len()),
        ("suppressed_by_dominance", partitioned.dominated),
    ] {
        if count > 0 {
            response["summary"][key] = json!(count);
        }
    }
    if !skipped_rules.is_empty() {
        response["skipped_rules"] = json!(skipped_rules);
    }
    if !partial_rules.is_empty() {
        response["partial_rules"] = json!(partial_rules);
    }
    if !diff_reuse_hints.is_empty() {
        response["diff_reuse_hints"] = json!(diff_reuse_hints);
    }
    Ok(response)
}

pub(crate) fn resolve_categories(requested: Option<&[LintCategory]>) -> Vec<LintCategory> {
    let source = requested
        .filter(|cats| !cats.is_empty())
        .unwrap_or(&LintCategory::DEFAULT_VERIFY);
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(source.len());
    for &cat in source {
        if seen.insert(cat) {
            out.push(cat);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint_contract::BuiltinRuleId;
    use crate::spectrum::lint::runner::{
        can_slice_superset, CacheLookup, LintReportCache, ReportReuse,
    };
    use crate::spectrum::lint::types::LintIndexData;
    use crate::spectrum::lint::SkippedRule;
    use crate::store::commitments::{write_metadata, MetadataKey};
    use acdd_core::config::LinkedWorkspace;
    use acdd_core::response::QueryOptions;
    use rusqlite::Connection;
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    fn test_conn_with_linked_workspaces(workspaces: &[LinkedWorkspace]) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE files (path TEXT PRIMARY KEY);",
        )
        .unwrap();
        write_metadata(
            &conn,
            MetadataKey::AdapterLinkedWorkspaces,
            &serde_json::to_string(workspaces).unwrap(),
        )
        .unwrap();
        conn
    }

    #[test]
    fn lint_scope_excludes_linked_workspaces_unless_lint_true() {
        let workspaces = vec![
            LinkedWorkspace {
                name: "readonly_dep".to_owned(),
                path: PathBuf::from("/tmp/readonly_dep"),
                roots: vec![],
                ignored_names: BTreeSet::new(),
                lint: false,
            },
            LinkedWorkspace {
                name: "linted_dep".to_owned(),
                path: PathBuf::from("/tmp/linted_dep"),
                roots: vec![],
                ignored_names: BTreeSet::new(),
                lint: true,
            },
        ];
        let conn = test_conn_with_linked_workspaces(&workspaces);
        let scope = LintScope::from_request(&conn, None, None).unwrap();

        assert!(scope.in_scope("docs/README.md"));
        assert!(!scope.in_scope("[readonly_dep]/docs/README.md"));
        assert!(scope.is_excluded_linked_workspace("[readonly_dep]/docs/README.md"));
        assert!(scope.in_scope("[linted_dep]/docs/README.md"));
        assert!(!scope.is_excluded_linked_workspace("[linted_dep]/docs/README.md"));
    }

    #[test]
    fn dependency_registry_is_collected_once_and_shared_across_rule_families() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/languages/manifests/rust");
        let conn = test_conn_with_linked_workspaces(&[]);
        conn.execute_batch("DROP TABLE files;").unwrap();
        crate::store::schema::initialize_code_map_schema(&conn).unwrap();
        let scope = LintScope::from_request(&conn, None, None).unwrap();
        let index = LintIndexData::load_base(&conn, scope)
            .unwrap()
            .with_workspace_root(Some(&root));
        let forked = index.fork();
        // The first requester (syntax family) fixes the registry; the arch family and forked lanes share it.
        let syntax = index.dependency_registry(&conn).unwrap();
        let arch = forked.dependency_registry(&conn).unwrap();
        assert!(std::ptr::eq(syntax, arch));

        // Liveness is loaded once and shared across forked lint lanes.
        let live_conn = Connection::open_in_memory().unwrap();
        live_conn
            .execute_batch(crate::store::schema::SCHEMA_DDL)
            .unwrap();
        let main_live = index.liveness(&live_conn).unwrap();
        let lane_live = forked.liveness(&live_conn).unwrap();
        assert!(std::sync::Arc::ptr_eq(main_live, lane_live));

        // Missing workspace root falls back cleanly to bundled framework rules without error.
        let missing = root.join("does-not-exist");
        let missing_index =
            LintIndexData::load_base(&conn, LintScope::from_request(&conn, None, None).unwrap())
                .unwrap()
                .with_workspace_root(Some(&missing));
        assert!(missing_index.dependency_registry(&conn).is_none());
        assert!(missing_index.liveness(&live_conn).is_ok());
    }

    #[test]
    fn lint_report_cache_superset_slicing_and_isolation_matrix() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::store::schema::SCHEMA_DDL)
            .unwrap();
        conn.execute_batch(
            "INSERT OR IGNORE INTO files(path,status,digest,size,language,is_test,generated,path_hash) VALUES ('src/a.rs','indexed','d1',1,'rust',0,0,1), ('src/b.rs','indexed','d2',1,'rust',0,0,2);",
        )
        .unwrap();
        write_metadata(&conn, MetadataKey::AdapterLinkedWorkspaces, "[]").unwrap();
        write_metadata(&conn, MetadataKey::OutputRoot, "gen-superset-1").unwrap();
        let policy = acdd_core::response::ResponsePolicy::default();
        let page = QueryOptions::resolve(&policy, Some(10), 0, None, None).unwrap();

        let mk = |category, rule: &'static str, severity, path: &str| LintViolation {
            category,
            rule_id: LintViolation::static_rule_id(rule),
            severity,
            path: path.to_owned(),
            line: Some(1),
            column: None,
            message: rule.to_owned(),
            invariant: None,
            rule_source: None,
            symbol: None,
            target: None,
            suggestion: None,
            fix: None,
            escalated: false,
            ..Default::default()
        };
        let doc_rule = BuiltinRuleId::ALL
            .iter()
            .find(|id| id.decl().category == LintCategory::Docs)
            .unwrap()
            .as_str();
        let superset = Arc::new(LintReport {
            categories: LintCategory::ALL.to_vec(),
            rules_evaluated: 12,
            evaluated_axes: Vec::new(),
            violations: vec![
                mk(
                    LintCategory::Syntax,
                    "syntax.fn_len",
                    LintSeverity::Error,
                    "src/a.rs",
                ),
                mk(
                    LintCategory::Arch,
                    "ARCH-TEST-1",
                    LintSeverity::Warn,
                    "src/a.rs",
                ),
                mk(LintCategory::Docs, doc_rule, LintSeverity::Warn, "src/b.rs"),
                mk(
                    LintCategory::Duplicates,
                    "duplicates.exact",
                    LintSeverity::Warn,
                    "src/a.rs",
                ),
            ],
            reuse_hints: vec!["hint".to_owned()],
            skipped_rules: vec![SkippedRule {
                rule_id: LintViolation::static_rule_id(doc_rule),
                reason: "baseline".to_owned(),
            }],
            partial_rules: Vec::new(),
            generation: "gen-superset-1".to_owned(),
        });
        let req = |target, categories, rule_ids, minimum_severity| LintRequest {
            target,
            paths: None,
            categories,
            rule_ids,
            minimum_severity,
            architecture: None,
            workspace_root: None,
            page: &page,
        };
        let full = req(
            None,
            Some(LintCategory::ALL),
            None,
            Some(LintSeverity::Warn),
        );
        let sk = superset_key(&key_basis(&conn, &full, None).unwrap(), &full, false).unwrap();
        let cache = LintReportCache::default();
        cache.0.lock().unwrap().superset = Some((sk.clone(), Arc::clone(&superset)));
        let rule_ids = vec!["ARCH-TEST-1".to_owned()];
        let (arch, syntax, dup) = (
            [LintCategory::Arch],
            [LintCategory::Syntax],
            [LintCategory::Duplicates],
        );
        let diff_paths = vec!["src/a.rs".to_owned()];
        let diff_ctx = LintDiffContext {
            diff_paths: &diff_paths,
            ..LintDiffContext::default()
        };
        type SliceCase<'a> = (
            &'a str,
            LintRequest<'a>,
            Option<&'a LintDiffContext<'a>>,
            bool,
            usize,
            usize,
        );
        let cases: &[SliceCase<'_>] = &[
            ("full", full, None, true, 4, 1),
            (
                "rule",
                req(None, Some(LintCategory::ALL), Some(&rule_ids), None),
                None,
                true,
                1,
                0,
            ),
            (
                "cat",
                req(None, Some(&syntax), None, None),
                None,
                true,
                1,
                0,
            ),
            (
                "err",
                req(
                    None,
                    Some(LintCategory::ALL),
                    None,
                    Some(LintSeverity::Error),
                ),
                None,
                true,
                1,
                1,
            ),
            (
                "tgt",
                req(Some("src/a.rs"), Some(&arch), None, None),
                None,
                true,
                1,
                0,
            ),
            (
                "dup",
                req(Some("src/a.rs"), Some(&dup), None, None),
                None,
                false,
                0,
                0,
            ),
            (
                "diff",
                req(None, Some(&syntax), None, None),
                Some(&diff_ctx),
                false,
                0,
                0,
            ),
        ];
        for (name, r, diff, sliceable, want_v, want_s) in cases {
            assert_eq!(
                can_slice_superset(r, &resolve_categories(r.categories), *diff),
                *sliceable,
                "{name}"
            );
            if *sliceable {
                let got = cache.report(&conn, r, *diff, ReportReuse::Memory).unwrap();
                assert_eq!(
                    (got.violations.len(), got.skipped_rules.len()),
                    (*want_v, *want_s),
                    "{name}"
                );
                if *name == "full" {
                    assert!(Arc::ptr_eq(&got, &superset));
                }
            }
        }
        let held = cache.0.lock().unwrap().superset.clone().unwrap();
        assert_eq!(held.0, sk);
        assert!(Arc::ptr_eq(&held.1, &superset));

        // Scoped requests must decline superset slicing when a matching partial_rules note is cached
        // (so out-of-scope partial sites cannot leak), while unrelated categories still slice.
        let mut partial_superset = LintReport::clone(&superset);
        partial_superset.partial_rules.push(SkippedRule {
            rule_id: LintViolation::static_rule_id(BuiltinRuleId::PerfNoIoInLoop.as_str()),
            reason: "partial coverage: 1 call site(s): src/other.rs:9 (unrecorded call occurrence)"
                .to_owned(),
        });
        let partial_cache = LintReportCache::default();
        partial_cache.0.lock().unwrap().superset = Some((sk.clone(), Arc::new(partial_superset)));
        let scoped_arch = req(Some("src/a.rs"), Some(&arch), None, None);
        let scoped_arch_lookup = CacheLookup {
            db: None,
            key: "",
            superset_k: Some(&sk),
            req_categories: &arch,
            full_superset: false,
        };
        assert!(
            partial_cache
                .try_slice_superset(&conn, &sk, &scoped_arch, &scoped_arch_lookup)
                .unwrap()
                .is_none(),
            "scoped arch request must not slice a superset carrying a matching arch partial_rules note"
        );
        let scoped_syntax = req(Some("src/a.rs"), Some(&syntax), None, None);
        let scoped_syntax_lookup = CacheLookup {
            db: None,
            key: "",
            superset_k: Some(&sk),
            req_categories: &syntax,
            full_superset: false,
        };
        let sliced_syntax = partial_cache
            .try_slice_superset(&conn, &sk, &scoped_syntax, &scoped_syntax_lookup)
            .unwrap()
            .expect("unrelated syntax category may still slice");
        assert!(sliced_syntax.partial_rules.is_empty());
    }
}
