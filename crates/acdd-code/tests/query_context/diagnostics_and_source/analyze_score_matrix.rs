use super::*;
use acdd_code::spectrum::analyze::score::Scorecard;
use acdd_code::spectrum::analyze::{analyze_with_mode, AnalyzeMode, AnalyzeRequest};

fn score_ws(ws: &Workspace) -> Scorecard {
    let c = ws.open();
    serde_json::from_value(
        serde_json::to_value(
            analyze_with_mode(
                &c,
                &AnalyzeRequest {
                    mode: AnalyzeMode::Score,
                    target: "",
                    to: None,
                    include_cycles: None,
                    page: &options(20),
                    root: Some(ws.root()),
                    base: None,
                    policy: None,
                    lint: None,
                },
            )
            .unwrap()
            .payload,
        )
        .unwrap()["data"]
            .take(),
    )
    .unwrap()
}

fn assert_perf_unavailable_and_omitted(card: &acdd_code::spectrum::analyze::score::Scorecard) {
    use acdd_code::lint_contract::ScoreAxisId;
    use acdd_code::spectrum::analyze::score::model::AxisCoverage;
    let perf = card
        .axes
        .iter()
        .find(|a| a.id == ScoreAxisId::Performance)
        .unwrap();
    assert_eq!(
        (perf.coverage, perf.score, perf.density),
        (AxisCoverage::Unavailable, 0.0, 0.0)
    );
    assert!(perf
        .coverage_note
        .as_deref()
        .is_some_and(|n| n.contains("no Performance rules evaluated")));
    let (wsum, wtot) = card
        .axes
        .iter()
        .filter(|a| a.coverage != AxisCoverage::Unavailable)
        .fold((0.0, 0.0), |(s, w), a| {
            (s + a.score * a.weight, w + a.weight)
        });
    assert!(
        (wtot - 0.90).abs() < 1e-9,
        "expected Performance weight 0.10 omitted, got {wtot}"
    );
    assert_eq!(card.overall_score, ((wsum / wtot) * 100.0).round() / 100.0);
}

/// The built-in `perf.no_io_in_loop` evaluates the Performance axis: full coverage and no violations.
fn assert_perf_evaluated(card: &acdd_code::spectrum::analyze::score::Scorecard) {
    use acdd_code::lint_contract::ScoreAxisId;
    use acdd_code::spectrum::analyze::score::model::AxisCoverage;
    let perf = card
        .axes
        .iter()
        .find(|a| a.id == ScoreAxisId::Performance)
        .unwrap();
    assert_eq!(
        (perf.coverage, perf.score, perf.density),
        (AxisCoverage::Full, 100.0, 0.0)
    );
    assert_eq!(perf.coverage_note, None);
}

#[test]
fn analyze_score_contract_matrix() {
    use acdd_code::lint_contract::ScoreAxisId;
    use acdd_code::spectrum::analyze::score::model::{AxisCoverage, ScoreGrade, Scorecard};

    // 1. Empty workspace (indexed empty root, zero files/symbols/callables) -> non-NaN, zero hotspots.
    let empty_w = Workspace::new();
    empty_w.build();
    let empty_conn = empty_w.open();
    let run_score = |conn: &rusqlite::Connection, limit: usize, root: Option<&std::path::Path>| {
        serde_json::to_value(
            analyze_with_mode(
                conn,
                &AnalyzeRequest {
                    mode: AnalyzeMode::Score,
                    target: "",
                    to: None,
                    include_cycles: None,
                    page: &options(limit),
                    root,
                    base: None,
                    policy: None,
                    lint: None,
                },
            )
            .unwrap()
            .payload,
        )
        .unwrap()["data"]
            .take()
    };
    let empty_json = run_score(&empty_conn, 10, None);
    let empty: Scorecard = serde_json::from_value(empty_json).unwrap();
    assert_eq!(empty.mode, "score");
    assert!(!empty.overall_score.is_nan());
    assert_eq!(empty.axes.len(), ScoreAxisId::ALL.len());
    assert!(empty.hotspots.is_empty());
    assert_eq!(empty.denominators.prod_files, 0);
    assert_eq!(empty.denominators.test_callables, 0);
    assert_eq!(empty.coverage, AxisCoverage::Partial);
    assert_eq!(empty.overall_score, 100.0);
    assert_eq!(empty.ai_slop_index, 0.0);
    assert_eq!(empty.grade, ScoreGrade::A);
    assert_perf_evaluated(&empty);
    let mut dis_lint: acdd_code::lint_contract::ArchitectureConfig = serde_yaml::from_str("rules:\n  - { id: PERF-OFF, enabled: false, kind: ast_pattern, from: { paths: [\"src/**\"], languages: [\"rust\"] }, ast_pattern: \"x()\", message: \"off\" }\n").unwrap();
    dis_lint.settings = std::collections::BTreeMap::from([(
        acdd_code::lint_contract::BuiltinRuleId::PerfNoIoInLoop,
        acdd_code::lint_contract::RuleOverride {
            common: acdd_code::lint_contract::CommonSettings {
                enabled: Some(false),
                ..Default::default()
            },
            ..Default::default()
        },
    )])
    .into();
    let dis_card: Scorecard = serde_json::from_value(
        serde_json::to_value(
            analyze_with_mode(
                &empty_conn,
                &AnalyzeRequest {
                    mode: AnalyzeMode::Score,
                    target: "",
                    to: None,
                    include_cycles: None,
                    page: &options(10),
                    root: None,
                    base: None,
                    policy: None,
                    lint: Some(&dis_lint),
                },
            )
            .unwrap()
            .payload,
        )
        .unwrap()["data"]
            .take(),
    )
    .unwrap();
    assert_perf_unavailable_and_omitted(&dis_card);

    // 2. Populated workspace with real clone, dead tail, cycle, and test file.
    let w = Workspace::new();
    w.write(
        "src/lib.rs",
        "mod cyc_a;\nmod cyc_b;\npub fn entry(x: i32) -> i32 { cyc_a::a(x) + dup_one(x) + dup_two(x) }\n\
         fn dup_one(x: i32) -> i32 {\n\
             let a = x + 1;\n\
             let b = a * 2;\n\
             let c = b + 3;\n\
             let d = c * 4;\n\
             let e = d - 5;\n\
             e + 6\n\
         }\n\
         fn dup_two(x: i32) -> i32 {\n\
             let a = x + 1;\n\
             let b = a * 2;\n\
             let c = b + 3;\n\
             let d = c * 4;\n\
             let e = d - 5;\n\
             e + 6\n\
         }\n\
         fn never_called_dead(x: i32) -> i32 { x + 99 }\n",
    );
    w.write(
        "src/cyc_a.rs",
        "use crate::cyc_b::b;\npub fn a(x: i32) -> i32 { if x > 0 { b(x - 1) } else { 0 } }\n",
    );
    w.write(
        "src/cyc_b.rs",
        "use crate::cyc_a::a;\npub fn b(x: i32) -> i32 { if x > 0 { a(x - 1) } else { 1 } }\n",
    );
    w.write(
        "src/other.rs",
        "pub fn other_pub(x: i32) -> i32 { x }\n\
         fn other_dead(x: i32) -> i32 { x + 42 }\n",
    );
    w.write(
        "tests/app_test.rs",
        "#[test]\nfn checks_entry() { assert_eq!(1, 1); }\n",
    );
    w.build();
    let conn = w.open();

    let run_target = |target: &str, limit: usize, root: Option<&std::path::Path>| {
        let page = if limit == 0 {
            QueryOptions {
                limit: 0,
                ..options(1)
            }
        } else {
            options(limit)
        };
        analyze_with_mode(
            &conn,
            &AnalyzeRequest {
                mode: AnalyzeMode::Score,
                target,
                to: None,
                include_cycles: None,
                page: &page,
                root,
                base: None,
                policy: None,
                lint: None,
            },
        )
        .map(|view| serde_json::to_value(view.payload).unwrap()["data"].take())
    };

    let no_root: Scorecard = serde_json::from_value(run_target("", 10, None).unwrap()).unwrap();
    assert_eq!(no_root.coverage, AxisCoverage::Partial);
    assert!(no_root
        .partial_reasons
        .iter()
        .any(|r| r.contains("allow.yaml")));

    let first_json = run_target("", 10, Some(w.root())).unwrap();
    let second_json = run_target("", 10, Some(w.root())).unwrap();
    assert_eq!(first_json, second_json, "scorecard must be deterministic");
    let full: Scorecard = serde_json::from_value(first_json).unwrap();
    assert_eq!(full.axes.len(), 7);
    let weight_sum: f64 = full.axes.iter().map(|a| a.weight).sum();
    assert!(
        (weight_sum - 1.0).abs() < 1e-9,
        "axis weights must sum to 1.00, got {weight_sum}"
    );
    // Verify real rule classification through analyze_with_mode (PERF-, TEST-, ARCH-, docs., catch-all).
    let cls_ws = Workspace::new();
    cls_ws.write(
        "src/lib.rs",
        "fn t_perf() {}\nfn t_test() {}\nfn t_arch() {}\nfn t_custom() {}\n\
         pub fn run() { t_perf(); t_test(); t_arch(); t_custom(); }\n",
    );
    cls_ws.write(
        "docs/guide.md",
        "See [missing](./does_not_exist.md).\n\n```acdd-rule\nid: PERF-DOC-CLEAN\nseverity: warn\naxis: performance\nkind: ast_pattern\nfrom: { paths: [\"src/**\"], languages: [\"rust\"] }\nast_pattern: \"never_matches_anything()\"\nmessage: \"clean\"\n```\n",
    );
    cls_ws.build();
    let cls_conn = cls_ws.open();
    let doc_perf: Scorecard =
        serde_json::from_value(run_score(&cls_conn, 10, Some(cls_ws.root()))).unwrap();
    let doc_perf_axis = doc_perf
        .axes
        .iter()
        .find(|a| a.id == ScoreAxisId::Performance)
        .unwrap();
    assert_eq!(
        (doc_perf_axis.coverage, doc_perf_axis.score),
        (AxisCoverage::Full, 100.0)
    );
    let cls_lint: acdd_code::lint_contract::ArchitectureConfig = serde_yaml::from_str(
        r#"rules:
  - id: PERF-CHECK-RULE
    severity: warn
    axis: performance
    kind: ast_pattern
    from: { paths: ["src/**"], languages: ["rust"] }
    ast_pattern: "t_perf()"
    message: "perf"
  - id: TEST-CHECK-RULE
    severity: warn
    axis: test_signal_isolation
    kind: ast_pattern
    from: { paths: ["src/**"], languages: ["rust"] }
    ast_pattern: "t_test()"
    message: "test"
  - id: ARCH-CHECK-RULE
    severity: warn
    kind: ast_pattern
    from: { paths: ["src/**"], languages: ["rust"] }
    ast_pattern: "t_arch()"
    message: "arch"
  - id: CUSTOM-UNCATEGORIZED
    severity: warn
    axis: agent_integrity_error_hygiene
    kind: ast_pattern
    from: { paths: ["src/**"], languages: ["rust"] }
    ast_pattern: "t_custom()"
    message: "custom"
"#,
    )
    .unwrap();
    assert!(
        serde_yaml::from_str::<acdd_code::lint_contract::ArchitectureConfig>(
            "rules:\n  - id: PERF-BAD\n    axis: bogus\n    kind: forbid_cycles\n"
        )
        .is_err(),
        "an unknown axis is a schema error"
    );
    let cls_card: Scorecard = serde_json::from_value(
        serde_json::to_value(
            analyze_with_mode(
                &cls_conn,
                &AnalyzeRequest {
                    mode: AnalyzeMode::Score,
                    target: "",
                    to: None,
                    include_cycles: None,
                    page: &options(20),
                    root: Some(cls_ws.root()),
                    base: None,
                    policy: None,
                    lint: Some(&cls_lint),
                },
            )
            .unwrap()
            .payload,
        )
        .unwrap()["data"]
            .take(),
    )
    .unwrap();
    let cls_axis = |id: ScoreAxisId| cls_card.axes.iter().find(|a| a.id == id).unwrap();
    assert_eq!(
        cls_axis(ScoreAxisId::Performance).coverage,
        AxisCoverage::Full
    );
    assert!(
        cls_axis(ScoreAxisId::Performance)
            .signals
            .contains_key("PERF-CHECK-RULE"),
        "expected PERF-CHECK-RULE in Performance: {:?}",
        cls_axis(ScoreAxisId::Performance).signals
    );
    assert!(
        cls_axis(ScoreAxisId::TestSignalIsolation)
            .signals
            .contains_key("TEST-CHECK-RULE"),
        "expected TEST-CHECK-RULE in TestSignalIsolation: {:?}",
        cls_axis(ScoreAxisId::TestSignalIsolation).signals
    );
    assert!(
        cls_axis(ScoreAxisId::BoundaryDocAlignment)
            .signals
            .contains_key("ARCH-CHECK-RULE"),
        "expected ARCH-CHECK-RULE in BoundaryDocAlignment: {:?}",
        cls_axis(ScoreAxisId::BoundaryDocAlignment).signals
    );
    assert!(
        !cls_axis(ScoreAxisId::BoundaryDocAlignment)
            .signals
            .keys()
            .any(|k| k.starts_with("PERF-")
                || k.starts_with("TEST-")
                || k == "CUSTOM-UNCATEGORIZED"),
        "PERF-/TEST-/unknown rules must never distort BoundaryDocAlignment: {:?}",
        cls_axis(ScoreAxisId::BoundaryDocAlignment).signals
    );
    assert!(
        cls_axis(ScoreAxisId::AgentIntegrityErrorHygiene)
            .signals
            .contains_key("CUSTOM-UNCATEGORIZED"),
        "expected unknown rule in non-doc catch-all AgentIntegrityErrorHygiene: {:?}",
        cls_axis(ScoreAxisId::AgentIntegrityErrorHygiene).signals
    );
    assert_eq!(
        full.axes.iter().map(|a| a.id).collect::<Vec<_>>(),
        ScoreAxisId::ALL.to_vec()
    );
    assert_eq!(
        full.ai_slop_index,
        ((100.0 - full.overall_score) * 100.0).round() / 100.0
    );
    assert_eq!(full.grade, ScoreGrade::from_score(full.overall_score));
    assert!(full.denominators.prod_files >= 2);
    assert!(full.denominators.test_callables >= 1);

    // F1: Duplicates, dead_tails, and cycles lanes run under default lint-enabled scoring.
    let axis = |id: ScoreAxisId| full.axes.iter().find(|a| a.id == id).unwrap();
    let axis1 = axis(ScoreAxisId::ModularityCohesion);
    let axis2 = axis(ScoreAxisId::ApiEncapsulation);
    let axis3 = axis(ScoreAxisId::DuplicationDeadWeight);
    let axis4 = axis(ScoreAxisId::AgentIntegrityErrorHygiene);
    let axis5 = axis(ScoreAxisId::TestSignalIsolation);
    assert_perf_evaluated(&full);
    assert!(
        axis1.signals.keys().any(|k| k.starts_with("cycles.")),
        "expected cycles signal in Axis 1, got {:?}",
        axis1.signals
    );
    assert!(
        axis3.signals.keys().any(|k| k.starts_with("duplicates.")),
        "expected duplicates signal in Axis 3, got {:?}",
        axis3.signals
    );
    assert!(
        axis3.signals.keys().any(|k| k.starts_with("dead_tails.")),
        "expected dead_tails signal in Axis 3, got {:?}",
        axis3.signals
    );
    // AR1-F3: ApiEncapsulation denominator matches label and tracks public symbols only.
    assert_eq!(axis2.denominator_label, "prod_public_symbols");
    assert_eq!(axis2.denominator, full.denominators.prod_public_symbols);
    assert!(full.denominators.prod_public_symbols > 0);
    assert!(full.denominators.prod_public_symbols < full.denominators.prod_symbols);

    // AR1-F2 / F3: Skipped diff-scoped rules mark their own owning axes Partial.
    assert_eq!(axis2.coverage, AxisCoverage::Partial);
    assert_eq!(axis4.coverage, AxisCoverage::Partial);
    assert_eq!(axis5.coverage, AxisCoverage::Partial);

    // F6: Top-N limit 0 returns empty hotspots with valid generation (never errors).
    let zero_top: Scorecard =
        serde_json::from_value(run_target("", 0, Some(w.root())).unwrap()).unwrap();
    assert!(zero_top.hotspots.is_empty());
    assert!(!zero_top.generation.is_empty());
    // Multiple positive hotspots: limit 1 is exact prefix of limit 2.
    assert!(
        full.hotspots.len() >= 2,
        "expected >=2 hotspots, got {:?}",
        full.hotspots
    );
    let one_top: Scorecard =
        serde_json::from_value(run_target("", 1, Some(w.root())).unwrap()).unwrap();
    assert_eq!(one_top.hotspots.len(), 1);
    assert_eq!(one_top.hotspots[0], full.hotspots[0]);
    let large_top: Scorecard =
        serde_json::from_value(run_target("", 100, Some(w.root())).unwrap()).unwrap();
    assert!(large_top.hotspots.len() >= full.hotspots.len());
    for pair in full.hotspots.windows(2) {
        let ord = pair[1]
            .weighted_impact
            .total_cmp(&pair[0].weighted_impact)
            .then_with(|| pair[0].path.cmp(&pair[1].path))
            .then_with(|| pair[0].symbol.cmp(&pair[1].symbol));
        assert!(
            ord.is_le(),
            "hotspots out of order: {:?} vs {:?}",
            pair[0],
            pair[1]
        );
    }

    // F5: Scoped target normalization ('src/' == 'src') and missing-target fail-closed.
    let src_plain = run_target("src", 10, Some(w.root())).unwrap();
    let src_slash = run_target("src/", 10, Some(w.root())).unwrap();
    assert_eq!(src_plain, src_slash);
    let missing = run_target("no_such_dir", 10, Some(w.root()))
        .unwrap_err()
        .to_string();
    assert!(missing.contains("PATH_NOT_INDEXED"), "{missing}");

    // 3. Allowlist override debt is scoped to target and counted in Axis 6.
    w.write(
        ".acdd/lint/allow.yaml",
        "version: 1\nentries:\n  - rule_id: syntax.swallowed_error\n    path: src/lib.rs\n  - rule_id: syntax.swallowed_error\n    path: tests/app_test.rs\n",
    );
    let with_allow_all: Scorecard =
        serde_json::from_value(run_target("", 10, Some(w.root())).unwrap()).unwrap();
    assert_eq!(with_allow_all.denominators.allow_entries, 2);
    let with_allow_src: Scorecard =
        serde_json::from_value(run_target("src/", 10, Some(w.root())).unwrap()).unwrap();
    assert_eq!(with_allow_src.denominators.allow_entries, 1);
    let axis6 = with_allow_src
        .axes
        .iter()
        .find(|a| a.id == ScoreAxisId::BoundaryDocAlignment)
        .unwrap();
    assert_eq!(axis6.denominator_label, "prod_and_doc_files");
    assert_eq!(axis6.signals.get("lint.allow_override"), Some(&1));
    // A documented entry (`caller` + `reason`) costs nothing; only the legacy fixture above is charged.
    w.write(
        ".acdd/lint/allow.yaml",
        "version: 1\nentries:\n  - rule_id: syntax.swallowed_error\n    path: src/lib.rs\n    caller: run\n    reason: bounded loop\n",
    );
    let documented: Scorecard =
        serde_json::from_value(run_target("src/", 10, Some(w.root())).unwrap()).unwrap();
    assert_eq!(documented.denominators.allow_entries, 1);
    assert_eq!(
        documented
            .axes
            .iter()
            .find(|a| a.id == ScoreAxisId::BoundaryDocAlignment)
            .unwrap()
            .signals
            .get("lint.allow_override"),
        None
    );

    // R2-F2: Size-normalized tiny vs 2x scaled repo with identical smell density -> identical Axis 3 score.
    let tiny = Workspace::new();
    tiny.write(
        "src/m0.rs",
        "pub fn ok(x: i32) -> i32 { x + 1 }\nfn dead_a(x: i32) -> i32 { x + 2 }\n",
    );
    tiny.build();
    let scaled = Workspace::new();
    scaled.write(
        "src/m0.rs",
        "pub fn ok_0(x: i32) -> i32 { x + 1 }\nfn dead_0(x: i32) -> i32 { x + 2 }\n",
    );
    scaled.write(
        "src/m1.rs",
        "pub fn ok_1(s: &str) -> usize { s.len() }\nfn dead_1(flag: bool) -> i32 { if flag { 1 } else { 2 } }\n",
    );
    scaled.build();
    let s_tiny = score_ws(&tiny);
    let s_scaled = score_ws(&scaled);
    let a3_tiny = s_tiny
        .axes
        .iter()
        .find(|a| a.id == ScoreAxisId::DuplicationDeadWeight)
        .unwrap();
    let a3_scaled = s_scaled
        .axes
        .iter()
        .find(|a| a.id == ScoreAxisId::DuplicationDeadWeight)
        .unwrap();
    assert_eq!(a3_scaled.raw_findings, a3_tiny.raw_findings * 2);
    let expected_tiny =
        (a3_tiny.raw_findings as f64 / a3_tiny.denominator as f64 * 100.0 * 10_000.0).round()
            / 10_000.0;
    let expected_scaled =
        (a3_scaled.raw_findings as f64 / a3_scaled.denominator as f64 * 100.0 * 10_000.0).round()
            / 10_000.0;
    assert_eq!(a3_tiny.density, expected_tiny, "tiny={a3_tiny:?}");
    assert_eq!(a3_scaled.density, expected_scaled, "scaled={a3_scaled:?}");
    assert!(
        (a3_tiny.score - a3_scaled.score).abs() <= 0.15,
        "doubling repo size with same smell rate must stay comparable: tiny={a3_tiny:?} scaled={a3_scaled:?}"
    );

    // R2-F3: Equal-impact / equal-centrality tie breaks deterministically by path then symbol ascending,
    // and centrality amplifies weighted_impact above an equal-count lower-centrality item.
    let tied: Vec<_> = s_scaled
        .hotspots
        .iter()
        .filter(|h| h.finding_count == 1 && h.centrality == s_scaled.hotspots[0].centrality)
        .collect();
    assert!(
        tied.len() >= 2,
        "expected >=2 equal-impact/centrality hotspots, got {:?}",
        s_scaled.hotspots
    );
    for pair in tied.windows(2) {
        let key_ord = (pair[0].path.as_str(), pair[0].symbol.as_deref())
            .cmp(&(pair[1].path.as_str(), pair[1].symbol.as_deref()));
        assert!(
            key_ord.is_lt(),
            "tie not ordered by (path, symbol): {pair:?}"
        );
    }
    assert!(
        full.hotspots
            .iter()
            .any(|h| h.centrality > 0.0 && h.weighted_impact > h.finding_count as f64),
        "expected PageRank centrality amplification in hotspots: {:?}",
        full.hotspots
    );
}

#[test]
fn analyze_score_hotspot_ranking_and_tie_breaker() {
    // Higher-centrality file (src/z_hub.rs, called by 3 callers) must outrank equal-count lower-centrality src/a_leaf.rs.
    let rank_ws = Workspace::new();
    rank_ws.write(
        "src/lib.rs",
        "mod a_leaf;\nmod z_hub;\npub fn c1() -> i32 { z_hub::hub(1) }\npub fn c2() -> i32 { z_hub::hub(2) }\npub fn c3() -> i32 { z_hub::hub(3) }\n",
    );
    rank_ws.write("src/a_leaf.rs", "fn dead_leaf(x: i32) -> i32 { x + 1 }\n");
    rank_ws.write(
        "src/z_hub.rs",
        "pub fn hub(x: i32) -> i32 { x * 2 }\nfn dead_hub(y: i32) -> i32 { y + 7 }\n",
    );
    rank_ws.build();
    let ranked = score_ws(&rank_ws);
    let hub_pos = ranked
        .hotspots
        .iter()
        .position(|h| h.path == "src/z_hub.rs")
        .expect("z_hub hotspot present");
    let leaf_pos = ranked
        .hotspots
        .iter()
        .position(|h| h.path == "src/a_leaf.rs")
        .expect("a_leaf hotspot present");
    assert!(
        ranked.hotspots[hub_pos].centrality > ranked.hotspots[leaf_pos].centrality,
        "expected z_hub higher centrality: {:?}",
        ranked.hotspots
    );
    assert!(
        hub_pos < leaf_pos,
        "higher-centrality z_hub must rank ahead of a_leaf: {:?}",
        ranked.hotspots
    );
    // Equal weighted_impact & equal centrality with different finding_count (1x Error=2.0 vs 2x Warn=2.0):
    // path ascending must win over finding_count (src/a_err.rs precedes src/z_warns.rs).
    let tie_ws = Workspace::new();
    tie_ws.write("src/a_err.rs", "fn broken( {");
    tie_ws.write(
        "src/z_warns.rs",
        "fn w1() -> Result<(), ()> { let _ = w1(); Ok(()) }\n",
    );
    tie_ws.build();
    let tie_card = score_ws(&tie_ws);
    let a_pos = tie_card
        .hotspots
        .iter()
        .position(|h| h.path == "src/a_err.rs")
        .expect("a_err hotspot present");
    let z_pos = tie_card
        .hotspots
        .iter()
        .position(|h| h.path == "src/z_warns.rs")
        .expect("z_warns hotspot present");
    let (ha, hz) = (&tie_card.hotspots[a_pos], &tie_card.hotspots[z_pos]);
    assert_eq!(ha.centrality, hz.centrality);
    assert_eq!(ha.weighted_impact, hz.weighted_impact);
    assert!(
        ha.finding_count < hz.finding_count,
        "expected 1x Error < 2x Warn: a={ha:?} z={hz:?}"
    );
    assert!(
        a_pos < z_pos,
        "(path, symbol) must win tie over finding_count: a={ha:?} z={hz:?}"
    );
}
