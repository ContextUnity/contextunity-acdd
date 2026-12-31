use crate::common::Workspace;
use acdd_code::pipeline;
use acdd_code::spectrum::map::{export_architecture_map, ArchitectureMapDto, ExportFormat};
use std::process::Command;

#[test]
fn xml_escape_and_cli_export_are_deterministic_and_well_formed() {
    let ws = Workspace::new();
    let db = ws.root().join("code-map.sqlite");
    pipeline::build(ws.root(), &db, None).unwrap();
    let bin = env!("CARGO_BIN_EXE_acdd-code");
    let run = |args: &[&str]| {
        Command::new(bin)
            .args([
                "-C",
                ws.root().to_str().unwrap(),
                "--db",
                db.to_str().unwrap(),
            ])
            .args(args)
            .output()
            .unwrap()
    };
    let empty_json = run(&["query", "export", "--format", "json"]);
    assert!(
        empty_json.status.success(),
        "{}",
        String::from_utf8_lossy(&empty_json.stderr)
    );
    let parsed_empty: ArchitectureMapDto = serde_json::from_slice(&empty_json.stdout).unwrap();
    assert_eq!(parsed_empty.node_count, 0);
    assert!(parsed_empty.sccs.is_empty());

    ws.write(
        "src/lib.rs",
        "pub fn alpha() { beta(); }\npub fn beta() { alpha(); }\npub fn solo() {}\n",
    );
    ws.write("src/dup.rs", "pub fn solo() {}\n");
    ws.write("src/a&b<c>.py", "def f():\n    return 1\n");
    pipeline::build(ws.root(), &db, None).unwrap();

    let ok_stdout = |fmt: &str| {
        let out = run(&["query", "export", "--format", fmt]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let (j1, j2) = (ok_stdout("json"), ok_stdout("json"));
    assert_eq!(j1, j2, "JSON export must be byte-deterministic");
    let dto: ArchitectureMapDto = serde_json::from_str(&j1).unwrap();
    assert!(dto.node_count >= 4);
    let pr_sum: f64 = dto.nodes.iter().map(|n| n.pagerank).sum();
    assert!((pr_sum - 1.0).abs() < 1e-4, "pagerank sum={pr_sum}");
    assert!(dto.sccs.iter().any(|s| s.has_cycle && s.members.len() >= 2));

    let (x1, x2) = (ok_stdout("graphml"), ok_stdout("graphml"));
    assert_eq!(x1, x2, "GraphML export must be byte-deterministic");
    assert!(x1.contains("&amp;") && x1.contains("&lt;") && x1.contains("&gt;"));
    assert!(export_architecture_map(&dto, ExportFormat::GraphMl)
        .unwrap()
        .starts_with("<?xml"));

    let bad_seed = run(&["query", "export", "--seed", "no_such_sym"]);
    assert!(!bad_seed.status.success());
    assert!(bad_seed.stdout.is_empty(), "stdout must be empty on error");
    let bad_stderr = String::from_utf8_lossy(&bad_seed.stderr);
    assert_eq!(
        bad_stderr.matches("NODE_NOT_FOUND").count(),
        1,
        "{bad_stderr}"
    );

    let blank_scope = run(&["query", "export", "--scope", "   "]);
    assert!(!blank_scope.status.success());
    assert!(
        blank_scope.stdout.is_empty(),
        "stdout must be empty on blank scope"
    );
    assert!(String::from_utf8_lossy(&blank_scope.stderr).contains("EMPTY_SCOPE"));

    let reader = acdd_code::reader::codemap::CodeMapReader::open(&db, ws.root()).unwrap();
    let err = reader
        .export_architecture_map(
            ExportFormat::Json,
            &acdd_code::spectrum::map::MapOptions {
                scope: None,
                seed: Some("no_such_sym"),
                max_depth: 1,
            },
        )
        .unwrap_err();
    assert!(matches!(
        err,
        acdd_code::store::IndexError::Storage(inner)
            if matches!(
                inner.downcast_ref::<acdd_code::store::reader::SelectorError>(),
                Some(acdd_code::store::reader::SelectorError::NotFound { selector, .. })
                    if selector == "no_such_sym"
            )
    ));

    let ambig_err = reader
        .export_architecture_map(
            ExportFormat::Json,
            &acdd_code::spectrum::map::MapOptions {
                scope: None,
                seed: Some("solo"),
                max_depth: 1,
            },
        )
        .unwrap_err();
    assert!(matches!(
        ambig_err,
        acdd_code::store::IndexError::Storage(inner)
            if matches!(
                inner.downcast_ref::<acdd_code::store::reader::SelectorError>(),
                Some(acdd_code::store::reader::SelectorError::Ambiguous { selector, candidates })
                    if selector == "solo" && candidates.len() >= 2
            )
    ));

    let seeded_json = reader
        .export_architecture_map(
            ExportFormat::Json,
            &acdd_code::spectrum::map::MapOptions {
                scope: None,
                seed: Some("alpha"),
                max_depth: 1,
            },
        )
        .unwrap();
    let seeded_dto: ArchitectureMapDto = serde_json::from_str(&seeded_json).unwrap();
    let br = seeded_dto.blast_radius.as_ref().expect("blast_radius");
    assert_eq!(br.max_depth, 1);
    assert!(!br.impacted.is_empty());
    assert!(seeded_dto
        .nodes
        .iter()
        .any(|n| br.impacted.binary_search(&n.index).is_err()));
    let seeded_xml = export_architecture_map(&seeded_dto, ExportFormat::GraphMl).unwrap();
    assert!(
        seeded_xml.contains("<data key=\"blast_max_depth\">1</data>"),
        "{seeded_xml}"
    );
    for n in &seeded_dto.nodes {
        let expected = br.impacted.binary_search(&n.index).is_ok();
        let prefix = format!("<node id=\"n{}\">", n.index);
        let line = seeded_xml
            .lines()
            .find(|l| l.starts_with(&prefix))
            .expect("node line");
        assert!(
            line.contains(&format!("<data key=\"blast_impacted\">{expected}</data>")),
            "node {} mismatch: {line}",
            n.index
        );
    }
}

#[path = "provider_graph_analyze_parity.rs"]
mod provider_graph_analyze_parity;
