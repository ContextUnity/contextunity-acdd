#![cfg(feature = "lang-python")]

use crate::common::Workspace;
use acdd_core::contracts::facts::UnresolvedReason;
use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
use rusqlite::{params, Connection};

fn options(limit: usize) -> QueryOptions {
    QueryOptions::resolve(&ResponsePolicy::default(), Some(limit), 0, None, None).unwrap()
}

#[test]
fn diagnostics_classify_recorded_evidence_and_count_affected_files() {
    let workspace = Workspace::new();
    workspace.write("pkg/a.py", "def a(): pass\n");
    workspace.write("pkg/b.py", "from pkg.a import a\n\ndef b():\n    a()\n");
    workspace.write("outside.py", "def outside(): pass\n");
    workspace.build();
    let conn = Connection::open(workspace.db()).unwrap();
    // Resolved and ambiguous outcomes are reasonless: a resolved single-candidate call carries id 0.
    let (resolved, reasoned): (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), COUNT(*) FILTER (WHERE reason_id != 0) FROM resolution_coverage WHERE status IN ('resolved','ambiguous')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(resolved > 0);
    assert_eq!(reasoned, 0);
    let cases = [
        (
            "pkg/a.py",
            1,
            "dynamic",
            "unresolved",
            UnresolvedReason::DynamicCallee,
            "dynamic",
        ),
        (
            "pkg/a.py",
            2,
            "shadowed",
            "unresolved",
            UnresolvedReason::ShadowedBinding,
            "shadowed",
        ),
        (
            "pkg/a.py",
            3,
            "imported",
            "unresolved",
            UnresolvedReason::MissingIndexedImport,
            "imported",
        ),
        (
            "pkg/a.py",
            4,
            "call",
            "unresolved",
            UnresolvedReason::NoLexicalCandidate,
            "call",
        ),
        (
            "pkg/a.py",
            5,
            "alias",
            "unresolved",
            UnresolvedReason::AliasTargetMissing,
            "pkg.a",
        ),
        (
            "pkg/a.py",
            6,
            "external.call",
            "unresolved",
            UnresolvedReason::ExternalImportCall,
            "json",
        ),
        (
            "pkg/b.py",
            1,
            "call",
            "unresolved",
            UnresolvedReason::NoLexicalCandidate,
            "call",
        ),
        (
            "pkg/b.py",
            2,
            "ambiguous",
            "ambiguous",
            UnresolvedReason::Unclassified,
            "ambiguous",
        ),
        (
            "outside.py",
            1,
            "outside",
            "unresolved",
            UnresolvedReason::NoLexicalCandidate,
            "outside",
        ),
    ];
    for (path, line, expression, status, reason, evidence) in cases {
        conn.execute(
            "INSERT OR IGNORE INTO coverage_expressions(expression) VALUES(?1)",
            [expression],
        )
        .unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO coverage_evidence(evidence) VALUES(?1)",
            [evidence],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO resolution_coverage(path_id,line,expression_id,status,evidence_id,reason_id) VALUES((SELECT path_id FROM path_dictionary WHERE path=?1),?2,(SELECT expression_id FROM coverage_expressions WHERE expression=?3),?4,(SELECT evidence_id FROM coverage_evidence WHERE evidence=?5),?6)",
            params![path, line, expression, status, evidence, reason.id()],
        )
        .unwrap();
    }
    for (path, line, message) in [
        ("pkg/a.py", 1, "syntax error"),
        ("pkg/a.py", 2, "another syntax error"),
        ("pkg/b.py", 1, "syntax error"),
        ("outside.py", 1, "outside error"),
    ] {
        conn.execute(
            "INSERT INTO errors(path,line,end_line,message) VALUES(?1,?2,?2,?3)",
            params![path, line, message],
        )
        .unwrap();
    }

    let summary = crate::common::analyze_summary(&conn, "pkg", None, &options(10)).unwrap();
    assert_eq!(summary["total_unresolved"], 8);
    assert_eq!(summary["total_errors"], 3);
    assert_eq!(summary["parse_error_languages"][0]["language"], "python");
    assert_eq!(summary["parse_error_languages"][0]["errors"], 3);
    assert_eq!(summary["parse_error_languages"][0]["affected_files"], 2);
    let causes = summary["resolution_causes"].as_array().unwrap();
    let no_candidate = causes
        .iter()
        .find(|cause| cause["cause"] == "no_lexical_candidate")
        .unwrap();
    assert_eq!(no_candidate["total"], 2);
    assert_eq!(no_candidate["affected_files"], 2);
    for expected in [
        "dynamic_callee",
        "shadowed_binding",
        "missing_indexed_import",
        "alias_target_missing",
        "external_import_call",
        "unclassified",
    ] {
        assert!(causes.iter().any(|cause| cause["cause"] == expected));
    }
    assert!(!causes
        .iter()
        .any(|cause| cause["cause"] == "no_verified_method"));
    assert!(summary["cause_note"]
        .as_str()
        .unwrap()
        .contains("recorded resolver evidence"));

    let compact = crate::common::analyze_summary(&conn, "pkg/a.py", None, &options(10)).unwrap();
    assert_eq!(compact["resolution"]["items"][0]["cause"], "dynamic_callee");
    assert!(compact["resolution"]["items"][0].get("evidence").is_none());
    assert_eq!(compact["errors"]["items"][0]["line"], 1);
    let mut full = options(10);
    full.detail = Detail::Full;
    let full_result = crate::common::analyze_summary(&conn, "pkg/a.py", None, &full).unwrap();
    assert_eq!(
        full_result["resolution"]["items"][0]["cause"],
        "dynamic_callee"
    );
    assert_eq!(full_result["resolution"]["items"][0]["evidence"], "dynamic");

    // coverage_reasons lookup table stays 1:1 with UnresolvedReason::ALL and supports SQL joins.
    let reason_rows: Vec<(i64, String)> = conn
        .prepare("SELECT reason_id, name FROM coverage_reasons ORDER BY reason_id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let expected_reasons: Vec<(i64, String)> = UnresolvedReason::ALL
        .iter()
        .map(|reason| (reason.id(), reason.as_str().to_owned()))
        .collect();
    assert_eq!(reason_rows, expected_reasons);

    let sql_page = options(50);
    let sql_options = acdd_code::spectrum::traversal::GraphQueryOptions {
        lint: None,
        depth: 1,
        direction: acdd_code::spectrum::traversal::ImpactDirection::Inbound,
        coverage: acdd_core::response::CoverageOptions::default(),
        page: &sql_page,
    };
    let joined = acdd_code::spectrum::traversal::query_with_path_options(
        &conn,
        "sql",
        Some("SELECT r.name, COUNT(*) AS total FROM resolution_coverage c JOIN coverage_reasons r ON r.reason_id = c.reason_id WHERE c.status = 'unresolved' GROUP BY r.name ORDER BY r.name"),
        None,
        &sql_options,
    )
    .unwrap();
    let joined_items = joined["rows"]["items"].as_array().unwrap();
    assert!(!joined_items.is_empty(), "{joined}");
    assert!(joined_items
        .iter()
        .any(|row| row["name"] == "dynamic_callee"));
    assert!(joined_items
        .iter()
        .any(|row| row["name"] == "no_lexical_candidate"));

    let hint_err = acdd_code::spectrum::traversal::query_with_path_options(
        &conn,
        "sql",
        Some("SELECT * FROM missing_table_for_hint"),
        None,
        &sql_options,
    )
    .unwrap_err()
    .to_string();
    assert!(
        hint_err.contains("coverage_reasons(reason_id, name)"),
        "expected coverage_reasons in SQL schema hint, got: {hint_err}"
    );

    // Older indexes (v17 without `coverage_reasons`, intact v18 lacking the new reason entries)
    // must trigger an automatic cold rebuild on delta to the current schema and full dictionary.
    drop(conn);
    for (version, mutation) in [
        ("17", "DROP TABLE coverage_reasons;"),
        (
            "18",
            "DELETE FROM coverage_reasons WHERE name IN('unresolved_receiver_type','dynamic_callback');",
        ),
        (
            "22",
            "DROP TABLE errors; CREATE TABLE errors(path TEXT NOT NULL, line INTEGER NOT NULL, message TEXT NOT NULL);",
        ),
    ] {
        Connection::open(workspace.db())
            .unwrap()
            .execute_batch(&format!(
                "{mutation} UPDATE metadata SET value='{version}' WHERE key='schema_version';"
            ))
            .unwrap();
        workspace.write("pkg/a.py", &format!("def a():\n    return {version}\n"));
        let delta_report = acdd_code::pipeline::delta_with_selection(
            workspace.root(),
            &workspace.db(),
            &[std::path::PathBuf::from("pkg/a.py")],
            None,
        )
        .unwrap_or_else(|error| panic!("v{version} index delta must cleanly rebuild: {error:#}"));
        assert!(
            matches!(
                delta_report,
                acdd_core::ports::code_client::DeltaReport::Cold { .. }
            ),
            "v{version} index delta must fall back to cold rebuild: {delta_report:?}"
        );
        assert_eq!(
            serde_json::to_value(&delta_report).unwrap()["build_mode"],
            "cold"
        );
        let rebuilt_names: Vec<String> = Connection::open(workspace.db())
            .unwrap()
            .prepare("SELECT name FROM coverage_reasons ORDER BY reason_id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            rebuilt_names,
            UnresolvedReason::ALL
                .iter()
                .map(|reason| reason.as_str())
                .collect::<Vec<_>>()
        );
    }

    // Empty workspace with zero unresolved references still populates all UnresolvedReason::ALL rows.
    let empty_ws = Workspace::new();
    empty_ws.build();
    let empty_conn = Connection::open(empty_ws.db()).unwrap();
    let empty_count: i64 = empty_conn
        .query_row("SELECT COUNT(*) FROM coverage_reasons", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        empty_count,
        i64::try_from(UnresolvedReason::ALL.len()).unwrap()
    );
}

#[test]
fn unresolved_reason_ids_and_wire_names_round_trip_append_only() {
    for (index, reason) in UnresolvedReason::ALL.iter().copied().enumerate() {
        assert_eq!(reason.id(), i64::try_from(index).unwrap());
        assert_eq!(UnresolvedReason::from_id(reason.id()), reason);
        assert_eq!(UnresolvedReason::parse(reason.as_str()), Some(reason));
        assert!(!reason.label().is_empty());
    }
    assert_eq!(UnresolvedReason::default(), UnresolvedReason::Unclassified);
    assert_eq!(UnresolvedReason::Unclassified.id(), 0);
    for unknown in [
        -1,
        i64::try_from(UnresolvedReason::ALL.len()).unwrap(),
        i64::MAX,
    ] {
        assert_eq!(
            UnresolvedReason::from_id(unknown),
            UnresolvedReason::Unclassified
        );
    }
    assert_eq!(UnresolvedReason::parse("not_a_reason"), None);
}

#[cfg(all(feature = "lang-rust", feature = "lang-bash", feature = "lang-css"))]
#[test]
fn grammar_fidelity_parse_gap_and_local_poisoning_contract() {
    use acdd_code::lint_contract::{BuiltinRuleId, LintCategory};
    use acdd_code::reader::codemap::CodeMapReader;
    use acdd_code::spectrum::analyze::{AnalyzeMode, AnalyzeRequest};
    use acdd_code::spectrum::lint::LintRequest;
    use acdd_code::spectrum::traversal::{
        GraphQueryOptions, ImpactDirection, TraversalMode, TraversalOptions,
    };
    use acdd_code::store::reader::OverviewOptions;
    use acdd_core::config::ENGINE_SCHEMA_VERSION;
    use acdd_core::contracts::facts::ScoreAxisId;
    use acdd_core::errors::ErrorCode;
    use acdd_core::ports::code_client::{CodeHandshake, ImpactResultView};

    // Integer ENGINE_SCHEMA_VERSION handshake & fail-closed skew check.
    let current = CodeHandshake::current().unwrap();
    assert_eq!(current.engine_schema_version, ENGINE_SCHEMA_VERSION);
    const { assert!(ENGINE_SCHEMA_VERSION >= 23) };
    let stale = CodeHandshake {
        engine_schema_version: ENGINE_SCHEMA_VERSION - 1,
        ..current
    };
    let skew = stale.check_compatibility(&current).unwrap_err();
    assert_eq!(skew.code, ErrorCode::CodeProviderVersionSkew);

    // BestEffort (CSS + Bash) multi-line parse_gap (incl. docs-role) vs Authoritative (Rust) + opaque macro.
    let ws = Workspace::new();
    ws.write(
        "styles/theme.css",
        ".card {\n  color: red;\n  @unsupported (\n    a: b\n  }\n}\n",
    );
    ws.write(
        "docs/theme.css",
        ".doc-card {\n  color: blue;\n  @unsupported (\n    x: y\n  }\n}\n",
    );
    ws.write("docs/example.sh", "doc_broken() {\n  (( 1 + ))\n}\n");
    ws.write(
        "scripts/ops.sh",
        "clean_sibling() {\n  echo a\n  echo b\n  echo c\n  echo d\n}\n\nbroken_fn() {\n  echo ok\n  if true; then\n    late_overlap_fn() {\n      echo inside_multiline_gap\n    }\n  echo done\n}\n",
    );
    ws.write(
        "src/macros.rs",
        "use crate::missing::same_file;\n\nmacro_rules! gen_fn { ($x:ident) => { fn $x() {} }; }\n\npub fn macro_fn() {\n    gen_fn!(inner);\n}\n\npub fn wide_with_macro() {\n    let _ = 1;\n    gen_fn!(wide_inner);\n    let _ = 2;\n}\n\npub fn wide_clean() {\n    let _ = 3;\n}\n\nfn dead_macro_fn() {\n    let a = 1;\n    let b = a + 1;\n    gen_fn!(dead_inner);\n    let _ = b;\n}\n",
    );
    ws.write(
        "src/caller.rs",
        "use crate::macros::{macro_fn, wide_clean, wide_with_macro};\n\npub fn entry() {\n    macro_fn();\n    wide_with_macro();\n    wide_clean();\n}\n\nfn dead_direct_caller() {\n    macro_fn();\n}\n\nfn dead_indirect_caller() {\n    dead_direct_caller();\n}\n\nfn dead_canary() {\n    let _ = 1;\n}\n",
    );
    ws.write("src/main.rs", "fn main() { crate::caller::entry(); }\n");
    ws.build();

    let conn = Connection::open(ws.db()).unwrap();
    let css_spans: Vec<(i64, i64)> = conn
        .prepare("SELECT line, end_line FROM errors WHERE path = 'styles/theme.css'")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(
        !css_spans.is_empty(),
        "expected persisted BestEffort CSS parse_gap"
    );
    assert!(
        css_spans.iter().any(|(start, end)| end > start),
        "multiline errors.end_line must exceed start line: {css_spans:?}"
    );
    // Verify multi-line Bash parse gap strictly spans past its start line onto late_overlap_fn.
    let bash_spans: Vec<(i64, i64)> = conn
        .prepare("SELECT line, end_line FROM errors WHERE path = 'scripts/ops.sh'")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let late_line: i64 = conn
        .query_row(
            "SELECT n.line FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path='scripts/ops.sh' AND n.name='late_overlap_fn'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        bash_spans
            .iter()
            .any(|&(s, e)| s < late_line && late_line <= e),
        "expected multiline Bash parse_gap covering later-line late_overlap_fn (line {late_line}): {bash_spans:?}"
    );
    // Verify real caller edges from dead_indirect_caller -> dead_direct_caller -> macro_fn.
    let verified_caller_edges: i64 = conn
        .query_row(
            "SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE e.kind='calls' AND ((s.name='dead_direct_caller' AND d.name='macro_fn') OR (s.name='dead_indirect_caller' AND d.name='dead_direct_caller'))",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        verified_caller_edges, 2,
        "dead callers must have verified calls edges to macro_fn"
    );

    let reader = CodeMapReader::open(&ws.db(), ws.root()).unwrap();
    let page = options(100);
    let overview = reader
        .overview_with_options(&OverviewOptions {
            page: &page,
            aspects: None,
            lint: None,
        })
        .unwrap();
    let counts = overview.counts.as_ref().unwrap();
    assert_eq!(
        counts.parse_errors.unwrap_or(0),
        0,
        "BestEffort gaps must not count as parse_errors"
    );
    assert!(
        counts.parse_gaps.unwrap_or(0) > 0,
        "BestEffort gaps must count in parse_gaps"
    );

    let summary = crate::common::analyze_summary(&conn, "", None, &page).unwrap();
    assert_eq!(summary["total_errors"], 0);
    assert!(summary["total_parse_gaps"].as_u64().unwrap_or(0) > 0);
    assert!(!summary["parse_gap_languages"]
        .as_array()
        .unwrap()
        .is_empty());

    let graph_opts = GraphQueryOptions {
        lint: None,
        depth: 1,
        direction: ImpactDirection::Inbound,
        coverage: acdd_core::response::CoverageOptions::default(),
        page: &page,
    };
    let removal = acdd_code::spectrum::traversal::query_with_path_options(
        &conn,
        "prove_removal",
        Some("clean_sibling"),
        Some("scripts/ops.sh"),
        &graph_opts,
    )
    .unwrap();
    assert_eq!(removal["parse_errors"], 0);
    assert!(removal["parse_gaps"].as_u64().unwrap_or(0) > 0);
    drop(conn);

    // Real Impact (Symbol) surfaces canonical parse_errors vs parse_gaps split.
    let trav_opts = TraversalOptions {
        direction: ImpactDirection::Inbound,
        depth: 1,
        mode: TraversalMode::default(),
        edge_types: None,
        page: &page,
    };
    match reader
        .impact_with_path_options(
            ws.root(),
            Some("clean_sibling"),
            None,
            Some("scripts/ops.sh"),
            &trav_opts,
        )
        .unwrap()
    {
        ImpactResultView::Symbol(sym) => {
            assert_eq!(sym.parse_errors, Some(0));
            assert!(sym.parse_gaps.unwrap_or(0) > 0);
        }
        other => panic!("expected Symbol impact, got {other:?}"),
    }

    // Real Impact (GitChanges) surfaces canonical parse_errors vs parse_gaps split on changed files.
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(ws.root())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "init"]);
    ws.write(
        "scripts/ops.sh",
        "clean_sibling() {\n  echo a\n  echo b\n  echo c\n  echo d\n}\n\nbroken_fn() {\n  echo ok\n  if true; then\n    late_overlap_fn() {\n      echo inside_multiline_gap\n    }\n  echo done\n}\n# working change\n",
    );
    match reader
        .impact_with_path_options(ws.root(), None, Some("unstaged"), None, &trav_opts)
        .unwrap()
    {
        ImpactResultView::GitChanges(git_imp) => {
            assert_eq!(git_imp.parse_errors, Some(0));
            assert!(git_imp.parse_gaps.unwrap_or(0) > 0);
        }
        other => panic!("expected GitChanges impact, got {other:?}"),
    }

    let lint = reader
        .run_lint_with_diff(
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(LintCategory::ALL),
                rule_ids: None,
                minimum_severity: None,
                architecture: None,
                workspace_root: Some(ws.root()),
                page: &page,
            },
            None,
        )
        .unwrap();
    assert!(
        lint.items
            .iter()
            .all(|v| v.rule_id.as_str() != BuiltinRuleId::SyntaxParse.as_str()),
        "BestEffort gaps must not emit syntax.parse: {:?}",
        lint.items
    );
    assert!(
        lint.items
            .iter()
            .all(|v| v.rule_id.as_str() != BuiltinRuleId::DocsStoredError.as_str()),
        "BestEffort docs-role CSS/Bash must not emit docs.stored_error: {:?}",
        lint.items
    );
    assert!(
        lint.items.iter().any(|v| {
            v.rule_id.as_str() == BuiltinRuleId::SyntaxParseGap.as_str() && v.severity == "warn"
        }),
        "BestEffort gaps must emit syntax.parse_gap (warn): {:?}",
        lint.items
    );
    let dead_syms: Vec<&str> = lint
        .items
        .iter()
        .filter(|v| v.rule_id.as_str() == BuiltinRuleId::DeadTailsUnreachable.as_str())
        .filter_map(|v| v.symbol.as_deref())
        .collect();
    assert!(
        !dead_syms.iter().any(|s| s.ends_with("broken_fn")),
        "parse_gap-overlapping Bash function must fail open: {dead_syms:?}"
    );
    assert!(
        !dead_syms.iter().any(|s| s.ends_with("late_overlap_fn")),
        "later-line function inside multiline parse_gap must fail open: {dead_syms:?}"
    );
    assert!(
        !dead_syms.iter().any(|s| s.ends_with("dead_macro_fn")),
        "opaque-macro Rust function must fail open locally: {dead_syms:?}"
    );
    assert!(
        dead_syms.iter().any(|s| s.ends_with("clean_sibling")),
        "non-overlapping sibling in same Bash file must stay unpoisoned: {dead_syms:?}"
    );
    assert!(
        dead_syms.iter().any(|s| s.ends_with("dead_direct_caller")),
        "dead direct caller of poisoned macro_fn must stay reportable (non-transitive): {dead_syms:?}"
    );
    assert!(
        dead_syms.iter().any(|s| s.ends_with("dead_indirect_caller")),
        "dead caller-of-caller reaching poisoned macro_fn must stay reportable (non-transitive): {dead_syms:?}"
    );
    assert!(
        dead_syms.iter().any(|s| s.ends_with("dead_canary")),
        "caller file calling opaque-macro callee must stay unpoisoned (non-transitive): {dead_syms:?}"
    );
    // W6-F3: over_wide_visibility uses full node span (suppressing wide_with_macro, keeping wide_clean).
    let over_wide_syms: Vec<&str> = lint
        .items
        .iter()
        .filter(|v| v.rule_id.as_str() == BuiltinRuleId::DesignDepthOverWideVisibility.as_str())
        .filter_map(|v| v.symbol.as_deref())
        .collect();
    assert!(
        !over_wide_syms.iter().any(|s| s.ends_with("wide_with_macro")),
        "multiline public item with interior opaque macro must fail open on over_wide_visibility: {over_wide_syms:?}"
    );
    assert!(
        over_wide_syms.iter().any(|s| s.ends_with("wide_clean")),
        "clean sibling in same file must remain flagged for over_wide_visibility: {over_wide_syms:?}"
    );
    // W6-F3: dangling_call checks occurrence line (not file-wide poisoning).
    assert!(
        lint.items.iter().any(|v| {
            v.rule_id.as_str() == BuiltinRuleId::DeadTailsDanglingCall.as_str()
                && v.path == "src/macros.rs"
                && v.symbol.as_deref() == Some("crate::missing::same_file")
        }),
        "clean-line dangling reference in file with unrelated opaque macro must remain reportable: {:?}",
        lint.items
    );

    // Cleanliness Score must not be penalized or marked partial by BestEffort parse_gap (incl. docs-role).
    let score = reader
        .analyze_score(&AnalyzeRequest {
            mode: AnalyzeMode::Score,
            target: "",
            to: None,
            include_cycles: None,
            page: &page,
            root: Some(ws.root()),
            base: None,
            policy: None,
            lint: None,
        })
        .unwrap();
    let integrity = score
        .axes
        .iter()
        .find(|a| a.id == ScoreAxisId::AgentIntegrityErrorHygiene)
        .expect("agent_integrity_error_hygiene axis");
    assert_eq!(
        integrity.score, 100.0,
        "parse_gap must not penalize Cleanliness Score: {score:?}"
    );
    assert!(
        score.axes.iter().all(|a| !a
            .signals
            .contains_key(BuiltinRuleId::SyntaxParseGap.as_str())
            && !a
                .signals
                .contains_key(BuiltinRuleId::DocsStoredError.as_str())),
        "BestEffort gaps must not appear as syntax.parse_gap or docs.stored_error in score: {score:?}"
    );
    assert!(
        score
            .partial_reasons
            .iter()
            .all(|r| !r.contains("parse_gap") && !r.contains("dead_tails")),
        "parse_gap fail-open must not mark score axes partial: {score:?}"
    );

    // Authoritative (Rust) parse error emits syntax.parse (error), counts in parse_errors/impact, and preserves hard docs.stored_error.
    drop(reader);
    ws.write(
        "src/broken.rs",
        "pub fn broken_neighbor() {}\nfn broken( {\n",
    );
    ws.write("docs/broken_doc.rs", "fn doc_broken( {\n");
    ws.delta(&["src/broken.rs", "docs/broken_doc.rs", "scripts/ops.sh"]);
    let reader = CodeMapReader::open(&ws.db(), ws.root()).unwrap();
    let ov_err = reader
        .overview_with_options(&OverviewOptions {
            page: &page,
            aspects: None,
            lint: None,
        })
        .unwrap();
    assert!(ov_err.counts.as_ref().unwrap().parse_errors.unwrap_or(0) > 0);
    match reader
        .impact_with_path_options(
            ws.root(),
            Some("broken_neighbor"),
            None,
            Some("src/broken.rs"),
            &trav_opts,
        )
        .unwrap()
    {
        ImpactResultView::Symbol(sym) => {
            assert!(sym.parse_errors.unwrap_or(0) > 0);
            assert_eq!(sym.parse_gaps, Some(0));
        }
        other => panic!("expected Symbol impact on broken Rust, got {other:?}"),
    }
    let lint_err = reader
        .run_lint_with_diff(
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(&[LintCategory::Syntax, LintCategory::Docs]),
                rule_ids: None,
                minimum_severity: None,
                architecture: None,
                workspace_root: Some(ws.root()),
                page: &page,
            },
            None,
        )
        .unwrap();
    assert!(lint_err.items.iter().any(|v| {
        v.rule_id.as_str() == BuiltinRuleId::SyntaxParse.as_str()
            && v.severity == "error"
            && v.path == "src/broken.rs"
    }));
    assert!(
        lint_err.items.iter().any(|v| {
            v.rule_id.as_str() == BuiltinRuleId::DocsStoredError.as_str()
                && v.severity == "error"
                && v.path == "docs/broken_doc.rs"
        }),
        "hard Authoritative doc error must still emit docs.stored_error: {:?}",
        lint_err.items
    );
    assert!(
        lint_err.items.iter().all(|v| {
            v.rule_id.as_str() != BuiltinRuleId::DocsStoredError.as_str()
                || (v.path != "docs/theme.css" && v.path != "docs/example.sh")
        }),
        "BestEffort docs-role files must stay excluded from docs.stored_error: {:?}",
        lint_err.items
    );

    // Delta fix clears BestEffort parse_gap rows and restores parse_errors == 0 and parse_gaps == 0.
    drop(reader);
    ws.write("src/broken.rs", "pub fn ok() {}\n");
    ws.write("docs/broken_doc.rs", "pub fn doc_ok() {}\n");
    ws.write("styles/theme.css", ".card { color: red; }\n");
    ws.write("docs/theme.css", ".doc-card { color: blue; }\n");
    ws.write("docs/example.sh", "doc_ok() {\n  echo ok\n}\n");
    ws.write("scripts/ops.sh", "clean_sibling() {\n  echo ok\n}\n");
    ws.delta(&[
        "src/broken.rs",
        "docs/broken_doc.rs",
        "styles/theme.css",
        "docs/theme.css",
        "docs/example.sh",
        "scripts/ops.sh",
    ]);
    let reader = CodeMapReader::open(&ws.db(), ws.root()).unwrap();
    let ov_clean = reader
        .overview_with_options(&OverviewOptions {
            page: &page,
            aspects: None,
            lint: None,
        })
        .unwrap();
    let clean_counts = ov_clean.counts.as_ref().unwrap();
    assert_eq!(clean_counts.parse_errors.unwrap_or(0), 0);
    assert_eq!(clean_counts.parse_gaps.unwrap_or(0), 0);
}
