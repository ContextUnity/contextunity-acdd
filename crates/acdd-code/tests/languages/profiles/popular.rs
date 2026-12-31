use super::*;
use acdd_code::store::reader;

const FIXTURES: &[(&str, &str, &str, i64)] = &[
    #[cfg(feature = "lang-java")]
    (
        "sample.java",
        "java",
        r#"import missing.Library;
interface Face {}
class Base {}
class Worker extends Base implements Face {
 int helper() { return 1; }
 // caller documentation
 int caller() { return helper(); }
 void unknown(Thing client) { client.run(); }
 void shadow(Callback helper) { helper(); }
}
"#,
        2,
    ),
    #[cfg(feature = "lang-csharp")]
    (
        "sample.cs",
        "csharp",
        r#"using Missing.Library;
interface Face {}
class Base {}
class Worker : Base, Face {
 int helper() { return 1; }
 // caller documentation
 int caller() { return helper(); }
 void unknown(dynamic client) { client.run(); }
 void shadow(System.Func<int> helper) { helper(); }
}
"#,
        2,
    ),
    #[cfg(feature = "lang-kotlin")]
    (
        "sample.kt",
        "kotlin",
        r#"import missing.Library
interface Face
open class Base
class Worker : Base(), Face {
 fun helper(): Int { return 1 }
 // caller documentation
 fun caller(): Int { return helper() }
 fun unknown(client: Thing) { client.run() }
 fun shadow(helper: () -> Int) { helper() }
}
"#,
        2,
    ),
    #[cfg(feature = "lang-php")]
    (
        "sample.php",
        "php",
        r#"<?php
use Missing\Library;
interface Face {}
class Base {}
class Worker extends Base implements Face {}
function helper() { return 1; }
// caller documentation
function caller() { return helper(); }
function unknown($client) { $client->run(); }
function shadow($helper) { $helper(); }
"#,
        2,
    ),
    #[cfg(feature = "lang-ruby")]
    (
        "sample.rb",
        "ruby",
        r#"require 'missing/library'
class Base
end
class Worker < Base
 def helper()
  1
 end
 # caller documentation
 def caller()
  helper()
 end
 def unknown(client)
  client.run()
 end
 def shadow(helper)
  helper.call()
 end
end
"#,
        1,
    ),
    #[cfg(feature = "lang-c")]
    (
        "sample.c",
        "c",
        r#"#include <missing.h>
int helper(void) { return 1; }
// caller documentation
int caller(void) { return helper(); }
void unknown(struct Thing *client) { client->run(); }
int shadow(int (*helper)(void)) { return helper(); }
"#,
        0,
    ),
    #[cfg(feature = "lang-cpp")]
    (
        "sample.cpp",
        "cpp",
        r#"#include <missing.hpp>
class Base {};
class Worker : public Base {
 int helper() { return 1; }
 // caller documentation
 int caller() { return helper(); }
 void unknown(Thing client) { client.run(); }
 int shadow(int (*helper)()) { return helper(); }
};
"#,
        1,
    ),
];

type CoverageRow = (i64, &'static str, &'static str, &'static str);
/// Rows are `(line, expression, status, "<reason label>:<evidence subject>")`.
fn expected_coverage(language: &str) -> Vec<CoverageRow> {
    let resolved = "Unclassified:";
    let shadowed = "Dynamic callbacks:";
    let dynamic = "Dynamic callee:";
    let no_method = "Method not declared in workspace:";
    match language {
        "java" => vec![
            (
                1,
                "missing.Library",
                "external",
                "Import has no indexed provider:missing.Library",
            ),
            (4, "Base", "resolved", resolved),
            (4, "Face", "resolved", resolved),
            (7, "helper", "resolved", resolved),
            (8, "client.run", "external", no_method),
            (9, "helper", "resolved", resolved),
        ],
        "csharp" => vec![
            (
                1,
                "Missing.Library",
                "external",
                "Import has no indexed provider:Missing.Library",
            ),
            (4, "Base", "resolved", resolved),
            (4, "Face", "resolved", resolved),
            (7, "helper", "resolved", resolved),
            (8, "client.run", "external", no_method),
            (9, "helper", "unresolved", shadowed),
        ],
        "kotlin" => vec![
            (
                1,
                "missing.Library",
                "external",
                "Import has no indexed provider:missing.Library",
            ),
            (4, "Base", "resolved", resolved),
            (4, "Base", "resolved", resolved),
            (4, "Face", "resolved", resolved),
            (7, "helper", "resolved", resolved),
            (8, "client.run", "external", no_method),
            (9, "helper", "unresolved", shadowed),
        ],
        "php" => vec![
            (
                2,
                "Missing\\Library",
                "external",
                "Import has no indexed provider:Missing\\Library",
            ),
            (5, "Base", "resolved", resolved),
            (5, "Face", "resolved", resolved),
            (8, "helper", "resolved", resolved),
            (9, "$client.run", "external", no_method),
            (10, "$helper", "unresolved", dynamic),
        ],
        "ruby" => vec![
            (
                1,
                "missing/library",
                "external",
                "Import has no indexed provider:missing/library",
            ),
            (4, "Base", "resolved", resolved),
            (10, "helper", "resolved", resolved),
            (13, "client.run", "external", no_method),
            (16, "helper.call", "external", no_method),
        ],
        "c" => vec![
            (
                1,
                "<missing.h>",
                "external",
                "Import has no indexed provider:missing.h",
            ),
            (4, "helper", "resolved", resolved),
            (5, "client->run", "unresolved", dynamic),
            (6, "helper", "unresolved", shadowed),
        ],
        "cpp" => vec![
            (
                1,
                "<missing.hpp>",
                "external",
                "Import has no indexed provider:missing.hpp",
            ),
            (3, "Base", "resolved", resolved),
            (6, "helper", "resolved", resolved),
            (7, "client.run", "external", no_method),
            (8, "helper", "unresolved", shadowed),
        ],
        _ => unreachable!("fixture language is unsupported"),
    }
}

#[test]
fn popular_languages_preserve_calls_coverage_deltas_and_diagnostics() {
    let w = crate::languages::PersistedWorkspaceHarness::new();
    for &(path, _, source, _) in FIXTURES {
        w.write(path, source);
    }
    w.build();
    let conn = w.open();
    assert_eq!(count(&conn, "SELECT count(*) FROM errors"), 0);
    let page = acdd_core::response::QueryOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        Some(100),
        0,
        Some(acdd_core::response::Detail::Full),
        None,
    )
    .unwrap();

    for &(path, language, source, relations) in FIXTURES {
        let caller =
            reader::inspect_paged_with_path(&conn, "caller", Some(path), true, &page).unwrap();
        assert_eq!(caller.node.language.as_deref(), Some(language));
        let line = usize::try_from(caller.node.line)
            .unwrap_or_else(|_| panic!("expected a usize, got {}", caller.node.line));
        assert!(
            source.lines().nth(line - 1).unwrap().contains("caller"),
            "{language}: {caller:?}"
        );
        assert!(
            caller
                .node
                .details
                .as_ref()
                .and_then(|details| details.doc.as_deref())
                .is_some_and(|doc| doc.contains("caller documentation")),
            "{language}: {caller:?}"
        );
        let mut st = conn.prepare("SELECT s.name,d.name FROM edge_occurrences e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash JOIN path_dictionary p ON p.path_id=s.path_id WHERE p.path=?1 AND e.kind='calls' ORDER BY s.name,d.name").unwrap();
        let calls: Vec<(String, String)> = st
            .query_map([path], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        drop(st);
        let mut expected = vec![("caller".into(), "helper".into())];
        if language == "kotlin" {
            expected.insert(0, ("Worker".into(), "Base".into()));
        } else if language == "java" {
            expected.push(("shadow".into(), "helper".into()));
        }
        assert_eq!(calls, expected, "{language}");
        let relation_count: i64 = conn
            .query_row(
                "SELECT count(*) FROM edge_occurrences e JOIN path_dictionary p ON p.path_id=e.owner_id WHERE p.path=?1 AND e.kind IN('inherits','implements')",
                [path],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(relation_count, relations, "{language}");

        let coverage: Vec<(i64, String, String, String)> = conn
            .prepare("SELECT c.line, e.expression, c.status, v.evidence, c.reason_id FROM resolution_coverage c JOIN coverage_expressions e ON e.expression_id=c.expression_id JOIN coverage_evidence v ON v.evidence_id=c.evidence_id JOIN path_dictionary p ON p.path_id=c.path_id WHERE p.path=?1 ORDER BY c.line, e.expression, c.status, v.evidence")
            .unwrap()
            .query_map([path], |r| { let reason = acdd_core::contracts::facts::UnresolvedReason::from_id(r.get(4)?).label(); let evidence: String = r.get(3)?; Ok((r.get(0)?, r.get(1)?, r.get(2)?, format!("{reason}:{evidence}"))) })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            coverage
                .iter()
                .map(|(line, expression, status, evidence)| (
                    *line,
                    expression.as_str(),
                    status.as_str(),
                    evidence.as_str()
                ))
                .collect::<Vec<_>>(),
            expected_coverage(language),
            "{language} coverage classifications"
        );
    }
    drop(conn);

    let mut paths = Vec::with_capacity(FIXTURES.len());
    for &(path, language, source, _) in FIXTURES {
        let edited = source.replace("helper", "renamed");
        let edited = if language == "php" {
            edited.replacen("<?php", "<?php\n", 1)
        } else {
            format!("\n{edited}")
        };
        w.write(path, &edited);
        paths.push(path);
    }
    w.delta(&paths);
    let delta = persisted_graph(&w);
    w.build();
    assert_eq!(
        delta,
        persisted_graph(&w),
        "popular language delta cold parity"
    );

    for &(path, language, _, _) in FIXTURES {
        let malformed = match language {
            "php" => "<?php ((((",
            _ => "((((",
        };
        w.write(path, malformed);
    }
    w.delta(&paths);
    let conn = w.open();
    for &(path, language, _, _) in FIXTURES {
        let error_count: i64 = conn
            .query_row("SELECT count(*) FROM errors WHERE path=?1", [path], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(
            error_count > 0,
            "{language} malformed syntax has diagnostics"
        );
    }
}
