#![cfg(any(feature = "lang-python", feature = "lang-rust", feature = "lang-vue"))]

use acdd_index::db::{commitments, reader};
use acdd_index::pipeline::delta_with_selection;
use rusqlite::Connection;
use std::fs;

fn delta(
    root: &std::path::Path,
    db: &std::path::Path,
    modified: &[std::path::PathBuf],
) -> anyhow::Result<serde_json::Value> {
    delta_with_selection(
        root,
        db,
        modified,
        None,
        Some(&root.join(".acdd/extraction-cache")),
    )
}

use crate::common::Workspace;

type FactObservations = Vec<(String, Vec<u8>)>;
type ParityObservations = Vec<(&'static str, Vec<String>, Vec<String>)>;

fn cold_comparison(
    workspace: &Workspace,
) -> (bool, bool, i64, FactObservations, ParityObservations) {
    let receipt = workspace.db().with_extension("sqlite.verified.json");
    if receipt.exists() {
        fs::remove_file(receipt).unwrap();
    }
    let incremental = workspace.open();
    let incremental_verified = commitments::verify(&incremental).is_ok();
    let dangling: i64 = incremental.query_row("SELECT count(*) FROM edges e LEFT JOIN nodes s ON s.node_hash=e.src_hash LEFT JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.id IS NULL OR d.id IS NULL", [], |r| r.get(0)).unwrap();

    let cold_path = workspace.path(".acdd/cold.sqlite");
    workspace.build_to(&cold_path);
    let cold = reader::open(&cold_path, workspace.root()).unwrap();
    let cold_verified = commitments::verify(&cold).is_ok();
    let mut facts = Vec::new();
    for conn in [&incremental, &cold] {
        let mut statement = conn
            .prepare("SELECT path,facts_blob FROM local_facts")
            .unwrap();
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .unwrap();
        for row in rows {
            let (path, facts_blob) = row.unwrap();
            facts.push((path, facts_blob));
        }
    }
    let mut parity = Vec::new();
    for sql in [
        "SELECT p.path||'|'||n.id||'|'||n.kind||'|'||np.path FROM nodes n JOIN path_dictionary p ON p.path_id=n.owner_path_id JOIN path_dictionary np ON np.path_id=n.path_id ORDER BY p.path,n.id",
        "SELECT path||'|'||hex(facts_blob) FROM local_facts ORDER BY path",
        "SELECT p.path||'|'||o.ordinal||'|'||s.id||'|'||d.id||'|'||o.kind||'|'||o.line||'|'||v.evidence FROM edge_occurrences o JOIN path_dictionary p ON p.path_id=o.owner_id JOIN nodes s ON s.node_hash=o.src_hash JOIN nodes d ON d.node_hash=o.dst_hash JOIN coverage_evidence v ON v.evidence_id=o.confidence_id ORDER BY p.path,o.ordinal",
        "SELECT (SELECT path FROM path_dictionary WHERE path_id=resolution_coverage.path_id)||'|'||line||'|'||(SELECT expression FROM coverage_expressions WHERE expression_id=resolution_coverage.expression_id)||'|'||status||'|'||(SELECT evidence FROM coverage_evidence WHERE evidence_id=resolution_coverage.evidence_id) FROM resolution_coverage ORDER BY (SELECT path FROM path_dictionary WHERE path_id=resolution_coverage.path_id),line,(SELECT expression FROM coverage_expressions WHERE expression_id=resolution_coverage.expression_id),status,(SELECT evidence FROM coverage_evidence WHERE evidence_id=resolution_coverage.evidence_id)",
        "SELECT p.path||'|'||c.domain||'|'||hex(c.digest) FROM domain_commitments c JOIN path_dictionary p ON p.path_id=c.owner_id ORDER BY p.path,c.domain",
    ] {
        parity.push((sql, strings(&incremental, sql), strings(&cold, sql)));
    }
    drop(cold);
    drop(incremental);
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = std::path::PathBuf::from(format!("{}{suffix}", cold_path.display()));
        if sidecar.exists() {
            fs::remove_file(sidecar).unwrap();
        }
    }
    fs::remove_file(&cold_path).unwrap();
    let receipt = cold_path.with_extension("sqlite.verified.json");
    if receipt.exists() {
        fs::remove_file(receipt).unwrap();
    }
    (incremental_verified, cold_verified, dangling, facts, parity)
}
fn strings(conn: &Connection, sql: &str) -> Vec<String> {
    conn.prepare(sql)
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
#[cfg(feature = "lang-rust")]
fn outside_inventory_paths_are_not_admitted_as_deletions() {
    enum Rejection {
        Excluded,
        Ignored,
        Unlisted,
        #[cfg(unix)]
        Symlink {
            target: std::path::PathBuf,
            link: &'static str,
        },
    }
    let w = Workspace::new();
    w.write("source.rs", "pub fn source() {}\n");
    w.write("notes.txt", "excluded\n");
    w.build();
    for (case, submitted, diagnostic) in [
        (
            Rejection::Excluded,
            "notes.txt",
            "modified path outside admitted inventory: notes.txt",
        ),
        (
            Rejection::Ignored,
            "source.rs",
            "modified path outside admitted inventory: source.rs",
        ),
        (
            Rejection::Unlisted,
            "other.rs",
            "unlisted source change: source.rs",
        ),
        #[cfg(unix)]
        (
            Rejection::Symlink {
                target: w.path("source.rs"),
                link: "leaf.rs",
            },
            "leaf.rs",
            "leaf.rs",
        ),
        #[cfg(unix)]
        (
            Rejection::Symlink {
                target: std::env::temp_dir(),
                link: "escape",
            },
            "escape/out.rs",
            "escape/out.rs",
        ),
    ] {
        match &case {
            Rejection::Excluded => {}
            Rejection::Ignored => w.write(".gitignore", "source.rs\n"),
            Rejection::Unlisted => {
                w.write("source.rs", "pub fn changed() {}\n");
                w.write("other.rs", "pub fn other() {}\n");
            }
            #[cfg(unix)]
            Rejection::Symlink { target, link } => {
                std::os::unix::fs::symlink(target, w.path(link)).unwrap()
            }
        }
        let error = delta(w.root(), &w.db(), &[submitted.into()]).unwrap_err();
        assert!(format!("{error:#}").contains(diagnostic), "{error:#}");
        match case {
            Rejection::Excluded => {}
            Rejection::Ignored => w.remove(".gitignore"),
            Rejection::Unlisted => {
                w.remove("other.rs");
                w.write("source.rs", "pub fn source() {}\n");
            }
            #[cfg(unix)]
            Rejection::Symlink { link, .. } => fs::remove_file(w.path(link)).unwrap(),
        }
    }
}

#[test]
#[cfg(feature = "lang-rust")]
fn delta_exact_spelling_and_alias_renames_match_cold_inventory() {
    let w = Workspace::new();
    let linked = Workspace::new();
    let linked_alias_root = Workspace::new();
    let cases = [
        ("case/Foo.rs", "case/foo.rs"),
        ("unicode/caf\u{e9}.rs", "unicode/cafe\u{301}.rs"),
        ("reserved/a #%.rs", "reserved/b #%.rs"),
        ("old.rs", "a #%.rs"),
        ("Parent/source.rs", "parent/source.rs"),
        ("alias/Foo.rs", "alias/foo.rs"),
    ];
    for (old, _) in cases {
        w.write(old, "pub fn renamed() {}\n");
    }
    linked.write("Parent/Foo.rs", "pub fn parent() {}\n");
    linked.write("Foo.rs", "pub fn leaf() {}\n");
    linked_alias_root.write("Foo.rs", "pub fn linked() {}\n");
    fs::create_dir_all(w.path(".acdd")).unwrap();
    #[cfg(unix)]
    let (root_alias, linked_alias) = {
        use std::os::unix::fs::symlink;
        let root_alias = w.path(".acdd/root-alias");
        let linked_alias = w.path(".acdd/linked-alias");
        symlink(w.root(), &root_alias).unwrap();
        symlink(linked_alias_root.root(), &linked_alias).unwrap();
        (root_alias, linked_alias)
    };
    #[cfg(not(unix))]
    let linked_alias = linked_alias_root.root().to_path_buf();
    w.write(
        "acdd.yaml",
        &format!(
        "linked_workspaces:\n  - name: library\n    path: {}\n  - name: aliased\n    path: {}\n",
        linked.root().display(), linked_alias.display()
    ),
    );
    w.build();

    let mut renamed_files = Vec::new();
    for (old, new) in cases {
        let old_dir = std::path::Path::new(old).parent().unwrap();
        let new_dir = std::path::Path::new(new).parent().unwrap();
        let old_name = fs::read_dir(w.path(old_dir))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter_map(|name| name.into_string().ok())
            .find(|name| name.ends_with(".rs"))
            .unwrap();
        if old.starts_with("Parent/") {
            fs::rename(w.path("Parent"), w.path("parent")).unwrap();
        } else {
            fs::rename(w.path(old), w.path(new)).unwrap();
        }
        let new_key = if old.starts_with("Parent/") {
            new.to_owned()
        } else {
            let name = fs::read_dir(w.path(new_dir))
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .filter_map(|name| name.into_string().ok())
                .find(|name| name.ends_with(".rs"))
                .unwrap();
            new_dir.join(name).to_string_lossy().into_owned()
        };
        let old_key = old_dir.join(old_name).to_string_lossy().into_owned();
        if old_key != new_key {
            #[cfg(unix)]
            if old.starts_with("alias/") {
                delta(
                    &root_alias,
                    &w.db(),
                    &[old_key.clone().into(), new_key.clone().into()],
                )
                .unwrap();
            } else {
                w.delta(&[&old_key, &new_key]);
            }
            #[cfg(not(unix))]
            w.delta(&[&old_key, &new_key]);
            let paths = strings(&w.open(), "SELECT path FROM files");
            assert!(paths.contains(&new_key), "{paths:?}");
            assert!(!paths.contains(&old_key), "{paths:?}");
        }
        if new == "a #%.rs" {
            let uri = w.file_uri("a #%.rs", Some(1));
            assert!(uri.ends_with("/a%20%23%25.rs#L1"), "{uri}");
        }
        if old != "Parent/source.rs" && !old.starts_with("alias/") {
            renamed_files.push(new_key);
        }
    }
    fs::rename(linked.path("Parent"), linked.path("parent")).unwrap();
    fs::rename(linked.path("Foo.rs"), linked.path("foo.rs")).unwrap();
    fs::rename(
        linked_alias_root.path("Foo.rs"),
        linked_alias_root.path("foo.rs"),
    )
    .unwrap();
    w.delta(&[
        "[library]/Parent/Foo.rs",
        "[library]/parent/Foo.rs",
        "[library]/Foo.rs",
        "[library]/foo.rs",
        "[aliased]/Foo.rs",
        "[aliased]/foo.rs",
    ]);
    let paths = strings(&w.open(), "SELECT path FROM files ORDER BY path");
    for expected in [
        "parent/source.rs",
        "alias/foo.rs",
        "[library]/foo.rs",
        "[library]/parent/Foo.rs",
        "[aliased]/foo.rs",
    ] {
        assert!(paths.iter().any(|path| path == expected), "{paths:?}");
    }
    {
        assert_cold_parity_and_local_facts(&w);
    }
    for path in &renamed_files {
        fs::remove_file(w.path(path)).unwrap();
    }
    let removed: Vec<_> = renamed_files.iter().map(String::as_str).collect();
    w.delta(&removed);
    let paths = strings(&w.open(), "SELECT path FROM files");
    for path in &renamed_files {
        assert!(!paths.contains(path), "{paths:?}");
    }
    {
        assert_cold_parity_and_local_facts(&w);
    }
    w.write("Foo.rs", "pub fn upper() {}\n");
    w.write("caf\u{e9}.rs", "pub fn nfc() {}\n");
    w.delta(&["Foo.rs", "caf\u{e9}.rs"]);
    struct Coexistence {
        path: &'static str,
        source: &'static str,
        expected: [&'static str; 2],
        case_sensitive: bool,
    }
    for case in [
        Coexistence {
            path: "foo.rs",
            source: "pub fn lower() {}\n",
            expected: ["Foo.rs", "foo.rs"],
            case_sensitive: true,
        },
        Coexistence {
            path: "cafe\u{301}.rs",
            source: "pub fn nfd() {}\n",
            expected: ["caf\u{e9}.rs", "cafe\u{301}.rs"],
            case_sensitive: false,
        },
    ] {
        if case.case_sensitive && acdd_core::fs::path_identity::is_case_insensitive_volume(w.root())
        {
            eprintln!("case coexistence unavailable on case-insensitive volume");
            continue;
        }
        w.write(case.path, case.source);
        if case.case_sensitive {
            w.delta(&[case.path]);
            assert_eq!(
                strings(
                    &w.open(),
                    "SELECT path FROM files WHERE path IN ('Foo.rs', 'foo.rs') ORDER BY path"
                ),
                ["Foo.rs", "foo.rs"]
            );
        } else {
            let names: Vec<_> = fs::read_dir(w.root())
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .filter(|name| name.to_string_lossy().starts_with("caf"))
                .collect();
            if names.len() == 1 {
                eprintln!("Unicode coexistence unavailable on normalization-folding volume");
                continue;
            }
            assert_eq!(names.len(), 2);
            w.delta(&["cafe\u{301}.rs"]);
            let paths = strings(&w.open(), "SELECT path FROM files ORDER BY path");
            for path in ["caf\u{e9}.rs", "cafe\u{301}.rs"] {
                assert!(paths.iter().any(|p| p == path), "{paths:?}");
            }
        }
        let paths = strings(&w.open(), "SELECT path FROM files ORDER BY path");
        for path in case.expected {
            assert!(paths.iter().any(|p| p == path), "{paths:?}");
        }
        {
            assert_cold_parity_and_local_facts(&w);
        }
    }
    #[cfg(unix)]
    {
        fs::remove_file(root_alias).unwrap();
        fs::remove_file(linked_alias).unwrap();
    }
}

#[test]
fn document_mtime_json_roundtrip_preserves_commitment_input() {
    // An observed timestamp that parsed one ULP lower without float_roundtrip.
    let mtime = 1_790_494_491.067_507_7_f64;
    let encoded = serde_json::to_string(&mtime).unwrap();
    let decoded: f64 = serde_json::from_str(&encoded).unwrap();
    assert_eq!(mtime.to_bits(), decoded.to_bits(), "{encoded}");
}

#[test]
#[cfg(feature = "lang-python")]
fn one_file_edit_does_not_rewrite_unrelated_component_owners() {
    let w = Workspace::new();
    for component in 0..48 {
        w.write(
            format!("part{component:02}/a.py"),
            &format!("def value_{component}():\n    return {component}\n"),
        );
        w.write(
            format!("part{component:02}/b.py"),
            &format!("def extra_{component}():\n    return {component}\n"),
        );
    }
    w.build();
    let sql =
        "SELECT id||'|'||node_id FROM nodes WHERE path_id NOT IN(SELECT path_id FROM path_dictionary WHERE path IN('part23','part23/b.py')) ORDER BY id";
    let before = strings(&w.open(), sql);
    w.write("part23/b.py", "def extra_23():\n    return 999\n");
    let report = w.delta(&["part23/b.py"]);
    assert_eq!(report["affected_owners"], 1, "{report}");
    assert_eq!(before, strings(&w.open(), sql));
    assert_eq!(report["reparsed_files"], 1);
    assert_eq!(report["loaded_fact_files"], 0);
    assert_eq!(report["rewritten_files"], 1);
    {
        assert_cold_parity_and_local_facts(&w);
    }
}

#[test]
#[cfg(feature = "lang-python")]
fn src_namespace_edit_relinks_its_consumer_without_invalidating_siblings() {
    let w = Workspace::new();
    let provider = "services/shield/src/contextunity/shield/audit.py";
    w.write(provider, "def log_event(): return 1\n");
    w.write(
        "services/client/src/contextunity/client/main.py",
        "from contextunity.shield.audit import log_event\ndef run(): return log_event()\n",
    );
    for n in 0..20 {
        w.write(
            format!("services/other/src/contextunity/other/helper_{n}.py"),
            &format!("def helper_{n}(): return {n}\n"),
        );
        w.write(
            format!("services/other/src/contextunity/other/view_{n}.py"),
            &format!("from contextunity.other.helper_{n} import helper_{n}\ndef view(): return helper_{n}()\n"),
        );
    }
    w.build();
    w.write(provider, "def log_event_new(): return 2\n");
    let report = w.delta(&[provider]);
    assert_eq!(report["reparsed_files"], 1, "{report}");
    assert_eq!(report["rewritten_files"], 1, "{report}");
    assert_eq!(report["affected_owners"], 2, "{report}");
    assert_eq!(report["loaded_fact_files"], 1, "{report}");
    {
        assert_cold_parity_and_local_facts(&w);
    }
}

#[test]
#[cfg(feature = "lang-python")]
fn python_import_frontier_uses_semicolon_and_continuation_facts() {
    let w = Workspace::new();
    w.write(
        "provider.py",
        "def api(): return 1\ndef service(): return 1\n",
    );
    w.write("pkg/__init__.py", "");
    w.write("pkg/nested.py", "def nested_api(): return 1\n");
    w.write(
        "middle_module.py",
        "import provider; marker = 0\nimport provider as renamed\nimport pkg.nested\n",
    );
    w.write(
        "module_consumer.py",
        "from middle_module import provider, renamed\ndef use_module(): return provider.api()\ndef use_renamed_module(): return renamed.api()\n",
    );
    w.write(
        "dotted_consumer.py",
        "from middle_module import pkg\ndef use_dotted_module(): return pkg.nested.nested_api()\n",
    );
    w.write(
        "middle_alias.py",
        "# facts should preserve this logical import across its line continuation\nfrom provider import api as chosen, \\\n    service as other\nmarker = 0\n",
    );
    w.write(
        "alias_consumer.py",
        "from middle_alias import chosen\ndef use_alias(): return chosen()\n",
    );
    w.write("reexport_provider.py", "class Api: pass\n");
    w.write(
        "reexport_middle.py",
        "import reexport_provider\nExportedApi = reexport_provider.Api\n",
    );
    w.write(
        "reexport_consumer.py",
        "from reexport_middle import ExportedApi\ndef consume() -> ExportedApi: return ExportedApi()\n",
    );
    w.write("missing_provider.py", "def value(): return 1\n");
    w.write(
        "unexposed_alias.py",
        "import missing_provider as _provider\nmarker = 0\n",
    );
    w.write(
        "unexposed_consumer.py",
        "from unexposed_alias import marker\ndef call_constant(): return marker\n",
    );
    w.build();
    enum Frontier {
        SemicolonAndContinuation,
        Dotted,
        Reexport,
        MissingExports,
    }
    struct Case {
        frontier: Frontier,
        provider: &'static str,
        source: &'static str,
    }
    for case in [
        Case {
            frontier: Frontier::SemicolonAndContinuation,
            provider: "provider.py",
            source: "def api(): return 2\ndef service(): return 3\ndef added(): return 4\n",
        },
        Case {
            frontier: Frontier::Dotted,
            provider: "pkg/nested.py",
            source: "def nested_api(): return 2\ndef added(): return 3\n",
        },
        Case {
            frontier: Frontier::Reexport,
            provider: "reexport_provider.py",
            source: "class Api:\n    def value(self): return 1\nclass Added: pass\n",
        },
        Case {
            frontier: Frontier::MissingExports,
            provider: "missing_provider.py",
            source: "def value(): return 2\ndef added(): return 3\n",
        },
    ] {
        w.write(case.provider, case.source);
        let report = w.delta(&[case.provider]);
        match case.frontier {
            Frontier::SemicolonAndContinuation => {
                assert!(
        report["loaded_fact_files"].as_u64().unwrap_or_default() >= 2,
        "both intermediate import owners should be evaluated from indexed facts: {report}"
    );
            }
            Frontier::Dotted => {
                let dotted_report = &report;
                assert!(
                    dotted_report["loaded_fact_files"]
                        .as_u64()
                        .unwrap_or_default()
                        >= 2,
                    "plain dotted module import should expand from indexed facts: {dotted_report}"
                );
            }
            Frontier::Reexport => {
                assert_eq!(
        report["loaded_fact_files"], 2,
        "the direct import owner and its indexed re-export consumer should be evaluated: {report}"
    );
            }
            Frontier::MissingExports => {
                assert_eq!(
        report["loaded_fact_files"],
        2,
        "the direct import owner and its consumer should be evaluated because module export facts are unavailable: {report}"
    );
            }
        }
        {
            assert_cold_parity_and_local_facts(&w);
        }
    }
}

#[test]
#[cfg(feature = "lang-python")]
fn linked_component_transfer_preserves_unmodified_containment_edges() {
    let w = Workspace::new();
    let linked = Workspace::new();
    w.write("local/a.py", "def local(): pass\n");
    linked.write("src/b.py", "def bravo(): pass\n");
    linked.write("src/c.py", "def charlie(): pass\n");
    w.write("acdd.yaml", &format!("roots: [local]\nlinked_workspaces:\n  - name: linked\n    path: {}\n    roots: [src]\n", linked.root().display()));
    w.build();
    let untouched_sql = "SELECT id||'|'||node_id FROM nodes WHERE path_id=(SELECT path_id FROM path_dictionary WHERE path='local/a.py') ORDER BY id";
    let before = strings(&w.open(), untouched_sql);
    linked.write("src/a.py", "def alpha(): pass\n");
    let report = w.delta(&["[linked]/src/a.py"]);
    assert_eq!(report["rewritten_files"], 2, "{report}");
    assert_eq!(report["loaded_fact_files"], 1, "{report}");
    assert_eq!(before, strings(&w.open(), untouched_sql));
    {
        assert_cold_parity_and_local_facts(&w);
    }
    for path in ["src/a.py", "src/b.py", "src/c.py"] {
        linked.remove(path);
        w.delta(&[&format!("[linked]/{path}")]);
        {
            assert_cold_parity_and_local_facts(&w);
        }
    }
}

#[test]
#[cfg(feature = "lang-python")]
fn provider_addition_ambiguity_and_removal_relink_consumers_and_docs() {
    let w = Workspace::new();
    w.write(
        "consumer.py",
        "from lib import provide\ndef consume():\n    return provide()\n",
    );
    w.write("docs/api.md", "# API\nUse `provide` to read the value.\n");
    w.write("other/a.py", "def untouched(): pass\n");
    w.build();
    for (path, source) in [
        ("lib.py", "def provide(): return 1\n"),
        ("lib/__init__.py", "def provide(): return 2\n"),
    ] {
        w.write(path, source);
        w.delta(&[path]);
        {
            assert_cold_parity_and_local_facts(&w);
        }
    }
    assert_eq!(strings(&w.open(), "SELECT status FROM resolution_coverage WHERE (SELECT path FROM path_dictionary WHERE path_id=resolution_coverage.path_id)='consumer.py' AND (SELECT expression FROM coverage_expressions WHERE expression_id=resolution_coverage.expression_id)='provide' ORDER BY line"), ["ambiguous", "unresolved"]);
    for path in ["lib/__init__.py", "lib.py"] {
        w.remove(path);
        w.delta(&[path]);
        {
            assert_cold_parity_and_local_facts(&w);
        }
    }
    assert_eq!(
        strings(
            &w.open(),
            "SELECT (SELECT id FROM nodes WHERE node_hash=dst_hash) FROM edges WHERE kind='documents'"
        ),
        Vec::<String>::new()
    );
}

#[test]
#[cfg(feature = "lang-python")]
fn component_representative_mutations_match_cold_builds() {
    let w = Workspace::new();
    w.write("part/b.py", "def bravo(): pass\n");
    w.write("part/c.py", "def charlie(): pass\n");
    w.write("other/a.py", "def unrelated(): pass\n");
    w.build();
    for (changed, source) in [
        ("part/c.py", "def charlie(): return 1\n"),
        ("part/b.py", "def bravo(): return 2\n"),
        ("part/a.py", "def alpha(): pass\n"),
    ] {
        w.write(changed, source);
        w.delta(&[changed]);
        {
            assert_cold_parity_and_local_facts(&w);
        }
    }
    fs::rename(w.path("part/a.py"), w.path("part/d.py")).unwrap();
    w.delta(&["part/a.py", "part/d.py"]);
    {
        assert_cold_parity_and_local_facts(&w);
    }
    for path in ["part/b.py", "part/c.py", "part/d.py"] {
        w.remove(path);
        w.delta(&[path]);
        {
            assert_cold_parity_and_local_facts(&w);
        }
    }
    let conn = w.open();
    assert_eq!(
        strings(
            &conn,
            "SELECT id FROM nodes WHERE kind='component' ORDER BY id"
        ),
        ["component:other"]
    );
}

#[test]
#[cfg(feature = "lang-rust")]
fn dyn_trait_dispatch_add_change_and_remove_impls_match_cold_builds() {
    let candidates = "SELECT d.id FROM edges e JOIN nodes s ON s.node_hash=e.src_hash \
        JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.name='caller' \
        AND e.kind='possible_calls' ORDER BY d.id";
    let w = Workspace::new();
    w.write(
        "src/defs.rs",
        "pub trait Work { fn run(&self); } pub trait Other { fn run(&self); }\n",
    );
    w.write(
        "src/alpha.rs",
        "use crate::defs::Work; pub struct Alpha; impl Work for Alpha { fn run(&self) {} }\n",
    );
    w.write(
        "src/caller.rs",
        "use crate::defs::Work; pub fn caller(value: &dyn Work) { value.run(); }\n",
    );
    w.build();
    for (operation, initial, replacement, expected) in [
        ("add", None, Some("use crate::defs::Work; pub struct Beta; impl Work for Beta { fn run(&self) {} }\n"), 2),
        ("change", Some("use crate::defs::Work; pub struct Beta; impl Work for Beta { fn run(&self) {} }\n"), Some("use crate::defs::Other; pub struct Beta; impl Other for Beta { fn run(&self) {} }\n"), 1),
        ("remove", Some("use crate::defs::Work; pub struct Beta; impl Work for Beta { fn run(&self) {} }\n"), None, 1),
    ] {
        if let Some(source) = initial {
            w.write("src/beta.rs", source);
            w.delta(&["src/beta.rs"]);
        }
        let initial_count = if initial.is_some() { 2 } else { 1 };
        assert_eq!(strings(&w.open(), candidates).len(), initial_count, "{operation}: fixture must resolve cross-file trait candidates");
        match replacement {
            Some(source) => w.write("src/beta.rs", source),
            None => w.remove("src/beta.rs"),
        }
        let report = delta(w.root(), &w.db(), &["src/beta.rs".into()]).unwrap();
        let cold_path = w.path(".acdd/cold-dispatch.sqlite");
        w.build_to(&cold_path);
        let cold = reader::open(&cold_path, w.root()).unwrap();
        let expected_candidates = strings(&cold, candidates);
        assert_eq!(expected_candidates.len(), expected, "{operation}: cold build fixture must retain bounded dispatch");
        assert_eq!(strings(&w.open(), candidates), expected_candidates, "{operation}: unchanged caller must match cold-build candidate edges; delta={report}");
        drop(cold);
        for suffix in ["", "-wal", "-shm", "-journal", ".verified.json"] {
            let path = std::path::PathBuf::from(format!("{}{suffix}", cold_path.display()));
            if path.exists() {
                fs::remove_file(path).unwrap();
            }
        }
        assert_cold_parity_and_local_facts(&w);
        if replacement.is_some() {
            w.remove("src/beta.rs");
            w.delta(&["src/beta.rs"]);
        }
    }
}

fn assert_cold_parity_and_local_facts(w: &Workspace) {
    let (incremental_verified, cold_verified, dangling, facts, parity) = cold_comparison(w);
    assert!(incremental_verified);
    assert!(cold_verified);
    assert_eq!(dangling, 0);
    for (path, facts_blob) in facts {
        assert!(
            facts_blob.starts_with(b"ACDD-LOCAL-FACTS\0\x07"),
            "{path}: newly written local facts use the typed binary format"
        );
        crate::common::decode_local_facts(&facts_blob).unwrap();
        assert!(!commitments::hash(&facts_blob).is_empty(), "{path}");
    }
    for (sql, incremental, cold) in parity {
        assert_eq!(incremental, cold, "{sql}");
    }
}

#[cfg(feature = "lang-rust")]
fn assert_aggregate(w: &Workspace, owner: &str, count: usize) {
    let actual = strings(
        &w.open(),
        "SELECT (SELECT path FROM path_dictionary WHERE path_id=edges.path_id)||'|'||occurrence_count FROM edges WHERE kind='implements'",
    );
    let expected = if count == 0 {
        Vec::new()
    } else {
        vec![format!("{owner}|{count}")]
    };
    assert_eq!(actual, expected);
}

#[test]
#[cfg(feature = "lang-rust")]
fn shared_aggregate_deletion_reseals_transferred_and_unchanged_owners() {
    enum Operation {
        Delete,
        Add,
        Edit,
        Rename(&'static str),
    }
    struct Case {
        operation: Operation,
        path: &'static str,
        owner: &'static str,
        occurrences: usize,
        affected_owners: u64,
        reparsed_files: Option<u64>,
        rewritten_files: u64,
    }
    let w = Workspace::new();
    let base = [
        (
            "impl_a/a.rs",
            "use src::defs as d; use src::defs::Trait as X; impl X for d::Thing {}\n",
        ),
        (
            "impl_b/b.rs",
            "use src::defs as e; use src::defs::Trait as Y; impl Y for e::Thing {}\n",
        ),
    ];
    w.write("src/defs.rs", "pub struct Thing; pub trait Trait {}\n");
    for (path, source) in base {
        w.write(path, source);
    }
    w.build();
    assert_aggregate(&w, "impl_a/a.rs", 2);
    for case in [
        Case {
            operation: Operation::Delete,
            path: "impl_a/a.rs",
            owner: "impl_b/b.rs",
            occurrences: 1,
            affected_owners: 1,
            reparsed_files: Some(0),
            rewritten_files: 0,
        },
        Case {
            operation: Operation::Delete,
            path: "impl_b/b.rs",
            owner: "impl_a/a.rs",
            occurrences: 1,
            affected_owners: 1,
            reparsed_files: Some(0),
            rewritten_files: 0,
        },
        Case {
            operation: Operation::Add,
            path: "impl_0/new.rs",
            owner: "impl_0/new.rs",
            occurrences: 3,
            affected_owners: 1,
            reparsed_files: Some(1),
            rewritten_files: 1,
        },
        Case {
            operation: Operation::Add,
            path: "impl_z/new.rs",
            owner: "impl_a/a.rs",
            occurrences: 3,
            affected_owners: 1,
            reparsed_files: Some(1),
            rewritten_files: 1,
        },
        Case {
            operation: Operation::Edit,
            path: "impl_a/a.rs",
            owner: "impl_b/b.rs",
            occurrences: 1,
            affected_owners: 1,
            reparsed_files: None,
            rewritten_files: 1,
        },
        Case {
            operation: Operation::Edit,
            path: "impl_b/b.rs",
            owner: "impl_a/a.rs",
            occurrences: 1,
            affected_owners: 1,
            reparsed_files: None,
            rewritten_files: 1,
        },
        Case {
            operation: Operation::Rename("impl_z/z.rs"),
            path: "impl_a/a.rs",
            owner: "impl_b/b.rs",
            occurrences: 2,
            affected_owners: 2,
            reparsed_files: None,
            rewritten_files: 1,
        },
        Case {
            operation: Operation::Rename("impl_0/z.rs"),
            path: "impl_b/b.rs",
            owner: "impl_0/z.rs",
            occurrences: 2,
            affected_owners: 2,
            reparsed_files: None,
            rewritten_files: 1,
        },
    ] {
        let mut changed = vec![case.path];
        match case.operation {
            Operation::Delete => w.remove(case.path),
            Operation::Add => w.write(
                case.path,
                "use src::defs as f; use src::defs::Trait as Z; impl Z for f::Thing {}\n",
            ),
            Operation::Edit => w.write(case.path, "pub fn placeholder() {}\n"),
            Operation::Rename(new) => {
                fs::create_dir_all(w.path(new).parent().unwrap()).unwrap();
                fs::rename(w.path(case.path), w.path(new)).unwrap();
                changed.push(new);
            }
        }
        let report = w.delta(&changed);
        assert_eq!(report["affected_owners"], case.affected_owners, "{report}");
        if let Some(reparsed_files) = case.reparsed_files {
            assert_eq!(report["reparsed_files"], reparsed_files, "{report}");
        }
        assert_eq!(report["loaded_fact_files"], 0, "{report}");
        assert_eq!(report["rewritten_files"], case.rewritten_files, "{report}");
        assert_aggregate(&w, case.owner, case.occurrences);
        assert_cold_parity_and_local_facts(&w);
        if matches!(case.operation, Operation::Delete) {
            w.remove(case.owner);
            w.delta(&[case.owner]);
            assert_aggregate(&w, "", 0);
            assert_cold_parity_and_local_facts(&w);
            changed.push(case.owner);
        }
        // Restore both indexed contributions and remove any added/renamed path.
        for path in &changed {
            if !base.iter().any(|(base_path, _)| base_path == path) {
                w.remove(path);
            }
        }
        for (path, source) in base {
            w.write(path, source);
        }
        w.delta(&changed);
        assert_aggregate(&w, "impl_a/a.rs", 2);
    }
}

#[test]
#[cfg(feature = "lang-vue")]
fn vue_setup_body_edits_refresh_calls_and_preserve_consumer_contracts() {
    let w = Workspace::new();
    w.write(
        "Provider.vue",
        "<script setup>\nexport function run() { defineProps(); return 1; }\n</script>\n",
    );
    w.write(
        "consumer.ts",
        "import { run } from './Provider.vue';\nrun();\n",
    );
    w.build();
    let consumer_hashes = |conn: &Connection| {
        strings(conn,
        "SELECT domain||'|'||hex(digest) FROM domain_commitments WHERE owner_id=(SELECT path_id FROM path_dictionary WHERE path='consumer.ts') ORDER BY domain")
    };
    let before = consumer_hashes(&w.open());
    assert_eq!(
        strings(
            &w.open(),
            "SELECT status FROM resolution_coverage WHERE (SELECT path FROM path_dictionary WHERE path_id=resolution_coverage.path_id)='consumer.ts' AND (SELECT expression FROM coverage_expressions WHERE expression_id=resolution_coverage.expression_id)='run' AND line=2"
        ),
        ["resolved"]
    );
    w.write(
        "Provider.vue",
        "<script setup>\nexport function run() {\n  defineOptions();\n  return 1;\n}\n</script>\n",
    );
    let report = w.delta(&["Provider.vue"]);
    assert_eq!(report["affected_owners"], 1, "{report}");
    assert_eq!(report["reparsed_files"], 1, "{report}");
    assert_eq!(consumer_hashes(&w.open()), before);
    assert_eq!(strings(&w.open(), "SELECT status||'|'||reason_id||'|'||(SELECT evidence FROM coverage_evidence WHERE evidence_id=resolution_coverage.evidence_id) FROM resolution_coverage WHERE (SELECT path FROM path_dictionary WHERE path_id=resolution_coverage.path_id)='Provider.vue' AND (SELECT expression FROM coverage_expressions WHERE expression_id=resolution_coverage.expression_id)='defineOptions'"), [format!("external|{}|builtin:vue_macro; rule:vue-runtime:component-macros", acdd_core::contracts::facts::UnresolvedReason::LanguageBuiltin.id())]);
    {
        assert_cold_parity_and_local_facts(&w);
    }
}

#[cfg(feature = "lang-rust")]
#[test]
fn added_trait_implementor_refreshes_unchanged_caller_candidates() {
    let workspace = Workspace::new();
    for (path, source) in [
        ("defs.rs", "pub trait Work { fn run(&self); }\n"),
        (
            "alpha.rs",
            "use crate::defs::Work; pub struct Alpha; impl Work for Alpha { fn run(&self) {} }\n",
        ),
        (
            "caller.rs",
            "use crate::defs::Work; pub fn caller(value: &dyn Work) { value.run(); }\n",
        ),
    ] {
        workspace.write(format!("src/{path}"), source);
    }
    let root = workspace.root();
    let db = workspace.db();
    let candidates = |path: &std::path::Path| {
        let conn = reader::open(path, root).unwrap();
        let mut statement = conn.prepare("SELECT d.id FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.name='caller' AND e.kind='possible_calls' ORDER BY d.id").unwrap();
        let result = statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        result
    };
    workspace.build();
    assert_eq!(
        candidates(&db).len(),
        1,
        "cold build links caller to existing Alpha::run candidate"
    );
    let cold = workspace.path(".acdd/cold.sqlite");
    workspace.write(
        "src/beta.rs",
        "use crate::defs::Work; pub struct Beta; impl Work for Beta { fn run(&self) {} }\n",
    );
    delta(root, &db, &[std::path::PathBuf::from("src/beta.rs")]).unwrap();
    workspace.build_to(&cold);
    assert_eq!(
        candidates(&db),
        candidates(&cold),
        "delta and cold builds discover the same dynamic candidates after a new implementor is added"
    );
    assert_eq!(candidates(&db).len(), 2);
}

#[cfg(feature = "lang-python")]
#[test]
fn python_protocol_dispatch_delta_matches_cold_builds() {
    let candidates = "SELECT d.id FROM edges e JOIN nodes s ON s.node_hash=e.src_hash \
        JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.name='prod_send' \
        AND e.kind='possible_calls' ORDER BY d.id";
    let w = Workspace::new();
    w.write(
        "contracts.py",
        "from typing import Protocol\nclass Sender(Protocol):\n    def send(self, msg: str) -> None: ...\n",
    );
    w.write(
        "prod_a.py",
        "from contracts import Sender\nclass ProdImpl(Sender):\n    def send(self, msg: str) -> None:\n        pass\n",
    );
    w.write(
        "caller.py",
        "from contracts import Sender\ndef prod_send(sender: Sender) -> None:\n    sender.send(\"hi\")\n",
    );
    w.write("helper.py", "def helper() -> int:\n    return 1\n");
    w.build();
    assert_eq!(strings(&w.open(), candidates).len(), 1);

    // (a) Add new unimported implementor file
    w.write(
        "prod_b.py",
        "from contracts import Sender\nclass BetaImpl(Sender):\n    def send(self, msg: str) -> None:\n        pass\n",
    );
    w.delta(&["prod_b.py"]);
    assert_eq!(strings(&w.open(), candidates).len(), 2);
    assert_cold_parity_and_local_facts(&w);

    // (b) Edit ONLY caller file — must preserve existing PossibleCalls edges
    w.write(
        "caller.py",
        "from contracts import Sender\ndef prod_send(sender: Sender) -> None:\n    sender.send(\"updated\")\n",
    );
    w.delta(&["caller.py"]);
    assert_eq!(strings(&w.open(), candidates).len(), 2);
    assert_cold_parity_and_local_facts(&w);

    // (c) Implementor loses required method
    w.write(
        "prod_b.py",
        "from contracts import Sender\nclass BetaImpl(Sender):\n    def other(self) -> None:\n        pass\n",
    );
    w.delta(&["prod_b.py"]);
    assert_eq!(strings(&w.open(), candidates).len(), 1);
    assert_cold_parity_and_local_facts(&w);

    // (d) Delete implementor file
    w.remove("prod_b.py");
    w.delta(&["prod_b.py"]);
    assert_eq!(strings(&w.open(), candidates).len(), 1);
    assert_cold_parity_and_local_facts(&w);

    // (e) Overflow 9 -> 8 transition (0 persisted possible_calls -> 8)
    for i in 1..=8 {
        let p = format!("extra_{i}.py");
        w.write(
            &p,
            &format!("from contracts import Sender\nclass Extra{i}(Sender):\n    def send(self, msg: str) -> None:\n        pass\n"),
        );
        w.delta(&[&p]);
    }
    assert_eq!(strings(&w.open(), candidates).len(), 0);
    assert_cold_parity_and_local_facts(&w);
    w.remove("extra_8.py");
    w.delta(&["extra_8.py"]);
    assert_eq!(strings(&w.open(), candidates).len(), 8);
    assert_cold_parity_and_local_facts(&w);

    // (f) Unrelated helper edit does not hydrate candidates
    w.write("helper.py", "def helper() -> int:\n    return 2\n");
    let report = w.delta(&["helper.py"]);
    assert_eq!(report["loaded_fact_files"], 0, "{report}");
    assert_cold_parity_and_local_facts(&w);

    // (g) Non-called required attribute edit seeds caller via upward contract walk
    w.write(
        "contracts.py",
        "from typing import Protocol\nclass Sender(Protocol):\n    code: int\n    def send(self, msg: str) -> None: ...\n",
    );
    w.write(
        "prod_a.py",
        "from contracts import Sender\nclass ProdImpl(Sender):\n    code: int = 1\n    def send(self, msg: str) -> None:\n        pass\n",
    );
    w.delta(&["contracts.py", "prod_a.py"]);
    w.write(
        "prod_a.py",
        "from contracts import Sender\nclass ProdImpl(Sender):\n    def send(self, msg: str) -> None:\n        pass\n",
    );
    w.delta(&["prod_a.py"]);
    assert_cold_parity_and_local_facts(&w);

    // (h) Plain base class (no bases of its own), caller-only edit
    w.write(
        "plain.py",
        "class P:\n    def go(self) -> None:\n        pass\n",
    );
    w.write(
        "p2.py",
        "from plain import P\nclass P2(P):\n    def go(self) -> None:\n        pass\n",
    );
    w.write(
        "ucall.py",
        "from plain import P\ndef u_plain(x: P) -> None:\n    x.go()\n",
    );
    w.delta(&["plain.py", "p2.py", "ucall.py"]);
    w.write(
        "ucall.py",
        "from plain import P\ndef u_plain(x: P) -> None:\n    x.go()  # edited\n",
    );
    w.delta(&["ucall.py"]);
    assert_cold_parity_and_local_facts(&w);

    // (i) Python union caller (Sender | Other) + add-implementor
    w.write("other_proto.py", "from typing import Protocol\nclass Other(Protocol):\n    def send(self, msg: str) -> None: ...\n");
    w.write("union_call.py", "from contracts import Sender\nfrom other_proto import Other\ndef u_send(x: Sender | Other) -> None:\n    x.send('u')\n");
    w.delta(&["other_proto.py", "union_call.py"]);
    w.write("u_impl.py", "from contracts import Sender\nclass UImpl(Sender):\n    def send(self, msg: str) -> None:\n        pass\n");
    w.delta(&["u_impl.py"]);
    assert_cold_parity_and_local_facts(&w);

    // (j) Aliased inherited base add-implementor
    w.write(
        "mixin.py",
        "class Mixin:\n    def send(self, msg: str) -> None:\n        pass\n",
    );
    w.delta(&["mixin.py"]);
    w.write("aliased.py", "from contracts import Sender as S\nfrom mixin import Mixin as M\nclass N(M, S):\n    pass\n");
    w.delta(&["aliased.py"]);
    assert_cold_parity_and_local_facts(&w);

    // (k) Scaling guard: 100 unrelated classes sharing __init__ and close (no contracts)
    let sw = Workspace::new();
    for i in 0..100 {
        sw.write(
            format!("s_{i}.py"),
            &format!("class Base{i}:\n    pass\nclass Svc{i}(Base{i}):\n    def __init__(self) -> None:\n        pass\n    def close(self) -> int:\n        return {i}\n"),
        );
    }
    sw.write(
        "s_caller.py",
        "from s_0 import Svc0\ndef run() -> int:\n    return Svc0().close()\n",
    );
    sw.build();
    sw.write("s_0.py", "class Base0:\n    pass\nclass Svc0(Base0):\n    def __init__(self) -> None:\n        pass\n    def close(self) -> int:\n        return 999\n");
    let body_report = sw.delta(&["s_0.py"]);
    assert_eq!(
        body_report["loaded_fact_files"], 0,
        "body-only edit must not fan out: {body_report}"
    );
    assert_eq!(body_report["affected_owners"], 1, "{body_report}");
    sw.write("s_0.py", "class Base0:\n    pass\nclass Svc0(Base0):\n    def __init__(self) -> None:\n        pass\n    def close(self, flag: bool = False) -> int:\n        return 999\n");
    let sig_report = sw.delta(&["s_0.py"]);
    assert!(
        sig_report["loaded_fact_files"].as_u64().unwrap_or(99) <= 1,
        "signature edit must stay O(frontier): {sig_report}"
    );
    assert_eq!(sig_report["affected_owners"], 2, "{sig_report}");
}

#[cfg(feature = "lang-python")]
#[test]
fn python_structural_protocol_add_and_remove_match_cold_builds() {
    let candidates = "SELECT d.id FROM edges e JOIN nodes s ON s.node_hash=e.src_hash \
        JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.name='commerce' \
        AND e.kind='possible_calls' ORDER BY d.id";
    let w = Workspace::new();
    w.write(
        "contracts.py",
        "from typing import Protocol\nclass ChannelProtocol(Protocol):\n    def open_snapshot(self) -> str: ...\n",
    );
    w.write(
        "alpha.py",
        "class AlphaChannel:\n    def open_snapshot(self) -> str:\n        return 'a'\n",
    );
    w.write(
        "commerce.py",
        "from contracts import ChannelProtocol\ndef commerce(ch: ChannelProtocol) -> str:\n    return ch.open_snapshot()\n",
    );
    w.build();
    assert_eq!(strings(&w.open(), candidates).len(), 1);

    // Add structural implementor (no inheritance)
    w.write(
        "beta.py",
        "class BetaChannel:\n    def open_snapshot(self) -> str:\n        return 'b'\n",
    );
    w.delta(&["beta.py"]);
    assert_eq!(strings(&w.open(), candidates).len(), 2);
    assert_cold_parity_and_local_facts(&w);

    // Remove structural implementor
    w.remove("beta.py");
    w.delta(&["beta.py"]);
    assert_eq!(strings(&w.open(), candidates).len(), 1);
    assert_cold_parity_and_local_facts(&w);

    // Aliased `Protocol as P` + inherited implementor caller-only edit + sub-protocol seeding + non-called attr edit
    let aw = Workspace::new();
    aw.write(
        "contracts.py",
        "from typing import Protocol as P\nclass BaseProto(P):\n    code: str\n    def run(self) -> str: ...\nclass SubProto(BaseProto, P):\n    label: str\n",
    );
    aw.write(
        "base_impl.py",
        "class BaseImpl:\n    def run(self) -> str:\n        return 'ok'\n",
    );
    aw.write(
        "horoshop.py",
        "from base_impl import BaseImpl\nclass Horoshop(BaseImpl):\n    code: str = 'h'\n",
    );
    aw.write(
        "caller.py",
        "from contracts import BaseProto\ndef invoke_base(c: BaseProto) -> str:\n    return c.run()\n",
    );
    aw.write(
        "caller_sub.py",
        "from contracts import SubProto\ndef invoke_sub(s: SubProto) -> str:\n    return s.run()\n",
    );
    aw.build();
    assert_cold_parity_and_local_facts(&aw);
    // Caller-only edit must preserve inherited implementor edge via aliased Protocol
    aw.write(
        "caller.py",
        "from contracts import BaseProto\ndef invoke_base(c: BaseProto) -> str:\n    return c.run()  # edit\n",
    );
    aw.delta(&["caller.py"]);
    assert_cold_parity_and_local_facts(&aw);
    // Non-called required attribute edit (gains label on Horoshop -> matches SubProto in isolated caller_sub.py)
    aw.write(
        "horoshop.py",
        "from base_impl import BaseImpl\nclass Horoshop(BaseImpl):\n    code: str = 'h'\n    label: str = 'l'\n",
    );
    aw.delta(&["horoshop.py"]);
    let sub_calls = "SELECT d.id FROM edges e JOIN nodes s ON s.node_hash=e.src_hash \
        JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.name='invoke_sub' \
        AND e.kind='possible_calls' ORDER BY d.id";
    assert_eq!(strings(&aw.open(), sub_calls).len(), 1);
    assert_cold_parity_and_local_facts(&aw);
    // Non-called required attribute removed (loses code -> drops both)
    aw.write(
        "horoshop.py",
        "from base_impl import BaseImpl\nclass Horoshop(BaseImpl):\n    label: str = 'l'\n",
    );
    aw.delta(&["horoshop.py"]);
    assert_eq!(strings(&aw.open(), sub_calls).len(), 0);
    assert_cold_parity_and_local_facts(&aw);

    // Base-list edit H(B) -> H(B, M) completes protocol via same-file ancestor members
    let bw = Workspace::new();
    bw.write(
        "contracts.py",
        "from typing import Protocol\nclass P(Protocol):\n    code: str\n    def go(self) -> str: ...\n",
    );
    bw.write(
        "impl.py",
        "class B:\n    def go(self) -> str: return 'ok'\nclass M:\n    code: str = 'm'\nclass H(B):\n    pass\n",
    );
    bw.write(
        "commerce.py",
        "from contracts import P\ndef commerce(ch: P) -> str:\n    return ch.go()\n",
    );
    bw.build();
    assert_eq!(strings(&bw.open(), candidates).len(), 0);
    bw.write(
        "impl.py",
        "class B:\n    def go(self) -> str: return 'ok'\nclass M:\n    code: str = 'm'\nclass H(B, M):\n    pass\n",
    );
    bw.delta(&["impl.py"]);
    assert_eq!(strings(&bw.open(), candidates).len(), 1);
    assert_cold_parity_and_local_facts(&bw);

    // Aliased mixin base + same-name foreign Base collision under caller-only delta
    let cw = Workspace::new();
    cw.write(
        "pbase.py",
        "from typing import Protocol\nclass Base(Protocol):\n    def more(self) -> str: ...\n",
    );
    cw.write(
        "other.py",
        "class Base:\n    def weird(self) -> str: return 'w'\n",
    );
    cw.write(
        "contracts.py",
        "from typing import Protocol\nfrom pbase import Base as PB\nclass P(PB, Protocol):\n    def go(self) -> str: ...\n",
    );
    cw.write(
        "impl1.py",
        "class I1:\n    def go(self) -> str: return '1'\n    def more(self) -> str: return 'm1'\n",
    );
    cw.write(
        "commerce.py",
        "from contracts import P\nfrom other import Base\ndef commerce(ch: P, b: Base) -> str:\n    return b.weird() + ch.go()\n",
    );
    cw.build();
    assert_eq!(strings(&cw.open(), candidates).len(), 1);
    cw.write(
        "commerce.py",
        "from contracts import P\nfrom other import Base\ndef commerce(ch: P, b: Base) -> str:\n    return b.weird() + ch.go()  # edit\n",
    );
    cw.delta(&["commerce.py"]);
    assert_eq!(strings(&cw.open(), candidates).len(), 1);
    assert_cold_parity_and_local_facts(&cw);

    // Bounded O(affected) scaling: unrelated __init__ edit alongside nominal ChannelProtocol subclasses
    // + common-method multi-member Protocol edit alongside unrelated classes sharing run()
    let sw = Workspace::new();
    sw.write(
        "contracts.py",
        "from typing import Protocol\nclass ChannelProtocol(Protocol):\n    def run(self) -> None: ...\n    def rare_channel_snapshot(self) -> str: ...\n",
    );
    sw.write(
        "caller.py",
        "from contracts import ChannelProtocol\ndef call_ch(ch: ChannelProtocol) -> None:\n    ch.run()\n",
    );
    sw.write("base_svc.py", "class BaseService:\n    pass\n");
    sw.write(
        "real.py",
        "from base_svc import BaseService\nclass Real(BaseService):\n    def run(self) -> None: pass\n    def rare_channel_snapshot(self) -> str:\n        return 'r'\n",
    );
    sw.write(
        "leaf.py",
        "class Leaf:\n    def __init__(self) -> None: pass\n",
    );
    for i in 0..20 {
        sw.write(
            format!("nom_{i}.py"),
            &format!("from contracts import ChannelProtocol\nclass Nom{i}(ChannelProtocol):\n    def __init__(self) -> None: pass\n    def run(self) -> None: pass\n    def rare_channel_snapshot(self) -> str: return ''\n"),
        );
        sw.write(
            format!("noise_{i}.py"),
            &format!("from base_svc import BaseService\nclass Noise{i}(BaseService):\n    def __init__(self) -> None: pass\n    def run(self) -> None: pass\n"),
        );
    }
    sw.build();
    sw.write(
        "leaf.py",
        "class Leaf:\n    def __init__(self) -> None:\n        self.x = 1\n",
    );
    let init_report = sw.delta(&["leaf.py"]);
    assert_eq!(init_report["affected_owners"], 1, "{init_report}");
    assert_eq!(init_report["loaded_fact_files"], 0, "{init_report}");
    sw.write(
        "caller.py",
        "from contracts import ChannelProtocol\ndef call_ch(ch: ChannelProtocol) -> None:\n    ch.run()  # edit\n",
    );
    let rare_report = sw.delta(&["caller.py"]);
    let loaded = rare_report["loaded_fact_files"].as_u64().unwrap_or(999);
    assert_eq!(
        loaded, 23,
        "directed down-then-up hydration must load contracts+real+base_svc+20 nom (0 of 20 shared-base noise): {rare_report}"
    );
    assert_cold_parity_and_local_facts(&sw);
}

#[cfg(feature = "lang-typescript")]
#[test]
fn typescript_interface_dispatch_delta_matches_cold_builds() {
    let candidates = "SELECT d.id FROM edges e JOIN nodes s ON s.node_hash=e.src_hash \
        JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.name='invoke' \
        AND e.kind='possible_calls' ORDER BY d.id";
    let w = Workspace::new();
    w.write("contracts.ts", "export interface Runner { run(): void; }\n");
    w.write(
        "alpha.ts",
        "import { Runner } from './contracts';\nexport class Alpha implements Runner { run(): void {} }\n",
    );
    w.write(
        "caller.ts",
        "import { Runner } from './contracts';\nexport function invoke(r: Runner): void { r.run(); }\n",
    );
    w.build();
    assert_eq!(strings(&w.open(), candidates).len(), 1);

    // (a) Add new unimported implementor file
    w.write(
        "beta.ts",
        "import { Runner } from './contracts';\nexport class Beta implements Runner { run(): void {} }\n",
    );
    w.delta(&["beta.ts"]);
    assert_eq!(strings(&w.open(), candidates).len(), 2);
    assert_cold_parity_and_local_facts(&w);

    // (b) Edit ONLY caller file — must preserve existing PossibleCalls edges
    w.write(
        "caller.ts",
        "import { Runner } from './contracts';\nexport function invoke(r: Runner): void { const x = r; x.run(); }\n",
    );
    w.delta(&["caller.ts"]);
    assert_eq!(strings(&w.open(), candidates).len(), 2);
    assert_cold_parity_and_local_facts(&w);

    // (c) Implementor loses required method
    w.write(
        "beta.ts",
        "import { Runner } from './contracts';\nexport class Beta implements Runner { other(): void {} }\n",
    );
    w.delta(&["beta.ts"]);
    assert_eq!(strings(&w.open(), candidates).len(), 1);
    assert_cold_parity_and_local_facts(&w);

    // (d) Delete implementor file
    w.remove("beta.ts");
    w.delta(&["beta.ts"]);
    assert_eq!(strings(&w.open(), candidates).len(), 1);
    assert_cold_parity_and_local_facts(&w);

    // (e) Overflow 9 -> 8 transition
    for i in 1..=8 {
        let p = format!("extra_{i}.ts");
        w.write(
            &p,
            &format!("import {{ Runner }} from './contracts';\nexport class Extra{i} implements Runner {{ run(): void {{}} }}\n"),
        );
        w.delta(&[&p]);
    }
    assert_eq!(strings(&w.open(), candidates).len(), 0);
    assert_cold_parity_and_local_facts(&w);
    w.remove("extra_8.ts");
    w.delta(&["extra_8.ts"]);
    assert_eq!(strings(&w.open(), candidates).len(), 8);
    assert_cold_parity_and_local_facts(&w);

    // (f) Edit base class inherited by unimported subclass
    w.write("base.ts", "export class Base { run(): void {} }\n");
    w.write(
        "sub.ts",
        "import { Base } from './base';\nimport { Runner } from './contracts';\nexport class Sub extends Base implements Runner {}\n",
    );
    w.delta(&["base.ts", "sub.ts"]);
    assert_cold_parity_and_local_facts(&w);
    w.write("base.ts", "export class Base { helper(): void {} }\n");
    w.delta(&["base.ts"]);
    assert_cold_parity_and_local_facts(&w);

    // (g) Plain base class (no bases of its own), caller-only edit
    w.write("plain.ts", "export class R { run(): void {} }\n");
    w.write(
        "px.ts",
        "import { R } from './plain';\nexport class X extends R { run(): void {} }\n",
    );
    w.write(
        "pc.ts",
        "import { R } from './plain';\nexport function inv(r: R): void { r.run(); }\n",
    );
    w.delta(&["plain.ts", "px.ts", "pc.ts"]);
    w.write(
        "pc.ts",
        "import { R } from './plain';\nexport function inv(r: R): void { r.run(); /* edited */ }\n",
    );
    w.delta(&["pc.ts"]);
    assert_cold_parity_and_local_facts(&w);

    // (h) Aliased inherited base add-implementor
    w.write("mix.ts", "export class M { run(): void {} }\n");
    w.delta(&["mix.ts"]);
    w.write("aliased.ts", "import { Runner as RR } from './contracts';\nimport { M as MM } from './mix';\nexport class Aliased extends MM implements RR {}\n");
    w.delta(&["aliased.ts"]);
    assert_cold_parity_and_local_facts(&w);
}
