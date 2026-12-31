use crate::common::Workspace;
use acdd_code::pipeline;
use acdd_code::reader::codemap::CodeMapReader;
use acdd_code::spectrum::analyze::{score_suggest, AnalyzeRequest};
use acdd_code::spectrum::map::{ExportFormat, MapOptions};
use acdd_code::spectrum::traversal::{
    GraphQueryOptions, ImpactDirection, TraversalMode, TraversalOptions,
};
use acdd_code::store::reader::{ExplainDirection, ExplainOptions, OverviewOptions};
use acdd_code::store::symbols::{InspectOptions, SymbolExplainOptions};
use acdd_core::contracts::facts::AnalyzeMode;
use acdd_core::ports::code_client::graph::SqlCellView;
use acdd_core::ports::code_client::nav::ExplainRelationView;
use acdd_core::ports::code_client::score::RuleProposalView;
use acdd_core::ports::code_client::{
    AnalyzePayload, CodeExplainDirection, CodeExportFormat, CodeGraphOp, CodeImpactDirection,
    CodeRequest, CodeResponse, FullOverviewView, GraphQueryPayload, ImpactResultView,
    SelectorFailureView,
};
use acdd_core::response::{CoverageOptions, QueryOptions, ResponsePolicy, SourceOptions};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn call_stdio_serve(root: &Path, db: &Path, reqs: &[CodeRequest]) -> Vec<CodeResponse> {
    let bin = env!("CARGO_BIN_EXE_acdd-code");
    let mut child = Command::new(bin)
        .args([
            "-C",
            root.to_str().unwrap(),
            "--db",
            db.to_str().unwrap(),
            "stdio-serve",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn stdio-serve");
    {
        let stdin = child.stdin.as_mut().unwrap();
        for req in reqs {
            writeln!(stdin, "{}", serde_json::to_string(req).unwrap()).unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("bad resp {l}: {e}")))
        .collect()
}

fn call_oneshot(root: &Path, db: &Path, raw: &str) -> CodeResponse {
    let bin = env!("CARGO_BIN_EXE_acdd-code");
    let mut child = Command::new(bin)
        .args([
            "-C",
            root.to_str().unwrap(),
            "--db",
            db.to_str().unwrap(),
            "stdio-oneshot",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn stdio-oneshot");
    writeln!(child.stdin.as_mut().unwrap(), "{raw}").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("typed response")
}

/// Sends every request through both persistent `stdio-serve` and `stdio-oneshot` and asserts exact parity.
fn call_both_transports(root: &Path, db: &Path, reqs: &[CodeRequest]) -> Vec<CodeResponse> {
    let served = call_stdio_serve(root, db, reqs);
    assert_eq!(
        served.len(),
        reqs.len(),
        "stdio-serve response count mismatch"
    );
    for (idx, (req, s_resp)) in reqs.iter().zip(served.iter()).enumerate() {
        let o_resp = call_oneshot(root, db, &serde_json::to_string(req).unwrap());
        assert_eq!(
            &o_resp, s_resp,
            "stdio-oneshot vs stdio-serve mismatch at idx={idx}"
        );
    }
    served
}

fn git(root: &Path, args: &[&str]) {
    let st = Command::new("git")
        .current_dir(root)
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .status()
        .unwrap();
    assert!(st.success(), "git {args:?} failed");
}

fn assert_exact_parity(
    label: &str,
    rpc_val: &impl serde::Serialize,
    canon: &impl serde::Serialize,
) {
    let actual = serde_json::to_value(rpc_val).unwrap();
    let expected = serde_json::to_value(canon).unwrap();
    assert_eq!(actual, expected, "canonical JSON mismatch for {label}");
}

fn setup_fixture(ws: &Workspace) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let root = ws.root();
    git(root, &["init"]);
    git(root, &["config", "user.email", "t@example.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    ws.write(
        "src/lib.rs",
        "pub trait Greet { fn hi(&self); }\npub struct Bot;\nimpl Greet for Bot { fn hi(&self) {} }\npub fn dyn_call(g: &dyn Greet) { g.hi(); }\n/// Greets alpha.\npub fn alpha() { beta(); }\npub fn beta() { alpha(); }\npub fn solo() { let a=1; let b=2; let c=3; let d=4; let _=a+b+c+d; }\npub fn caller() { alpha(); }\npub fn safe_unused() {}\nfn phantom_leaf() {}\nfn phantom_entry() { phantom_leaf(); }\n#[test]\nfn test_alpha_and_phantom() { alpha(); phantom_entry(); }\n",
    );
    ws.write(
        "src/dup.rs",
        "pub fn solo() { let a=1; let b=2; let c=3; let d=4; let _=a+b+c+d; }\n",
    );
    ws.write("src/old_name.rs", "pub fn moved_fn() {}\n");
    ws.write("src/comment_only.rs", "// initial\npub fn c_fn() {}\n");
    ws.write("src/copy_a.txt", "identical file contents\n");
    ws.write("src/copy_b.txt", "identical file contents\n");
    ws.write("src/a&b<c>.py", "def helper():\n    return 1\n");
    ws.write("src/broken.py", "def bad(:\n    return {{{ \n");
    ws.write(
        "src/ext.py",
        "import json\ndef use_ext():\n    return missing_py_call()\n",
    );
    ws.write(
        "docs/spec.md",
        "# Spec\n\n- INV-TEST: Preserve [`alpha`](../src/lib.rs#L6).\n- Stale: [`alpha`](../src/lib.rs#L1).\n- Dead: [`ghost_symbol`](../src/lib.rs#L1).\n- Broken: [missing](nope.md#nope).\n",
    );
    // Oversized file recorded in skipped_files.largest
    std::fs::write(
        root.join("src/huge.rs"),
        format!("// {}\n", "x".repeat(5 * 1024 * 1024 + 64)),
    )
    .unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    ws.write("src/extra.rs", "pub fn extra_fn() { crate::alpha(); }\n");
    git(root, &["add", "src/extra.rs"]);
    git(root, &["commit", "-m", "second"]);

    // Linked Git worktree inside the test Workspace tempdir (auto-cleaned on drop)
    let linked_wt = root.join(".worktrees/linked");
    git(
        root,
        &[
            "worktree",
            "add",
            "-b",
            "linked-branch",
            linked_wt.to_str().unwrap(),
            "HEAD",
        ],
    );
    std::fs::write(
        linked_wt.join("src/lib.rs"),
        "pub trait Greet { fn hi(&self); }\npub struct Bot;\nimpl Greet for Bot { fn hi(&self) {} }\npub fn dyn_call(g: &dyn Greet) { g.hi(); }\n/// Greets alpha modified.\npub fn alpha() { beta(); }\npub fn beta() { alpha(); }\npub fn solo() { let a=1; let b=2; let c=3; let d=4; let _=a+b+c+d; }\npub fn caller() { alpha(); }\npub fn safe_unused() {}\nfn phantom_leaf() {}\nfn phantom_entry() { phantom_leaf(); }\n#[test]\nfn test_alpha_and_phantom() { alpha(); phantom_entry(); }\n",
    )
    .unwrap();

    // Uncommitted rename + comment hunk + real body edit to tested/governed alpha() + extra.rs
    git(root, &["mv", "src/old_name.rs", "src/renamed.rs"]);
    ws.write(
        "src/comment_only.rs",
        "// updated comment\n// another\npub fn c_fn() {}\n",
    );
    ws.write(
        "src/lib.rs",
        "pub trait Greet { fn hi(&self); }\npub struct Bot;\nimpl Greet for Bot { fn hi(&self) {} }\npub fn dyn_call(g: &dyn Greet) { g.hi(); }\n/// Greets alpha (edited).\npub fn alpha() { beta(); let _edited = 1; }\npub fn beta() { alpha(); }\npub fn solo() { let a=1; let b=2; let c=3; let d=4; let _=a+b+c+d; }\npub fn caller() { alpha(); }\npub fn safe_unused() {}\nfn phantom_leaf() {}\nfn phantom_entry() { phantom_leaf(); }\n#[test]\nfn test_alpha_and_phantom() { alpha(); phantom_entry(); }\n",
    );
    ws.write(
        "src/extra.rs",
        "pub fn extra_fn() { crate::alpha(); }\npub fn added_fn() { crate::alpha(); }\n",
    );
    let db = root.join(".acdd/code-map.sqlite");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    pipeline::build(root, &db, None).unwrap();

    // Build real linked-worktree overlay modifying alpha()'s body (writes under primary/.acdd/overlays/)
    let linked_db = linked_wt.join(".acdd/code-map.sqlite");
    acdd_code::pipeline::CodeMapStore::new(&linked_wt, &linked_db)
        .delta(&[std::path::PathBuf::from("src/lib.rs")], None)
        .unwrap();
    (root.to_path_buf(), db, linked_wt)
}

fn check_graph_ops(root: &Path, db: &Path, reader: &CodeMapReader, page: &QueryOptions, gen: &str) {
    let sql = "SELECT 1 AS i, '1' AS s, NULL AS n, 'null' AS ns, 1.5 AS f";
    let sql_resps = call_both_transports(
        root,
        db,
        &[CodeRequest::GraphQuery {
            query_op: CodeGraphOp::Sql,
            selector: Some(sql.to_owned()),
            path: None,
            depth: None,
            limit: Some(20),
            offset: Some(0),
            generation: Some(gen.to_owned()),
            direction: None,
            include_coverage: false,
        }],
    );
    match &sql_resps[0] {
        CodeResponse::GraphQuery(GraphQueryPayload::Sql(v)) => {
            let canon = reader
                .query_with_path_options(
                    "sql",
                    Some(sql),
                    None,
                    &GraphQueryOptions {
                        depth: 2,
                        direction: ImpactDirection::Inbound,
                        coverage: CoverageOptions::default(),
                        page,
                        lint: None,
                    },
                )
                .unwrap();
            assert_exact_parity("graph sql", &GraphQueryPayload::Sql(v.clone()), &canon);
            let row = &v.rows.items[0];
            assert_eq!(row["i"], SqlCellView::Int(1));
            assert_eq!(row["s"], SqlCellView::Text("1".to_owned()));
            assert_eq!(row["n"], SqlCellView::Null);
            assert_eq!(row["ns"], SqlCellView::Text("null".to_owned()));
            assert_eq!(row["f"], SqlCellView::Float(1.5));
        }
        other => panic!("expected Sql payload, got {other:?}"),
    }
    let bad_reqs: Vec<CodeRequest> = ["DELETE FROM files", "SELECT 1; SELECT 2", "   "]
        .into_iter()
        .map(|bad_sql| CodeRequest::GraphQuery {
            query_op: CodeGraphOp::Sql,
            selector: Some(bad_sql.to_owned()),
            path: None,
            depth: None,
            limit: None,
            offset: None,
            generation: None,
            direction: None,
            include_coverage: false,
        })
        .collect();
    for resp in call_both_transports(root, db, &bad_reqs) {
        assert!(
            matches!(&resp, CodeResponse::Error { code, .. } if code == "ACDD_WORKFLOW_SCHEMA_INVALID"),
            "expected ACDD_WORKFLOW_SCHEMA_INVALID, got {resp:?}"
        );
    }

    let cases: Vec<(CodeGraphOp, Option<&str>, Option<&str>, &str)> = vec![
        (CodeGraphOp::Untested, None, None, "untested"),
        (CodeGraphOp::Implementations, Some("Greet"), None, "impls"),
        (CodeGraphOp::Slice, Some("src"), None, "slice_dir"),
        (CodeGraphOp::Slice, Some("alpha"), None, "slice_sym"),
        (CodeGraphOp::Unwired, None, None, "unwired"),
        (CodeGraphOp::Duplicates, Some("symbol"), None, "dup_sym"),
        (CodeGraphOp::Duplicates, Some("file"), None, "dup_file"),
        (CodeGraphOp::DeadTails, None, None, "dead_tails"),
        (CodeGraphOp::Tests, Some("alpha"), None, "tests"),
        (CodeGraphOp::ProveRemoval, Some("alpha"), None, "rm_blocked"),
        (
            CodeGraphOp::ProveRemoval,
            Some("safe_unused"),
            None,
            "rm_safe",
        ),
        (CodeGraphOp::Syntax, None, None, "syntax"),
    ];
    let reqs: Vec<CodeRequest> = cases
        .iter()
        .map(|(op, sel, path, _)| CodeRequest::GraphQuery {
            query_op: *op,
            selector: sel.map(str::to_owned),
            path: path.map(str::to_owned),
            depth: None,
            limit: Some(20),
            offset: Some(0),
            generation: Some(gen.to_owned()),
            direction: None,
            include_coverage: false,
        })
        .collect();
    let resps = call_both_transports(root, db, &reqs);
    for ((op, sel, path, label), resp) in cases.iter().zip(resps.iter()) {
        let canon = if *op == CodeGraphOp::Syntax {
            GraphQueryPayload::Syntax(
                reader
                    .syntax_paged(path.or(*sel).unwrap_or(""), page)
                    .unwrap(),
            )
        } else {
            reader
                .query_with_path_options(
                    op.as_str(),
                    *sel,
                    *path,
                    &GraphQueryOptions {
                        depth: 2,
                        direction: ImpactDirection::Inbound,
                        coverage: CoverageOptions::default(),
                        page,
                        lint: None,
                    },
                )
                .unwrap()
        };
        match resp {
            CodeResponse::GraphQuery(payload) => {
                assert_exact_parity(label, payload, &canon);
                match payload {
                    GraphQueryPayload::ProveRemoval(v) => {
                        if *label == "rm_blocked" {
                            assert!(!v.safe_to_remove);
                        } else {
                            assert!(v.safe_to_remove);
                        }
                    }
                    GraphQueryPayload::Syntax(v) => {
                        assert!(v.diagnostics.total >= 1);
                    }
                    GraphQueryPayload::Sql(_) => panic!("unexpected sql"),
                    _ => {}
                }
            }
            other => panic!("unexpected resp for {label}: {other:?}"),
        }
    }
}

fn check_nav_and_overview(
    root: &Path,
    db: &Path,
    reader: &CodeMapReader,
    page: &QueryOptions,
    gen: &str,
) {
    let source = SourceOptions::resolve(&ResponsePolicy::default(), None, None, None, 0).unwrap();
    let reqs = vec![
        CodeRequest::Inspect {
            selector: "alpha".into(),
            path: None,
            limit: Some(20),
            offset: Some(0),
            generation: Some(gen.into()),
            show_source: None,
            leading_lines: None,
            max_body_lines: None,
            source_offset: None,
            detail: None,
            show_doc: None,
            include_coverage: false,
        },
        CodeRequest::Inspect {
            selector: "Bot::hi".into(),
            path: Some("src/lib.rs".into()),
            limit: Some(20),
            offset: Some(0),
            generation: Some(gen.into()),
            show_source: None,
            leading_lines: None,
            max_body_lines: None,
            source_offset: None,
            detail: None,
            show_doc: None,
            include_coverage: false,
        },
        CodeRequest::Inspect {
            selector: "solo".into(),
            path: None,
            limit: Some(20),
            offset: Some(0),
            generation: None,
            show_source: None,
            leading_lines: None,
            max_body_lines: None,
            source_offset: None,
            detail: None,
            show_doc: None,
            include_coverage: false,
        },
        CodeRequest::Explain {
            selector: "alpha".into(),
            path: None,
            direction: CodeExplainDirection::Both,
            limit: Some(20),
            offset: Some(0),
            generation: Some(gen.into()),
            show_source: None,
            leading_lines: None,
            max_body_lines: None,
            source_offset: None,
            detail: None,
            show_doc: None,
            include_coverage: false,
        },
        CodeRequest::Explain {
            selector: "alpha".into(),
            path: None,
            direction: CodeExplainDirection::Incoming,
            limit: Some(20),
            offset: Some(0),
            generation: Some(gen.into()),
            show_source: None,
            leading_lines: None,
            max_body_lines: None,
            source_offset: None,
            detail: None,
            show_doc: None,
            include_coverage: false,
        },
        CodeRequest::Explain {
            selector: "alpha".into(),
            path: None,
            direction: CodeExplainDirection::Outgoing,
            limit: Some(20),
            offset: Some(0),
            generation: Some(gen.into()),
            show_source: None,
            leading_lines: None,
            max_body_lines: None,
            source_offset: None,
            detail: None,
            show_doc: None,
            include_coverage: false,
        },
        CodeRequest::Impact {
            selector: Some("alpha".into()),
            changes: None,
            path: None,
            direction: CodeImpactDirection::Inbound,
            depth: Some(2),
            limit: Some(20),
            offset: Some(0),
            generation: Some(gen.into()),
        },
        CodeRequest::Impact {
            selector: Some("alpha".into()),
            changes: None,
            path: None,
            direction: CodeImpactDirection::Outbound,
            depth: Some(2),
            limit: Some(20),
            offset: Some(0),
            generation: Some(gen.into()),
        },
        CodeRequest::Impact {
            selector: None,
            changes: Some("head".into()),
            path: None,
            direction: CodeImpactDirection::Inbound,
            depth: Some(2),
            limit: Some(20),
            offset: Some(0),
            generation: None,
        },
        CodeRequest::ExportMap {
            format: CodeExportFormat::Json,
            scope: None,
            seed: None,
            max_depth: 4,
        },
        CodeRequest::ExportMap {
            format: CodeExportFormat::GraphMl,
            scope: None,
            seed: None,
            max_depth: 4,
        },
        CodeRequest::ExportMap {
            format: CodeExportFormat::Json,
            scope: None,
            seed: Some("no_such_sym".into()),
            max_depth: 4,
        },
        CodeRequest::ExportMap {
            format: CodeExportFormat::Json,
            scope: None,
            seed: Some("solo".into()),
            max_depth: 4,
        },
        CodeRequest::ExportMap {
            format: CodeExportFormat::Json,
            scope: Some("   ".into()),
            seed: None,
            max_depth: 4,
        },
        CodeRequest::FullOverview {
            path: None,
            aspects: Vec::new(),
            limit: Some(20),
            offset: Some(0),
            generation: None,
        },
        CodeRequest::FullOverview {
            path: None,
            aspects: vec!["topology".into(), "entrypoints".into(), "languages".into()],
            limit: Some(20),
            offset: Some(0),
            generation: None,
        },
        CodeRequest::FullOverview {
            path: Some("src/lib.rs".into()),
            aspects: Vec::new(),
            limit: Some(20),
            offset: Some(0),
            generation: None,
        },
    ];
    let resps = call_both_transports(root, db, &reqs);
    let canon_inspect = reader
        .inspect_with_path_options(
            root,
            "alpha",
            None,
            &InspectOptions {
                show_doc: true,
                source: &source,
                coverage: CoverageOptions::default(),
                page,
            },
        )
        .unwrap();
    match &resps[0] {
        CodeResponse::Inspect(v) => {
            assert_exact_parity("inspect alpha", v, &canon_inspect);
            let summary = v.summary.as_ref().expect("inspect alpha summary");
            assert!(summary.calls.inbound.count >= 1 && summary.calls.outbound.count >= 1);
            assert!(summary
                .docstring
                .as_deref()
                .is_some_and(|d| d.contains("Greets alpha")));
        }
        other => panic!("expected Inspect alpha, got {other:?}"),
    }
    let canon_method = reader
        .inspect_with_path_options(
            root,
            "Bot::hi",
            Some("src/lib.rs"),
            &InspectOptions {
                show_doc: true,
                source: &source,
                coverage: CoverageOptions::default(),
                page,
            },
        )
        .unwrap();
    match &resps[1] {
        CodeResponse::Inspect(v) => {
            assert_exact_parity("inspect method", v, &canon_method);
            let summary = v.summary.as_ref().expect("inspect method summary");
            assert!(summary.method.is_some());
        }
        other => panic!("expected Inspect method, got {other:?}"),
    }
    assert!(
        matches!(&resps[2], CodeResponse::SelectorError(SelectorFailureView::Ambiguous { candidates, .. }) if candidates.len() >= 2)
    );

    for (idx, dir, label) in [
        (3, ExplainDirection::Both, "explain both"),
        (4, ExplainDirection::Incoming, "explain incoming"),
        (5, ExplainDirection::Outgoing, "explain outgoing"),
    ] {
        let canon = reader
            .explain_with_path_options(
                root,
                "alpha",
                None,
                &SymbolExplainOptions {
                    explain: ExplainOptions {
                        direction: dir,
                        show_doc: false,
                        page,
                    },
                    source: &source,
                    coverage: CoverageOptions::default(),
                },
            )
            .unwrap();
        match &resps[idx] {
            CodeResponse::Explain(v) => {
                assert_exact_parity(label, v, &canon);
                if dir == ExplainDirection::Incoming {
                    assert!(matches!(v.outgoing, ExplainRelationView::Omitted(_)));
                } else if dir == ExplainDirection::Outgoing {
                    assert!(matches!(v.incoming, ExplainRelationView::Omitted(_)));
                }
            }
            other => panic!("expected Explain ({label}), got {other:?}"),
        }
    }
    for (idx, dir, label) in [
        (6, ImpactDirection::Inbound, "impact inbound"),
        (7, ImpactDirection::Outbound, "impact outbound"),
    ] {
        let canon = reader
            .impact_with_path_options(
                root,
                Some("alpha"),
                None,
                None,
                &TraversalOptions {
                    depth: 2,
                    direction: dir,
                    mode: TraversalMode::Calls,
                    edge_types: None,
                    page,
                },
            )
            .unwrap();
        match &resps[idx] {
            CodeResponse::Impact(ImpactResultView::Symbol(v)) => {
                assert_exact_parity(
                    label,
                    &acdd_core::ports::code_client::ImpactResultView::Symbol(v.clone()),
                    &canon,
                );
                assert!(!v.nodes.items.is_empty());
            }
            other => panic!("expected Impact::Symbol ({label}), got {other:?}"),
        }
    }
    let canon_im_git = reader
        .impact_with_path_options(
            root,
            None,
            Some("head"),
            None,
            &TraversalOptions {
                depth: 2,
                direction: ImpactDirection::Inbound,
                mode: TraversalMode::Calls,
                edge_types: None,
                page,
            },
        )
        .unwrap();
    match &resps[8] {
        CodeResponse::Impact(ImpactResultView::GitChanges(v)) => {
            assert_exact_parity(
                "impact git",
                &acdd_core::ports::code_client::ImpactResultView::GitChanges(v.clone()),
                &canon_im_git,
            );
            assert!(v
                .changes
                .files
                .iter()
                .any(|f| f.old_path.as_deref() == Some("src/old_name.rs")));
        }
        other => panic!("expected Impact::GitChanges, got {other:?}"),
    }
    assert!(
        matches!(&resps[9], CodeResponse::ExportMap(e) if e.output == reader.export_architecture_map(ExportFormat::Json, &MapOptions::default()).unwrap())
    );
    assert!(
        matches!(&resps[10], CodeResponse::ExportMap(e) if e.output == reader.export_architecture_map(ExportFormat::GraphMl, &MapOptions::default()).unwrap())
    );
    assert!(matches!(
        &resps[11],
        CodeResponse::SelectorError(SelectorFailureView::NotFound { .. })
    ));
    assert!(
        matches!(&resps[12], CodeResponse::SelectorError(SelectorFailureView::Ambiguous { candidates, .. }) if candidates.len() >= 2)
    );
    assert!(matches!(
        &resps[13],
        CodeResponse::SelectorError(SelectorFailureView::InvalidSyntax { .. })
            | CodeResponse::Error { .. }
    ));

    let canon_ov = reader
        .overview_with_options(&OverviewOptions {
            aspects: None,
            lint: None,
            page,
        })
        .unwrap();
    match &resps[14] {
        CodeResponse::FullOverview(FullOverviewView::Workspace(v)) => {
            let mut canonical_view = v.clone();
            canonical_view.discovery = None;
            canonical_view.active_rules = None;
            canonical_view.workspace_root = None;
            assert_exact_parity("overview default", &canonical_view, &canon_ov);
            assert!(
                v.skipped_files
                    .as_ref()
                    .is_some_and(|s| !s.largest.is_empty()),
                "expected non-empty skipped_files.largest: {:?}",
                v.skipped_files
            );
        }
        other => panic!("expected Workspace overview, got {other:?}"),
    }
    let subset = vec![
        "topology".to_owned(),
        "entrypoints".to_owned(),
        "languages".to_owned(),
    ];
    let canon_sub = reader
        .overview_with_options(&OverviewOptions {
            aspects: Some(&subset),
            lint: None,
            page,
        })
        .unwrap();
    match &resps[15] {
        CodeResponse::FullOverview(FullOverviewView::Workspace(v)) => {
            let mut canonical_view = v.clone();
            canonical_view.discovery = None;
            canonical_view.active_rules = None;
            canonical_view.workspace_root = None;
            assert_exact_parity("overview subset", &canonical_view, &canon_sub);
            assert!(v.counts.is_none());
        }
        other => panic!("expected Workspace subset, got {other:?}"),
    }
    let canon_sc = reader.overview_for_path("src/lib.rs", page, None).unwrap();
    match &resps[16] {
        CodeResponse::FullOverview(FullOverviewView::Scoped(v)) => {
            assert_exact_parity("overview scoped", v, &canon_sc)
        }
        other => panic!("expected Scoped overview, got {other:?}"),
    }
}

fn check_analyze_and_score(
    root: &Path,
    db: &Path,
    reader: &CodeMapReader,
    page: &QueryOptions,
) -> String {
    let cases = [
        (AnalyzeMode::Hotspots, "", None, None),
        (AnalyzeMode::Boundary, "src/lib.rs", None, None),
        (AnalyzeMode::Entrypoints, "", None, None),
        (AnalyzeMode::Entrypoints, "alpha", None, None),
        (AnalyzeMode::FileDomains, "src/lib.rs", None, None),
        (AnalyzeMode::Cochange, "", None, None),
        (AnalyzeMode::Summary, "", None, Some(false)),
        (AnalyzeMode::Summary, "", None, Some(true)),
        (AnalyzeMode::Summary, "src/ext.py", None, Some(false)),
        (AnalyzeMode::Summary, "docs/spec.md", None, Some(false)),
        (AnalyzeMode::DiffImpact, "", None, None),
        (AnalyzeMode::WorktreeDiff, "", None, None),
        (AnalyzeMode::Score, "", None, None),
        (AnalyzeMode::Path, "alpha", Some("beta"), None),
        (AnalyzeMode::Path, "safe_unused", Some("alpha"), None),
    ];
    let reqs: Vec<CodeRequest> = cases
        .iter()
        .map(|(mode, target, to, cyc)| CodeRequest::AnalyzeDetail {
            mode: *mode,
            target: (*target).to_owned(),
            to: to.map(str::to_owned),
            include_cycles: *cyc,
            base: None,
            limit: Some(20),
            offset: Some(0),
            generation: None,
            detail: None,
        })
        .collect();
    let resps = call_both_transports(root, db, &reqs);
    let lint_cfg = acdd_code::lint_contract::load_architecture(
        root,
        &acdd_core::config::Adapter::default().lint_dirs,
    )
    .expect("embedded architecture lint config");
    let mut wt_gen = String::new();
    for ((mode, target, to, cyc), resp) in cases.iter().zip(resps.iter()) {
        let canon = reader
            .analyze_with_mode(&AnalyzeRequest {
                mode: *mode,
                target,
                to: *to,
                include_cycles: *cyc,
                page,
                root: Some(root),
                base: None,
                policy: None,
                lint: (*mode == AnalyzeMode::Score).then_some(&lint_cfg),
            })
            .unwrap();
        match resp {
            CodeResponse::AnalyzeDetail(r) => match &r.payload {
                AnalyzePayload::Hotspots(_) => {
                    assert_exact_parity("hotspots", &r.payload, &canon.payload)
                }
                AnalyzePayload::Boundary(_) => {
                    assert_exact_parity("boundary", &r.payload, &canon.payload)
                }
                AnalyzePayload::Entrypoints(_) => {
                    assert_exact_parity("entrypoints", &r.payload, &canon.payload)
                }
                AnalyzePayload::FileDomains(_) => {
                    assert_exact_parity("file_domains", &r.payload, &canon.payload)
                }
                AnalyzePayload::Cochange(_) => {
                    assert_exact_parity("cochange", &r.payload, &canon.payload)
                }
                AnalyzePayload::Summary(v) => {
                    assert_exact_parity("summary", &r.payload, &canon.payload);
                    if *target == "docs/spec.md" {
                        let diags = v.doc_diagnostics.as_ref().expect("doc_diagnostics");
                        assert!(diags.total >= 3, "expected >=3 doc_diagnostics: {diags:?}");
                        let has_broken = diags.items.iter().any(|d| {
                            matches!(d, acdd_core::ports::code_client::analyze::SummaryDocDiagnosticView::BrokenDocLink { .. })
                        });
                        let has_dead = diags.items.iter().any(|d| {
                            matches!(d, acdd_core::ports::code_client::analyze::SummaryDocDiagnosticView::DeadDocSymbol { .. })
                        });
                        let has_stale = diags.items.iter().any(|d| {
                            matches!(d, acdd_core::ports::code_client::analyze::SummaryDocDiagnosticView::StaleDocSections { .. })
                        });
                        assert!(
                            has_broken && has_dead && has_stale,
                            "expected all 3 doc diagnostic kinds (broken={has_broken}, dead={has_dead}, stale={has_stale}): {diags:?}"
                        );
                    }
                }
                AnalyzePayload::DiffImpact(v) => {
                    assert_exact_parity("diff_impact", &r.payload, &canon.payload);
                    assert!(v
                        .changes
                        .files
                        .iter()
                        .any(|f| f.old_path.as_deref() == Some("src/old_name.rs")));
                    assert!(
                        v.changed_symbols.items.iter().any(|s| s.name == "alpha"),
                        "expected alpha in changed_symbols: {:?}",
                        v.changed_symbols
                    );
                    assert!(
                        !v.tests.items.is_empty(),
                        "expected non-empty DiffImpact tests: {:?}",
                        v.tests
                    );
                    assert!(
                        !v.affected_docs.items.is_empty(),
                        "expected non-empty DiffImpact affected_docs: {:?}",
                        v.affected_docs
                    );
                }
                AnalyzePayload::WorktreeDiff(v) => {
                    assert_exact_parity("worktree_diff", &r.payload, &canon.payload);
                    assert!(
                        v.summary.overlays_scanned >= 1,
                        "expected overlays_scanned >= 1: {v:?}"
                    );
                    assert!(
                        !v.worktrees.is_empty(),
                        "expected linked worktree entry: {v:?}"
                    );
                    assert!(
                        !v.impacted_callers.is_empty(),
                        "expected non-empty WorktreeDiff impacted_callers: {v:?}"
                    );
                    assert!(!r.generation.is_empty());
                    wt_gen = r.generation.clone();
                }
                AnalyzePayload::Score(_) => {
                    assert_exact_parity("score", &r.payload, &canon.payload)
                }
                AnalyzePayload::Path(v) => {
                    assert_exact_parity("path", &r.payload, &canon.payload);
                    if *target == "safe_unused" {
                        assert!(!v.reachable && v.shortest_hops.is_none());
                    }
                }
            },
            other => panic!("unexpected analyze resp for {mode:?}: {other:?}"),
        }
    }
    let score_resp = call_both_transports(
        root,
        db,
        &[CodeRequest::Score {
            target: String::new(),
            include_suggestions: true,
            limit: Some(20),
        }],
    );
    let canon_card = reader
        .analyze_score(&AnalyzeRequest {
            mode: AnalyzeMode::Score,
            target: "",
            to: None,
            include_cycles: None,
            page,
            root: Some(root),
            base: None,
            policy: None,
            lint: None,
        })
        .unwrap();
    let canon_sugs = score_suggest::suggest_rules(&canon_card).unwrap();
    match &score_resp[0] {
        CodeResponse::Score(v) => {
            assert_exact_parity(
                "score rpc",
                &v.scorecard,
                &serde_json::to_value(&canon_card).unwrap(),
            );
            assert_exact_parity(
                "score suggestions",
                &v.suggestions,
                &serde_json::to_value(&canon_sugs).unwrap(),
            );
        }
        other => panic!("expected Score, got {other:?}"),
    }
    let rp: RuleProposalView =
        serde_json::from_str(r#"{"id":"R1","kind":"forbidden_dependency","include_tests":false}"#)
            .unwrap();
    assert!(!rp.include_tests);
    wt_gen
}

#[test]
fn w4c2_graph_navigation_export_overview_analyze_and_score_parity_matrix() {
    let ws = Workspace::new();
    let (root, db, linked_wt) = setup_fixture(&ws);
    let db_bytes_before = std::fs::read(&db).unwrap();
    let reader = CodeMapReader::open(&db, &root).unwrap();
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(20), 0, None, None).unwrap();
    let gen = reader.generation(&page).unwrap();

    check_graph_ops(&root, &db, &reader, &page, &gen);
    check_nav_and_overview(&root, &db, &reader, &page, &gen);
    let wt_gen = check_analyze_and_score(&root, &db, &reader, &page);

    // WorktreeDiff fencing before mutation
    let missing_gen = call_oneshot(
        &root,
        &db,
        &serde_json::to_string(&CodeRequest::AnalyzeDetail {
            mode: AnalyzeMode::WorktreeDiff,
            target: String::new(),
            to: None,
            include_cycles: None,
            base: None,
            limit: Some(10),
            offset: Some(1),
            generation: None,
            detail: None,
        })
        .unwrap(),
    );
    assert!(matches!(missing_gen, CodeResponse::Error { .. }));
    let valid_cont = call_oneshot(
        &root,
        &db,
        &serde_json::to_string(&CodeRequest::AnalyzeDetail {
            mode: AnalyzeMode::WorktreeDiff,
            target: String::new(),
            to: None,
            include_cycles: None,
            base: None,
            limit: Some(10),
            offset: Some(1),
            generation: Some(wt_gen.clone()),
            detail: None,
        })
        .unwrap(),
    );
    assert!(matches!(valid_cont, CodeResponse::AnalyzeDetail(_)));

    // deny_unknown_fields + stale generation check + read-only SQLite immutability
    let unknown = call_oneshot(
        &root,
        &db,
        r#"{"op":"full_overview","path":null,"aspects":[],"limit":null,"bogus":1}"#,
    );
    assert!(matches!(unknown, CodeResponse::Error { .. }));
    let stale = call_oneshot(
        &root,
        &db,
        &serde_json::to_string(&CodeRequest::Inspect {
            selector: "alpha".into(),
            path: None,
            limit: Some(5),
            offset: Some(0),
            generation: Some("stale-gen-0000".into()),
            show_source: None,
            leading_lines: None,
            max_body_lines: None,
            source_offset: None,
            detail: None,
            show_doc: None,
            include_coverage: false,
        })
        .unwrap(),
    );
    assert!(matches!(stale, CodeResponse::Error { .. }));
    assert_eq!(db_bytes_before, std::fs::read(&db).unwrap());

    // Post-mutation WorktreeDiff invalidation via uncommitted overlay refresh (no commit)
    std::fs::write(
        linked_wt.join("src/dup.rs"),
        "pub fn solo() { let a=1; let b=2; let c=3; let d=4; let _=a+b+c+d; }\npub fn linked_new() {}\n",
    )
    .unwrap();
    let linked_db = linked_wt.join(".acdd/code-map.sqlite");
    acdd_code::pipeline::CodeMapStore::new(&linked_wt, &linked_db)
        .delta(
            &[
                std::path::PathBuf::from("src/lib.rs"),
                std::path::PathBuf::from("src/dup.rs"),
            ],
            None,
        )
        .unwrap();
    let stale_wt = call_oneshot(
        &root,
        &db,
        &serde_json::to_string(&CodeRequest::AnalyzeDetail {
            mode: AnalyzeMode::WorktreeDiff,
            target: String::new(),
            to: None,
            include_cycles: None,
            base: None,
            limit: Some(10),
            offset: Some(1),
            generation: Some(wt_gen.clone()),
            detail: None,
        })
        .unwrap(),
    );
    assert!(
        matches!(stale_wt, CodeResponse::Error { .. }),
        "expected Error for stale_wt (old wt_gen={wt_gen}), got {stale_wt:?}"
    );
    let fresh_wt = call_oneshot(
        &root,
        &db,
        &serde_json::to_string(&CodeRequest::AnalyzeDetail {
            mode: AnalyzeMode::WorktreeDiff,
            target: String::new(),
            to: None,
            include_cycles: None,
            base: None,
            limit: Some(10),
            offset: Some(0),
            generation: None,
            detail: None,
        })
        .unwrap(),
    );
    match fresh_wt {
        CodeResponse::AnalyzeDetail(r) => assert_ne!(r.generation, wt_gen),
        other => panic!("expected fresh WorktreeDiff, got {other:?}"),
    }
}
