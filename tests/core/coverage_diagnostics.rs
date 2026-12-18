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
            "INSERT INTO errors(path,line,message) VALUES(?1,?2,?3)",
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
        "ambiguous_candidates",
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
