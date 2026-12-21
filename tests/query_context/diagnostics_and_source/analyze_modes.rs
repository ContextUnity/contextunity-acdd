use super::*;
use acdd_core::{config::Adapter, path_policy::WorkspacePathPolicy};
use acdd_index::db::{
    analyze::{analyze_with_mode, AnalyzeMode, AnalyzeRequest},
    source::check_sensitive_path_with_case,
};
use contextunity_acdd::format::{render_for_operation, OperationKind, OutputFormat};
use serde_json::json;

fn analyze_git(
    conn: &rusqlite::Connection,
    mode: AnalyzeMode,
    page: &QueryOptions,
    root: &std::path::Path,
    base: Option<&str>,
    policy: Option<&WorkspacePathPolicy>,
) -> anyhow::Result<Value> {
    analyze_with_mode(
        conn,
        &AnalyzeRequest {
            mode,
            target: "",
            to: None,
            include_cycles: None,
            page,
            root: Some(root),
            base,
            policy,
            lint: None,
        },
    )
}

/// Shared Git fixture for diff_impact, cochange, sensitive/policy filtering and Markdown formatting.
/// Leaves the uncommitted edits in place and the code-map built.
fn analyze_git_fixture() -> Workspace {
    let w = Workspace::new();
    w.write(
        "pkg/service.py",
        "def alpha(x):\n    y = x + 1\n    return y\n\n\
         def beta(z):\n    return alpha(z)\n",
    );
    w.write(
        "pkg/caller.py",
        "from pkg.service import alpha\n\ndef invoke():\n    return alpha(1)\n",
    );
    w.write("pkg/unlinked_a.py", "def ua():\n    return 1\n");
    w.write(
        "pkg/unlinked_b_old.py",
        "def ub():\n    a = 1\n    b = 2\n    c = 3\n    return a + b + c\n",
    );
    w.write(
        "tests/test_service.py",
        "from pkg.service import alpha\n\ndef test_alpha_verified():\n    return alpha(2)\n",
    );
    w.write(
        "tests/test_via_secret.py",
        "from managed.secret_caller import hidden_caller\n\n\
         def test_via_secret():\n    return hidden_caller()\n",
    );
    w.write(
        "tests/test_lexical_only.py",
        "def test_beta():\n    return 99\n",
    );
    w.write(
        "docs/rules.md",
        "# Service Rules\n\n\
         > [!IMPORTANT]\n\
         > **Invariant: `INV-SERVICE-RULE`** — `alpha` in [service.py](../pkg/service.py) must remain deterministic.\n",
    );
    w.write(
        "acdd.yaml",
        "sensitive:\n  - \".env\"\n  - \"managed/secret_caller.py\"\n",
    );
    w.write(".env", "SECRET_TOKEN=baseline\n");
    w.write(".acdd/workflows/default.yaml", "version: 2\n");
    w.write("managed/spec.md", "baseline spec\n");
    w.write(
        "managed/secret_caller.py",
        "from pkg.service import alpha\n\ndef hidden_caller():\n    return alpha(7)\n",
    );
    w.write(
        "managed/test_secret.py",
        "from pkg.service import alpha\n\ndef test_hidden_alpha():\n    return alpha(8)\n",
    );
    w.write(
        "managed/secret_rule.md",
        "# Hidden Rule\n\n\
         > [!IMPORTANT]\n\
         > **Invariant: `INV-SECRET-RULE`** — `alpha` in [service.py](../pkg/service.py) hidden rule.\n",
    );
    w.seed_git().expect("seed Git fixture");

    // Rename pkg/unlinked_b_old.py -> pkg/unlinked_b.py and create cochange history (commit 0 + commit 1 => count 2)
    w.run_git(&["mv", "pkg/unlinked_b_old.py", "pkg/unlinked_b.py"])
        .expect("git mv");
    w.write("pkg/unlinked_a.py", "def ua():\n    return 10\n");
    w.write(
        "pkg/unlinked_b.py",
        "def ub():\n    a = 10\n    b = 2\n    c = 3\n    return a + b + c\n",
    );
    w.write("pkg/unlinked_c.py", "def uc():\n    return 30\n");
    w.write(
        "pkg/service.py",
        "def alpha(x):\n    y = x + 2\n    return y\n\n\
         def beta(z):\n    return alpha(z)\n",
    );
    w.write(
        "pkg/caller.py",
        "from pkg.service import alpha\n\ndef invoke():\n    return alpha(2)\n",
    );
    w.write(".env", "SECRET_TOKEN=commit1\n");
    w.write(".acdd/workflows/default.yaml", "version: 2 # c1\n");
    w.write("managed/spec.md", "commit1 spec\n");
    w.run_git(&["add", "-A"]).expect("stage commit 1");
    w.commit_git("cochange commit 1", None).expect("commit 1");

    // Uncommitted edits: body-only edit on alpha (line 2 > nodes.line=1) + declaration-line edit on beta (line 5 == nodes.line)
    w.write(
        "pkg/service.py",
        "def alpha(x):\n    y = x + 99\n    return y\n\n\
         def beta(z, extra=0):\n    return alpha(z) + extra\n",
    );
    w.write(".env", "SECRET_TOKEN=dirty\n");
    w.write(".acdd/workflows/default.yaml", "version: 2 # dirty\n");
    w.write("managed/spec.md", "dirty managed spec\n");
    w.build();
    w
}

fn analyze_managed(
    conn: &rusqlite::Connection,
    mode: AnalyzeMode,
    page: &QueryOptions,
    w: &Workspace,
) -> anyhow::Result<Value> {
    analyze_git(conn, mode, page, w.root(), None, Some(&managed_policy()))
}

fn managed_policy() -> WorkspacePathPolicy {
    WorkspacePathPolicy::from_workspace_config(
        ".acdd/state.sqlite",
        ".acdd/code-map.sqlite",
        vec![
            "managed/spec.md".to_owned(),
            "managed/secret_caller.py".to_owned(),
            "managed/test_secret.py".to_owned(),
            "managed/secret_rule.md".to_owned(),
        ],
    )
}

/// Fixture after the service and solo commits, plus the resulting cochange report.
fn cochange_fixture() -> (Workspace, rusqlite::Connection, Value) {
    let page = options(20);
    let w = analyze_git_fixture();
    let conn = w.open();
    commit_service_and_solo_history(&w);
    let cochange =
        analyze_managed(&conn, AnalyzeMode::Cochange, &page, &w).expect("cochange should succeed");
    (w, conn, cochange)
}

/// Commits the service edit, then single-file commits (one alongside policy-excluded `.env`) so per-file
/// commit totals and confidence include single-file commits.
fn commit_service_and_solo_history(w: &Workspace) {
    w.commit_git("commit service edits", Some(&["pkg/service.py"]))
        .expect("commit service edits");
    // Add single-file commits (one alongside policy-excluded .env) so per-file commit totals & confidence include single-file commits
    w.write("pkg/unlinked_a.py", "def ua():\n    return 11\n");
    w.write(".env", "SECRET_TOKEN=solo_a\n");
    w.commit_git(
        "solo unlinked_a with sensitive",
        Some(&["pkg/unlinked_a.py", ".env"]),
    )
    .expect("commit solo a");
    w.write(
        "pkg/unlinked_b.py",
        "def ub():\n    a = 11\n    b = 2\n    c = 3\n    return a + b + c\n",
    );
    w.commit_git("solo unlinked_b", Some(&["pkg/unlinked_b.py"]))
        .expect("commit solo b");
}

#[test]
fn analyze_git_modes_fail_closed_outside_git_roots_and_keep_sensitive_case_parity() {
    // 1. Canonical sensitive-path case-sensitivity parity (shared by reader.rs & Git diagnostics)
    let adapter = Adapter {
        sensitive: vec!["secrets.txt".to_owned()],
        ..Adapter::default()
    };
    assert!(check_sensitive_path_with_case(&adapter, "SECRETS.TXT", true).is_err());
    assert!(check_sensitive_path_with_case(&adapter, "SECRETS.TXT", false).is_ok());

    let page = options(20);
    let w = analyze_git_fixture();
    let conn = w.open();

    // Non-Git standalone root and nested ancestor-only directory both fail closed with GIT_REPO_REQUIRED
    let non_git_dir = Workspace::new();
    let nested_dir = w.path("pkg");
    for bad_root in [non_git_dir.root(), nested_dir.as_path()] {
        for mode in [AnalyzeMode::DiffImpact, AnalyzeMode::Cochange] {
            let err = analyze_git(&conn, mode, &page, bad_root, None, None)
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("GIT_REPO_REQUIRED"),
                "{mode} @ {bad_root:?}: {err}"
            );
        }
    }
}

#[test]
fn diff_impact_reports_changed_tests_docs_and_never_leaks_excluded_paths() {
    let page = options(20);
    let w = analyze_git_fixture();
    let conn = w.open();

    // diff_impact assertions (uncommitted against HEAD)
    let diff = analyze_managed(&conn, AnalyzeMode::DiffImpact, &page, &w)
        .expect("diff_impact should succeed");
    assert_eq!(diff["mode"], "diff_impact");
    assert_eq!(diff["complete"], true, "{diff}");

    let changed = diff["changed_symbols"]["items"].as_array().unwrap();
    let alpha_row = changed
        .iter()
        .find(|r| r["name"] == "alpha")
        .expect("alpha changed");
    let beta_row = changed
        .iter()
        .find(|r| r["name"] == "beta")
        .expect("beta changed");
    assert_eq!(
        alpha_row["signature_touched"], false,
        "body-only edit on line > nodes.line must yield signature_touched=false: {alpha_row}"
    );
    assert_eq!(
        beta_row["signature_touched"], true,
        "declaration edit overlapping nodes.line must yield signature_touched=true: {beta_row}"
    );

    // Reaching tests must include verified static calls test_case and exclude lexical-only test_beta
    let test_names: BTreeSet<&str> = diff["tests"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(test_names.contains("test_alpha_verified"), "{test_names:?}");
    assert!(
        !test_names.contains("test_beta"),
        "lexical fallback must be excluded: {test_names:?}"
    );

    // Uncovered symbols must include beta (despite lexical test_beta) and exclude verified-covered alpha
    let uncovered_names: BTreeSet<&str> = diff["uncovered_symbols"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["name"].as_str())
        .collect();
    assert!(uncovered_names.contains("beta"), "{uncovered_names:?}");
    assert!(!uncovered_names.contains("alpha"), "{uncovered_names:?}");

    // Governed INV-* affected_docs must surface docs/rules.md
    let doc_paths: BTreeSet<&str> = diff["affected_docs"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["path"].as_str())
        .collect();
    assert!(doc_paths.contains("docs/rules.md"), "{diff}");

    // Sensitive (.env), internal .acdd/ whitelist, and policy-excluded graph-derived paths must never leak
    let diff_str = diff.to_string();
    for forbidden in [
        ".env",
        ".acdd/workflows/default.yaml",
        "managed/spec.md",
        "managed/secret_caller.py",
        "managed/test_secret.py",
        "managed/secret_rule.md",
    ] {
        assert!(
            !diff_str.contains(forbidden),
            "forbidden path '{forbidden}' leaked in diff_impact: {diff_str}"
        );
    }
    assert_eq!(diff["tests"]["total"], 1, "post-filter test total: {diff}");
    assert_eq!(
        diff["affected_docs"]["total"], 1,
        "post-filter affected_docs total: {diff}"
    );
    assert!(
        !test_names.contains("test_via_secret"),
        "allowed test reaching via excluded intermediate must be blocked: {test_names:?}"
    );
}

#[test]
fn changed_impact_and_diff_impact_block_excluded_edges_and_fail_closed_on_state_budget() {
    let page = options(20);
    let w = analyze_git_fixture();
    let conn = w.open();

    // Same exposure policy applies on canonical changed_impact_with_path_options (code_map_impact)
    let impact_opts = traversal::TraversalOptions {
        depth: 4,
        direction: traversal::ImpactDirection::Inbound,
        mode: traversal::TraversalMode::Calls,
        edge_types: None,
        page: &page,
    };
    let impact_head = traversal::impact_with_path_options(
        &conn,
        w.root(),
        None,
        Some("head"),
        None,
        &impact_opts,
    )
    .expect("changed_impact_with_path_options");
    let impact_str = impact_head.to_string();
    assert!(
        !impact_str.contains("managed/secret_caller.py") && !impact_str.contains("test_via_secret"),
        "excluded intermediate leaked in changed_impact tests: {impact_str}"
    );
    assert!(impact_str.contains("test_alpha_verified"), "{impact_str}");

    // Direct excluded edge path between allowed test_alpha_verified and allowed alpha is blocked in both surfaces
    let mem_ex = common::sqlite::PersistedSnapshot::from_connection(&conn).open();
    mem_ex
        .execute(
            "UPDATE edges SET path_id=(SELECT path_id FROM path_dictionary WHERE path='managed/secret_caller.py') \
             WHERE kind='calls' AND src_hash=(SELECT node_hash FROM nodes WHERE name='test_alpha_verified') \
               AND dst_hash=(SELECT node_hash FROM nodes WHERE name='alpha')",
            [],
        )
        .expect("tag direct excluded edge in memory");
    let direct_ex_impact = traversal::impact_with_path_options(
        &mem_ex,
        w.root(),
        None,
        Some("head"),
        None,
        &impact_opts,
    )
    .expect("direct excluded edge impact");
    assert!(
        !direct_ex_impact["tests"]
            .to_string()
            .contains("test_alpha_verified"),
        "direct excluded edge must block reaching test in changed_impact: {direct_ex_impact}"
    );
    let direct_ex_diff = analyze_managed(&mem_ex, AnalyzeMode::DiffImpact, &page, &w)
        .expect("direct excluded edge diff_impact");
    assert_eq!(
        direct_ex_diff["tests"]["total"], 0,
        "direct excluded edge must block reaching test with post-filter total=0: {direct_ex_diff}"
    );

    // 3-way 10-layer branching calls graph (3^10 > 10,000 states while depth-4 changed_nodes stays small) must fail closed on both entry points
    {
        use acdd_index::models::stable_hash64;
        let alpha_hash: i64 = mem_ex
            .query_row("SELECT node_hash FROM nodes WHERE name='alpha'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let pid: i64 = mem_ex
            .query_row(
                "SELECT path_id FROM path_dictionary WHERE path='pkg/service.py'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let mut sql = String::from("BEGIN;");
        let mut prev = vec![alpha_hash];
        for layer in 1..=10usize {
            let mut cur = Vec::with_capacity(3);
            for k in 0..3usize {
                let id = format!("py:pkg/service.py:1:fan_{layer}_{k}");
                let h = stable_hash64(&id);
                let (is_test, details) = if layer == 10 {
                    (1, r#"{"test_role":"test_case"}"#)
                } else {
                    (0, "{}")
                };
                sql.push_str(&format!(
                    "INSERT INTO nodes(id,kind,name,qualname,path_id,line,end_line,is_test,language,generated,details,node_hash,owner_path_id) \
                     VALUES('{id}','function','fan_{layer}_{k}','pkg.service.fan_{layer}_{k}',{pid},1,1,{is_test},'python',0,'{details}',{h},{pid});"
                ));
                for &dst in &prev {
                    sql.push_str(&format!(
                        "INSERT INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count) \
                         VALUES({h},'calls',{dst},{pid},1,1,1,1);"
                    ));
                }
                cur.push(h);
            }
            prev = cur;
        }
        sql.push_str("COMMIT;");
        mem_ex
            .execute_batch(&sql)
            .expect("seed 3-way layered calls graph");
        let diff_budget_err = analyze_managed(&mem_ex, AnalyzeMode::DiffImpact, &page, &w)
            .unwrap_err()
            .to_string();
        assert!(
            diff_budget_err.contains("exceeds the 10000-state work budget"),
            "diff_impact must fail closed on verified-test state overflow: {diff_budget_err}"
        );
        let impact_budget_err = traversal::impact_with_path_options(
            &mem_ex,
            w.root(),
            None,
            Some("head"),
            None,
            &impact_opts,
        )
        .unwrap_err()
        .to_string();
        assert!(
            impact_budget_err.contains("exceeds the 10000-state work budget"),
            "changed_impact must fail closed on verified-test state overflow: {impact_budget_err}"
        );
    }
}

#[test]
fn diff_impact_rejects_invalid_base_and_compares_against_base_ref() {
    let page = options(20);
    let w = analyze_git_fixture();
    let conn = w.open();

    // Invalid base ref fails closed
    let bad_base = analyze_git(
        &conn,
        AnalyzeMode::DiffImpact,
        &page,
        w.root(),
        Some("--bad-opt"),
        Some(&managed_policy()),
    )
    .unwrap_err()
    .to_string();
    assert!(bad_base.contains("invalid git revision"), "{bad_base}");

    // Optional base ref comparing HEAD~1 -> working tree succeeds after committing changes
    w.commit_git("commit service edits", Some(&["pkg/service.py"]))
        .expect("commit service edits");
    let diff_base = analyze_git(
        &conn,
        AnalyzeMode::DiffImpact,
        &page,
        w.root(),
        Some("HEAD~1"),
        Some(&managed_policy()),
    )
    .expect("diff_impact with base=HEAD~1 should succeed");
    assert_eq!(diff_base["base"], "HEAD~1");
    assert_eq!(diff_base["changed_symbols"]["total"], 2, "{diff_base}");
}

#[test]
fn cochange_pairs_subtract_static_links_and_exclude_sensitive_and_policy_paths() {
    let (w, _, cochange) = cochange_fixture();
    // cochange assertions: unlinked pairs surfaced, statically linked pairs subtracted, rename tracked, sensitive/policy excluded, single-file commits counted in confidence
    assert_eq!(cochange["mode"], "cochange");
    let pairs = cochange["pairs"]["items"].as_array().unwrap();
    let pair_set: BTreeSet<(&str, &str)> = pairs
        .iter()
        .map(|p| (p["file_a"].as_str().unwrap(), p["file_b"].as_str().unwrap()))
        .collect();
    assert!(
        pair_set.contains(&("pkg/unlinked_a.py", "pkg/unlinked_b.py")),
        "expected unlinked cochange pair: {pair_set:?}"
    );
    assert!(
        !pair_set.contains(&("pkg/caller.py", "pkg/service.py")),
        "statically linked pair must be subtracted: {pair_set:?}"
    );
    let ab = pairs
        .iter()
        .find(|p| p["file_a"] == "pkg/unlinked_a.py" && p["file_b"] == "pkg/unlinked_b.py")
        .unwrap();
    assert_eq!(ab["cochange_count"], 2, "{ab}");
    assert_eq!(
        ab["commits_a"], 3,
        "solo commit must be counted in commits_a: {ab}"
    );
    assert_eq!(
        ab["commits_b"], 3,
        "solo commit must be counted in commits_b: {ab}"
    );
    assert_eq!(
        ab["confidence"], 0.666667,
        "confidence must reflect solo commits (2/3): {ab}"
    );
    assert_eq!(ab["static_edge"], false);

    let cochange_str = cochange.to_string();
    for forbidden in [
        ".env",
        ".acdd/workflows/default.yaml",
        "managed/spec.md",
        "code-map.sqlite",
    ] {
        assert!(
            !cochange_str.contains(forbidden),
            "forbidden path '{forbidden}' leaked in cochange: {cochange_str}"
        );
    }

    // Streaming bounded Git stdout terminates and fails closed on overflow
    let overflow_err = acdd_core::git::collect_bounded_log_name_status(w.root(), None, 200, 16)
        .unwrap_err()
        .to_string();
    assert!(
        overflow_err.contains("exceeds the 16-byte work budget"),
        "{overflow_err}"
    );
}

#[test]
fn cochange_continuations_invalidate_on_base_ref_policy_and_head_movement() {
    let (w, conn, cochange) = cochange_fixture();

    // Moving a mutable base ref while HEAD stays unchanged invalidates cochange continuation
    w.run_git(&["branch", "-f", "base-track", "HEAD~2"])
        .expect("create mutable base ref");
    let base_page1 = analyze_git(
        &conn,
        AnalyzeMode::Cochange,
        &options(1),
        w.root(),
        Some("base-track"),
        Some(&managed_policy()),
    )
    .expect("cochange with mutable base ref");
    let mut base_page2_opts = options(1);
    base_page2_opts.offset = 1;
    base_page2_opts.generation = Some(base_page1["generation"].as_str().unwrap().to_owned());
    w.run_git(&["branch", "-f", "base-track", "HEAD~1"])
        .expect("move mutable base ref without moving HEAD");
    let base_move_err = analyze_git(
        &conn,
        AnalyzeMode::Cochange,
        &base_page2_opts,
        w.root(),
        Some("base-track"),
        Some(&managed_policy()),
    )
    .unwrap_err()
    .to_string();
    assert!(
        base_move_err.contains("history or policy changed"),
        "moving base ref without moving HEAD must invalidate continuation: {base_move_err}"
    );

    // Continuation invalidation on policy change AND on HEAD movement (reusing cochange generation)
    let mut page2_opts = options(1);
    page2_opts.offset = 1;
    page2_opts.generation = Some(cochange["generation"].as_str().unwrap().to_owned());

    // Changing policy invalidates continuation
    let changed_policy = WorkspacePathPolicy::default();
    let policy_err = analyze_git(
        &conn,
        AnalyzeMode::Cochange,
        &page2_opts,
        w.root(),
        None,
        Some(&changed_policy),
    )
    .unwrap_err()
    .to_string();
    assert!(
        policy_err.contains("history or policy changed"),
        "{policy_err}"
    );

    // Moving HEAD invalidates continuation under the original policy
    w.run_git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.test",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "--allow-empty",
        "-qm",
        "move HEAD",
    ])
    .expect("commit move HEAD");
    let head_err = analyze_managed(&conn, AnalyzeMode::Cochange, &page2_opts, &w)
        .unwrap_err()
        .to_string();
    assert!(head_err.contains("history or policy changed"), "{head_err}");
}

#[test]
fn cochange_after_mass_rename_resolves_current_paths_and_keeps_static_edges_subtracted() {
    let page = options(20);
    let w = analyze_git_fixture();
    let conn = w.open();
    commit_service_and_solo_history(&w);

    // Skipped >30-file mass-rename commit must still update rename tracking so historical pairs resolve to current paths and static edges stay subtracted
    w.run_git(&["mv", "pkg/unlinked_b.py", "pkg/unlinked_b_mass.py"])
        .expect("mass mv unlinked_b");
    w.run_git(&["mv", "pkg/caller.py", "pkg/caller_mass.py"])
        .expect("mass mv caller");
    for i in 0..30usize {
        w.write(format!("bulk/f{i:02}.txt"), "bulk\n");
    }
    w.run_git(&["add", "-A"]).expect("stage mass rename commit");
    w.commit_git("mass rename >30 files", None)
        .expect("commit mass rename");
    let mem_mass = common::sqlite::PersistedSnapshot::from_connection(&conn).open();
    mem_mass
        .execute(
            "UPDATE path_dictionary SET path='pkg/caller_mass.py' WHERE path='pkg/caller.py'",
            [],
        )
        .expect("update caller path in memory");
    let cochange_mass = analyze_managed(&mem_mass, AnalyzeMode::Cochange, &page, &w)
        .expect("cochange after >30-file rename");
    assert!(
        cochange_mass["summary"]["commits_skipped_large"]
            .as_u64()
            .unwrap()
            >= 1,
        "{cochange_mass}"
    );
    let mass_pairs = cochange_mass["pairs"]["items"].as_array().unwrap();
    let mass_set: BTreeSet<(&str, &str)> = mass_pairs
        .iter()
        .map(|p| (p["file_a"].as_str().unwrap(), p["file_b"].as_str().unwrap()))
        .collect();
    assert!(
        mass_set.contains(&("pkg/unlinked_a.py", "pkg/unlinked_b_mass.py")),
        "mass-rename historical pair must resolve to current path: {mass_set:?}"
    );
    assert!(
        !mass_set.contains(&("pkg/unlinked_a.py", "pkg/unlinked_b.py")),
        "stale pre-rename path must not remain after >30-file rename: {mass_set:?}"
    );
    assert!(
        !mass_set.contains(&("pkg/caller_mass.py", "pkg/service.py"))
            && !mass_set.contains(&("pkg/caller.py", "pkg/service.py")),
        "statically linked renamed pair must stay subtracted after >30-file rename: {mass_set:?}"
    );
}

#[test]
fn analyze_modes_render_compact_markdown_snapshots_across_all_modes() {
    let page = options(20);
    let w = analyze_git_fixture();
    let conn = w.open();
    let diff = analyze_managed(&conn, AnalyzeMode::DiffImpact, &page, &w)
        .expect("diff_impact should succeed");
    commit_service_and_solo_history(&w);
    let cochange =
        analyze_managed(&conn, AnalyzeMode::Cochange, &page, &w).expect("cochange should succeed");

    // Compact Markdown presentation snapshots across all 6 code_map_analyze modes
    let mut cases: Vec<(&str, Value, Vec<&str>)> = vec![
        (
            "diff_impact",
            diff,
            vec![
                "# code_map_analyze (diff_impact)",
                "## Changed symbols",
                "[signature_touched]",
                "## Uncovered symbols",
                "## Affected tests",
                "## Governed documents",
            ],
        ),
        (
            "cochange",
            cochange,
            vec![
                "# code_map_analyze (cochange)",
                "## Unlinked co-change pairs",
                "<->",
            ],
        ),
    ];
    for (mode, name, target, to, needles) in [
        (
            AnalyzeMode::Hotspots,
            "hotspots",
            "pkg",
            None,
            vec!["# code_map_analyze (hotspots)", "## Hotspots", "score `"],
        ),
        (
            AnalyzeMode::Boundary,
            "boundary",
            "pkg/service.py",
            None,
            vec![
                "# code_map_analyze (boundary)",
                "## Inbound external callers",
            ],
        ),
        (
            AnalyzeMode::Path,
            "path",
            "invoke",
            Some("alpha"),
            vec!["# code_map_analyze (path)", "## Paths", "--["],
        ),
        (
            AnalyzeMode::Entrypoints,
            "entrypoints",
            "alpha",
            None,
            vec!["# code_map_analyze (entrypoints)", "## Entrypoint roots"],
        ),
    ] {
        let val = analyze_with_mode(
            &conn,
            &AnalyzeRequest {
                mode,
                target,
                to,
                include_cycles: None,
                page: &page,
                root: None,
                base: None,
                policy: None,
                lint: None,
            },
        )
        .unwrap();
        cases.push((name, val, needles));
    }
    for (mode, val, needles) in &cases {
        let md = render_for_operation(
            val,
            OutputFormat::Markdown,
            "code_map_analyze",
            None,
            OperationKind::Navigation,
        );
        for needle in needles {
            assert!(md.contains(needle), "mode={mode} missing '{needle}':\n{md}");
        }
    }

    // Summary mode fallback remains untouched (no diagnostic mode suffix)
    let summary_md = render_for_operation(
        &json!({"diagnostics":{"total":0,"offset":0,"limit":10,"items":[]}}),
        OutputFormat::Markdown,
        "code_map_analyze",
        None,
        OperationKind::Navigation,
    );
    assert!(
        summary_md.starts_with("# code_map_analyze\n"),
        "{summary_md}"
    );
    assert!(summary_md.contains("**diagnostics**"), "{summary_md}");
}

#[test]
fn analyze_file_domains_contract_matrix() {
    let workspace = Workspace::new();
    workspace.write(
        "src/facade.rs",
        "pub struct LeftDto {\n    pub a: i32,\n    pub b: i32,\n}\n\n\
         pub fn facade() -> i32 {\n    left_entry() + right_entry()\n}\n\n\
         fn left_entry() -> i32 {\n    let x = left_helper();\n    x + 1\n}\n\n\
         fn left_helper() -> i32 {\n    let d = LeftDto { a: 1, b: 2 };\n    d.a + d.b\n}\n\n\
         fn right_entry() -> i32 {\n    let x = right_helper();\n    x + 1\n}\n\n\
         fn right_helper() -> i32 {\n    let a = 1;\n    let b = 2;\n    a + b\n}\n",
    );
    workspace.write(
        "pkg/facade.py",
        "def facade():\n    return left_entry() + right_entry()\n\n\
         def left_entry():\n    x = left_helper()\n    return x + 1\n\n\
         def left_helper():\n    a = 1\n    b = 2\n    return a + b\n\n\
         def right_entry():\n    x = right_helper()\n    return x + 1\n\n\
         def right_helper():\n    a = 1\n    b = 2\n    return a + b\n",
    );
    workspace.write(
        "web/facade.ts",
        "export function facade(): number {\n  return leftEntry() + rightEntry();\n}\n\
         function leftEntry(): number {\n  const x = leftHelper();\n  return x + 1;\n}\n\
         function leftHelper(): number {\n  const a = 1;\n  const b = 2;\n  return a + b;\n}\n\
         function rightEntry(): number {\n  const x = rightHelper();\n  return x + 1;\n}\n\
         function rightHelper(): number {\n  const a = 1;\n  const b = 2;\n  return a + b;\n}\n",
    );
    workspace.write(
        "src/flat.rs",
        "pub const ONE: i32 = 1;\n\npub fn one() -> i32 {\n    ONE\n}\n",
    );
    // A type and its impl separated by helper clusters: units are measured by member ranges,
    // so layout never changes the classification and cluster lines never exceed the file.
    let cluster = |n: &str| {
        format!(
            "fn {n}_entry() -> i32 {{\n    let x = {n}_helper();\n    x + 1\n}}\n\n\
             fn {n}_helper() -> i32 {{\n    let a = 1;\n    let b = 2;\n    a + b\n}}\n\n"
        )
    };
    let (dto, imp) = (
        "pub struct Dto {\n    pub a: i32,\n    pub b: i32,\n}\n\n",
        "impl Dto {\n    pub fn sum(&self) -> i32 {\n        self.a + self.b\n    }\n}\n",
    );
    let body = ["p", "q", "r"].map(cluster).concat();
    workspace.write("src/far.rs", &format!("{dto}{body}{imp}"));
    workspace.write("src/near.rs", &format!("{dto}{imp}\n{body}"));
    // A lone type plus its impl (one contracted unit, no call edges) is a domain next to a cluster.
    workspace.write("src/pair.rs", &format!("{dto}{imp}\n{}", cluster("p")));
    // Two contracted units (a type plus its impl) are the hub's sides; units whose ranges overlap
    // on one line are measured as one union, never summed.
    workspace.write(
        "src/hub.rs",
        "pub struct Left;\nimpl Left {\n    pub fn read() -> i32 {\n        let value = 1;\n        value\n    }\n}\n\
         pub struct Right;\nimpl Right {\n    pub fn read() -> i32 {\n        let value = 2;\n        value\n    }\n}\n\
         pub fn facade() -> i32 {\n    Left::read() + Right::read()\n}\n",
    );
    workspace.write(
        "src/overlap.rs",
        "pub fn outer() -> i32 {\n    leaf()\n} fn leaf() -> i32 {\n    let n = 1;\n    n\n}\n\n\
         pub fn second() -> i32 {\n    second_leaf()\n}\nfn second_leaf() -> i32 {\n    let n = 2;\n    n\n}\n",
    );
    workspace.write("docs/notes.md", "# Notes\n\nPlain prose only.\n");
    workspace.build();
    let conn = workspace.open();
    let analyze = |target: &str, page: &QueryOptions| {
        analyze_with_mode(
            &conn,
            &AnalyzeRequest {
                mode: AnalyzeMode::FileDomains,
                target,
                to: None,
                include_cycles: None,
                page,
                root: None,
                base: None,
                policy: None,
                lint: None,
            },
        )
    };
    let page = options(20);

    // Facade hubs are discounted so each helper cluster stays separate (Rust, Python, TypeScript).
    for path in ["src/facade.rs", "pkg/facade.py", "web/facade.ts"] {
        let result = analyze(path, &page).unwrap();
        assert_eq!(result["mode"], "file_domains");
        let file = &result["files"]["items"][0];
        assert_eq!(file["classification"], "multi_domain", "{path}: {file}");
        assert_eq!(file["hubs"].as_array().unwrap().len(), 1, "{path}: {file}");
        assert!(file["hubs"][0]
            .as_str()
            .unwrap()
            .eq_ignore_ascii_case("facade"));
        let clusters = file["clusters"].as_array().unwrap();
        assert_eq!(clusters.len(), 2, "{path}: {file}");
        let all: Vec<&str> = clusters
            .iter()
            .flat_map(|c| c["symbols"].as_array().unwrap())
            .filter_map(|s| s.as_str())
            .collect();
        assert!(
            !all.iter().any(|s| s.eq_ignore_ascii_case("facade")),
            "{path}: {all:?}"
        );
        assert_eq!(
            file["split_plan"].as_array().unwrap().len(),
            3,
            "{path}: {file}"
        );
    }
    // Struct fields contract into their nominal type instead of surfacing as units or hubs.
    let rust = analyze("src/facade.rs", &page).unwrap();
    let left = rust["files"]["items"][0]["clusters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["symbols"].to_string().contains("left_helper"))
        .expect("left cluster");
    let symbols = left["symbols"].to_string();
    assert!(symbols.contains("LeftDto"), "{symbols}");
    assert!(
        !symbols.contains("\"a\"") && !symbols.contains("\"b\""),
        "{symbols}"
    );

    // A distant impl and an adjacent impl measure identically.
    let far = &analyze("src/far.rs", &page).unwrap()["files"]["items"][0];
    let near = &analyze("src/near.rs", &page).unwrap()["files"]["items"][0];
    assert_eq!(far["classification"], "multi_domain", "{far}");
    let sum: u64 = far["clusters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["lines"].as_u64().unwrap())
        .sum();
    assert!(sum <= far["prod_lines"].as_u64().unwrap(), "{far}");
    for key in ["classification", "clusters"] {
        assert_eq!(far[key], near[key], "{key}: {far} vs {near}");
    }
    let pair = &analyze("src/pair.rs", &page).unwrap()["files"]["items"][0];
    assert_eq!(pair["classification"], "multi_domain", "{pair}");
    let pair_lines: u64 = pair["clusters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["lines"].as_u64().unwrap())
        .sum();
    assert!(pair_lines <= pair["prod_lines"].as_u64().unwrap(), "{pair}");
    assert!(pair["clusters"].to_string().contains("Dto"), "{pair}");
    let hub = &analyze("src/hub.rs", &page).unwrap()["files"]["items"][0];
    assert_eq!(hub["classification"], "multi_domain", "{hub}");
    assert_eq!(hub["hubs"], serde_json::json!(["facade"]), "{hub}");
    let sides: Vec<(String, u64)> = hub["clusters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["symbols"].to_string(), c["lines"].as_u64().unwrap()))
        .collect();
    assert_eq!(sides.len(), 2, "{hub}");
    for (side, expected) in [("Left", 7), ("Right", 7)] {
        assert!(
            sides
                .iter()
                .any(|(s, lines)| s.contains(side) && *lines == expected),
            "{side}: {hub}"
        );
    }
    let overlap = &analyze("src/overlap.rs", &page).unwrap()["files"]["items"][0];
    let outer = overlap["clusters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["symbols"].to_string().contains("outer"))
        .unwrap_or_else(|| panic!("outer cluster: {overlap}"));
    assert_eq!(
        outer["lines"], 6,
        "shared boundary line counts once: {overlap}"
    );

    // Flat files classify as cohesive; prose-only files carry no production symbols.
    let flat = analyze("src/flat.rs", &page).unwrap();
    assert_eq!(flat["files"]["items"][0]["classification"], "cohesive");
    assert!(flat["files"]["items"][0]["clusters"]
        .as_array()
        .unwrap()
        .is_empty());
    let docs = analyze("docs/notes.md", &page).unwrap();
    assert_eq!(docs["summary"]["files_analyzed"], 0);
    assert_eq!(docs["files"]["total"], 0);

    // Unindexed targets fail closed.
    let err = analyze("src/missing.rs", &page).unwrap_err().to_string();
    assert!(err.contains("PATH_NOT_INDEXED"), "{err}");

    // Workspace targets list only non-cohesive files, deterministically ordered and paged.
    let all = analyze("", &page).unwrap();
    assert!(all["summary"]["files_analyzed"].as_u64() >= Some(4));
    assert_eq!(all["summary"]["multi_domain"], 8);
    assert!(all["summary"]["cohesive"].as_u64() >= Some(1));
    assert_eq!(all, analyze("", &page).unwrap());
    let first = analyze("", &options(1)).unwrap();
    assert_eq!(first["files"]["total"], 8);
    assert_eq!(first["files"]["has_more"], true);
    assert_eq!(first["files"]["items"][0], all["files"]["items"][0]);
    let second = analyze(
        "",
        &QueryOptions {
            offset: 1,
            generation: first["generation"].as_str().map(str::to_owned),
            ..options(1)
        },
    )
    .unwrap();
    assert_eq!(second["files"]["items"][0], all["files"]["items"][1]);
}

fn assert_perf_unavailable_and_omitted(card: &acdd_index::db::analyze::score::Scorecard) {
    use acdd_index::db::analyze::score::{AxisCoverage, ScoreAxisId};
    let perf = card.axes.iter().find(|a| a.id == ScoreAxisId::Performance).unwrap();
    assert_eq!((perf.coverage, perf.score, perf.density), (AxisCoverage::Unavailable, 0.0, 0.0));
    assert!(perf.coverage_note.as_deref().is_some_and(|n| n.contains("PERF-*")));
    let (wsum, wtot) = card
        .axes
        .iter()
        .filter(|a| a.coverage != AxisCoverage::Unavailable)
        .fold((0.0, 0.0), |(s, w), a| (s + a.score * a.weight, w + a.weight));
    assert!((wtot - 0.90).abs() < 1e-9, "expected Performance weight 0.10 omitted, got {wtot}");
    assert_eq!(card.overall_score, ((wsum / wtot) * 100.0).round() / 100.0);
}

#[test]
fn analyze_score_contract_matrix() {
    use acdd_index::db::analyze::score::{AxisCoverage, ScoreAxisId, ScoreGrade, Scorecard};

    // 1. Empty workspace (indexed empty root, zero files/symbols/callables) -> non-NaN, zero hotspots.
    let empty_w = Workspace::new();
    empty_w.build();
    let empty_conn = empty_w.open();
    let run_score = |conn: &rusqlite::Connection, limit: usize, root: Option<&std::path::Path>| {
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
    assert_perf_unavailable_and_omitted(&empty);
    let dis_lint: acdd_lint::ArchitectureConfig = serde_yaml::from_str("rules:\n  - { id: PERF-OFF, enabled: false, kind: ast_pattern, from: { paths: [\"src/**\"], languages: [\"rust\"] }, ast_pattern: \"x()\", message: \"off\" }\n").unwrap();
    let dis_card: Scorecard = serde_json::from_value(analyze_with_mode(&empty_conn, &AnalyzeRequest { mode: AnalyzeMode::Score, target: "", to: None, include_cycles: None, page: &options(10), root: None, base: None, policy: None, lint: Some(&dis_lint) }).unwrap()).unwrap();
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
        "See [missing](./does_not_exist.md).\n\n```acdd-rule\nid: PERF-DOC-CLEAN\nseverity: warn\nkind: ast_pattern\nfrom: { paths: [\"src/**\"], languages: [\"rust\"] }\nast_pattern: \"never_matches_anything()\"\nmessage: \"clean\"\n```\n",
    );
    cls_ws.build();
    let cls_conn = cls_ws.open();
    let doc_perf: Scorecard = serde_json::from_value(run_score(&cls_conn, 10, Some(cls_ws.root()))).unwrap();
    let doc_perf_axis = doc_perf.axes.iter().find(|a| a.id == ScoreAxisId::Performance).unwrap();
    assert_eq!((doc_perf_axis.coverage, doc_perf_axis.score), (AxisCoverage::Full, 100.0));
    let cls_lint: acdd_lint::ArchitectureConfig = serde_yaml::from_str(
        r#"rules:
  - id: PERF-CHECK-RULE
    severity: warn
    kind: ast_pattern
    from: { paths: ["src/**"], languages: ["rust"] }
    ast_pattern: "t_perf()"
    message: "perf"
  - id: TEST-CHECK-RULE
    severity: warn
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
    kind: ast_pattern
    from: { paths: ["src/**"], languages: ["rust"] }
    ast_pattern: "t_custom()"
    message: "custom"
"#,
    )
    .unwrap();
    let cls_card: Scorecard = serde_json::from_value(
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
        .unwrap(),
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
    assert_perf_unavailable_and_omitted(&full);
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
    let score_ws = |ws: &Workspace| -> Scorecard {
        let c = ws.open();
        serde_json::from_value(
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
            .unwrap(),
        )
        .unwrap()
    };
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
