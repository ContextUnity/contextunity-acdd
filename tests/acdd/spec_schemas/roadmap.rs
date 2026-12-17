//! `acdd.yaml` `roadmap:` display config, ANSI color, and schema filter seam tests (AC-08).

use acdd_core::config::load_adapter;
use acdd_core::fs::ScopedTempDir;
use acdd_spec::overlay::NoopRuntimeOverlay;
use acdd_spec::roadmap::{build_roadmap, RoadmapConfig};
use acdd_spec::types::RoadmapReq;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MILESTONE_FRONT: &str = "doc_type: milestone\n";

fn write_files(root: &Path, files: &[(&str, &str)]) {
    for (rel, content) in files {
        let abs = root.join(rel);
        if let Some(parent) = abs.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(abs, content).unwrap();
    }
}

/// Spec markdown: frontmatter (`extra` is pre-formatted `key: value\n` lines) followed by `body`.
fn spec_md(id: &str, title: &str, status: &str, extra: &str, body: &str) -> String {
    format!("---\nid: {id}\ntitle: {title}\nstatus: {status}\n{extra}---\n{body}")
}

fn task_md(task_ref: &str, target: &str, scope: &str, extra: &str) -> String {
    format!("### task: {task_ref}\n```yaml\ntarget: {target}\nscope: [{scope}]\n{extra}```\n")
}

fn memory_md(id: &str, title: &str, rule: &str, statement: &str) -> String {
    format!(
        "---\nid: {id}\ntitle: {title}\nspec: memories\nstatus: active\nowners: [src/**]\n---\n### rule: {rule}\n```yaml\nscope: [src/**]\nstatement: {statement}\nevidence: [\"1\"]\n```\n"
    )
}

fn run_acdd_roadmap(root: &Path, args: &[&str], no_color: Option<&str>) -> Output {
    if no_color.is_none() && std::env::var_os("NO_COLOR").is_none() {
        let mut full_args = Vec::with_capacity(args.len() + 1);
        full_args.push("roadmap");
        full_args.extend_from_slice(args);
        return crate::common::cli::run_acdd_with_root("--root", root, &full_args);
    }
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_acdd"));
    crate::common::isolate_acdd_env(&mut cmd);
    cmd.arg("--root").arg(root).arg("roadmap").args(args);
    match no_color {
        Some(val) => {
            cmd.env("NO_COLOR", val);
        }
        None => {
            cmd.env_remove("NO_COLOR");
        }
    }
    cmd.output().expect("execute acdd roadmap")
}

/// Successful `acdd roadmap <args> --color never` markdown stdout.
fn roadmap_md(root: &Path, args: &[&str]) -> String {
    let mut full = args.to_vec();
    full.extend_from_slice(&["--color", "never"]);
    let out = run_acdd_roadmap(root, &full, None);
    assert!(out.status.success(), "roadmap {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Successful `acdd -C <wt> roadmap <extra> --color never --format json` payload.
fn roadmap_json(wt: &Path, extra: &[&str]) -> Value {
    let mut args = vec!["roadmap"];
    args.extend_from_slice(extra);
    args.extend_from_slice(&["--color", "never", "--format", "json"]);
    let out = crate::common::cli::run_acdd_with_root("-C", wt, &args);
    assert!(
        out.status.success(),
        "roadmap {extra:?} from {} failed: {}",
        wt.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("valid roadmap json");
    parsed.get("Roadmap").cloned().unwrap_or(parsed)
}

fn wave_specs(payload: &Value) -> impl Iterator<Item = &Value> {
    payload["waves"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|w| w["specs"].as_array().into_iter().flatten())
}

fn payload_warnings(payload: &Value) -> Vec<&str> {
    payload["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

fn in_progress_worktrees(payload: &Value) -> Vec<String> {
    payload["in_progress"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e["worktree"].as_str().map(str::to_owned))
        .collect()
}

fn grouped_worktrees(grouped: &Value) -> Vec<String> {
    grouped["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|g| g["specs"].as_array().into_iter().flatten())
        .filter_map(|e| e["worktree"].as_str().map(str::to_owned))
        .collect()
}

fn commit_path(repo: &Path, rel: &str, message: &str) {
    crate::acdd::support::git_cmd(repo, &["add", rel]);
    crate::acdd::support::git_cmd(repo, &["commit", "-m", message]);
}

fn set_cfg(checkout: &Path, cfg: &str) {
    fs::write(checkout.join("acdd.yaml"), cfg).unwrap();
}

const AC08_CFG: &str = "\
preset: full
roots: [src]
specs:
  milestones:
    base: contract
    path: docs/milestones
    prefixes: [AC]
    roadmap: true
    fields:
      priority: { type: string, enum: [high, low] }
      services: { type: array, items: { type: string } }
      tags: { type: array, items: { type: string } }
  memories:
    base: memory
    path: docs/memories
  research:
    base: contract
    path: docs/research
    prefixes: [RES]
    roadmap: false
    fields:
      priority: { type: string, enum: [high, low] }
      tags: { type: array, items: { type: string } }
roadmap:
  badges: [services, priority, readiness]
  group_by: wave
  color: always
";

/// Primary checkout with visible milestones, a hidden memory/research collection, and a frontmatter override.
fn ac08_fixture() -> ScopedTempDir {
    let dir = ScopedTempDir::create("acdd_roadmap_ac08").unwrap();
    write_files(
        dir.path(),
        &[
            ("acdd.yaml", AC08_CFG),
            (
                "docs/milestones/AC-001-auth.md",
                &spec_md(
                    "AC-001",
                    "Auth Gateway",
                    "planned",
                    "priority: high\nservices: [auth, billing]\ntags: [security]\n",
                    &task_md(
                        "T-01",
                        "Build auth gateway",
                        "src/auth/**",
                        "tags: [default]\n",
                    ),
                ),
            ),
            (
                "docs/milestones/AC-002-cli.md",
                &spec_md(
                    "AC-002",
                    "CLI Polish",
                    "planned",
                    "priority: low\nservices: [cli]\ndepends_on: [AC-001]\n",
                    &task_md("T-01", "Polish CLI", "src/cli/**", "tags: [backend]\n"),
                ),
            ),
            (
                "docs/memories/MEM-001-rule.md",
                &memory_md("MEM-001", "Auth Scope Rule", "R-001", "Keep auth isolated"),
            ),
            (
                "docs/research/RES-001-probe.md",
                &spec_md(
                    "RES-001",
                    "Security Probe",
                    "planned",
                    "priority: high\ntags: [security]\n",
                    &task_md("T-01", "Probe auth", "src/probe/**", ""),
                ),
            ),
            (
                "docs/milestones/MEM-002-override.md",
                &memory_md(
                    "MEM-002",
                    "Frontmatter Spec Override Rule",
                    "R-002",
                    "'Frontmatter spec overrides owning collection roadmap: true'",
                ),
            ),
        ],
    );
    dir
}

#[test]
fn roadmap_display_config_api_hides_roadmap_false_specs_and_renders_badges() {
    let dir = ac08_fixture();
    let root = dir.path();

    // Direct acdd-spec API verifies roadmap: false hiding, badges, and group_by.
    let adapter = load_adapter(root, None).unwrap();
    let linked = BTreeMap::new();
    let cfg = RoadmapConfig {
        workspace_root: root,
        worktree: root,
        spec_collections: &adapter.specs,
        linked_workspaces: &linked,
    };
    let default_resp = build_roadmap(
        &cfg,
        &NoopRuntimeOverlay,
        RoadmapReq {
            badges: adapter.roadmap.badges.clone(),
            group_by: adapter.roadmap.group_by.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(default_resp.waves.len(), 2);
    assert_eq!(default_resp.waves[0].specs[0].spec_id, "AC-001");
    assert!(
        default_resp.waves[0].specs[0].parallel_safe,
        "hidden roadmap: false MEM-001 must not cause false scope overlaps"
    );
    assert_eq!(default_resp.waves[1].specs[0].spec_id, "AC-002");
    assert_eq!(
        default_resp.waves[0].specs[0]
            .badges
            .iter()
            .map(|b| (b.name.as_str(), b.value.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("services", "auth, billing"),
            ("priority", "high"),
            ("readiness", "ready"),
        ]
    );
    assert_eq!(
        default_resp.waves[1].specs[0]
            .badges
            .last()
            .map(|b| b.value.as_str()),
        Some("blocked")
    );
}

#[test]
fn roadmap_display_config_cli_default_listing_and_color_precedence() {
    let dir = ac08_fixture();
    let root = dir.path();

    let default_cli = run_acdd_roadmap(root, &[], None);
    assert!(default_cli.status.success(), "{:?}", default_cli);
    let default_md = String::from_utf8_lossy(&default_cli.stdout);
    assert!(default_md.contains("AC-001"));
    assert!(default_md.contains("AC-002"));
    assert!(
        !default_md.contains("MEM-001"),
        "memory spec must hide by default: {default_md}"
    );
    assert!(
        !default_md.contains("MEM-002"),
        "frontmatter spec: memories inside roadmap: true dir must hide by default: {default_md}"
    );
    assert!(
        !default_md.contains("RES-001"),
        "roadmap: false research spec must hide by default: {default_md}"
    );
    assert!(default_md.contains("[services: auth, billing]"));
    assert!(default_md.contains("[priority: high]"));
    assert!(default_md.contains("[readiness: ready]"));
    assert!(
        default_md.contains('\x1b'),
        "roadmap.color: always must emit ANSI without NO_COLOR"
    );

    let no_color_cli = run_acdd_roadmap(root, &[], Some("1"));
    assert!(no_color_cli.status.success());
    let no_color_md = String::from_utf8_lossy(&no_color_cli.stdout);
    assert!(
        !no_color_md.contains('\x1b'),
        "NO_COLOR=1 must suppress all ANSI escapes even under roadmap.color: always: {no_color_md}"
    );

    let color_never_cli = run_acdd_roadmap(root, &["--color", "never"], None);
    assert!(color_never_cli.status.success());
    assert!(
        !String::from_utf8_lossy(&color_never_cli.stdout).contains('\x1b'),
        "--color=never must emit zero ANSI escapes"
    );

    let color_always_over_no_color = run_acdd_roadmap(root, &["--color", "always"], Some("1"));
    assert!(color_always_over_no_color.status.success());
    assert!(
        String::from_utf8_lossy(&color_always_over_no_color.stdout).contains('\x1b'),
        "CLI --color=always must override NO_COLOR=1"
    );
}

#[test]
fn roadmap_display_config_cli_all_spec_and_drilldown_visibility() {
    let dir = ac08_fixture();
    let root = dir.path();

    let all_md = roadmap_md(root, &["--all"]);
    assert!(all_md.contains("MEM-001"));
    assert!(all_md.contains("MEM-002"));
    assert!(all_md.contains("RES-001"));

    let ms_md = roadmap_md(root, &["--spec", "milestones"]);
    assert!(ms_md.contains("AC-001"));
    assert!(ms_md.contains("parallel-safe"));
    assert!(
        !ms_md.contains("scope overlap"),
        "--spec milestones must not emit false scope overlaps: {ms_md}"
    );
    assert!(
        !ms_md.contains("MEM-001"),
        "--spec milestones must not leak hidden MEM-001 overlap: {ms_md}"
    );
    assert!(
        !ms_md.contains("MEM-002"),
        "--spec milestones must exclude frontmatter spec: memories override: {ms_md}"
    );

    let mems_md = roadmap_md(root, &["--spec", "memories"]);
    assert!(
        mems_md.contains("MEM-001"),
        "--spec memories must include MEM-001: {mems_md}"
    );
    assert!(
        mems_md.contains("MEM-002"),
        "--spec memories must include frontmatter spec: memories override MEM-002: {mems_md}"
    );
    assert!(!mems_md.contains("**AC-001**"));

    let grouped_spec_md = roadmap_md(root, &["--all", "--group-by", "spec"]);
    let memories_section = grouped_spec_md
        .split("## spec: memories")
        .nth(1)
        .and_then(|rest| rest.split("\n## spec: ").next())
        .expect("expected ## spec: memories section");
    assert!(
        memories_section.contains("MEM-001"),
        "MEM-001 must group under ## spec: memories: {grouped_spec_md}"
    );
    assert!(
        memories_section.contains("MEM-002"),
        "MEM-002 must group under ## spec: memories: {grouped_spec_md}"
    );

    let res_md = roadmap_md(root, &["--spec", "research"]);
    assert!(res_md.contains("RES-001"));
    assert!(res_md.contains("parallel-safe"));
    assert!(!res_md.contains("AC-001"));
    assert!(
        !res_md.contains("MEM-001"),
        "--spec research must not leak hidden MEM-001 overlap: {res_md}"
    );
    assert!(
        !res_md.contains("MEM-002"),
        "--spec research must not leak hidden MEM-002 overlap: {res_md}"
    );

    let ac001_md = roadmap_md(root, &["AC-001"]);
    assert!(ac001_md.contains("# AC-001"));
    assert!(
        !ac001_md.contains("MEM-001"),
        "AC-001 detail must not leak hidden MEM-001 overlap: {ac001_md}"
    );
    assert!(
        !ac001_md.contains("MEM-002"),
        "AC-001 detail must not leak hidden MEM-002 overlap: {ac001_md}"
    );

    assert!(roadmap_md(root, &["MEM-001"]).contains("# MEM-001"));
}

#[test]
fn roadmap_display_config_cli_field_tag_group_filters_and_json() {
    let dir = ac08_fixture();
    let root = dir.path();

    let field_md = roadmap_md(
        root,
        &["--field", "priority=high", "--field", "services=auth"],
    );
    assert!(field_md.contains("AC-001"));
    assert!(!field_md.contains("AC-002"));
    assert!(!field_md.contains("RES-001"));

    // --field status=... matches displayed roadmap status badge consistently (AC-001 is ready, not planned).
    let status_ready_md = roadmap_md(root, &["--field", "status=ready"]);
    assert!(
        status_ready_md.contains("AC-001"),
        "--field status=ready must include ready AC-001: {status_ready_md}"
    );
    let status_planned_md = roadmap_md(root, &["--field", "status=planned"]);
    assert!(
        !status_planned_md.contains("**AC-001**"),
        "--field status=planned must not match ready AC-001: {status_planned_md}"
    );

    let tag_md = roadmap_md(root, &["--tag", "backend"]);
    assert!(tag_md.contains("**AC-002**"));
    assert!(!tag_md.contains("**AC-001**"));

    let fm_tag_md = roadmap_md(root, &["--tag", "security", "--all"]);
    assert!(fm_tag_md.contains("**AC-001**"));
    assert!(fm_tag_md.contains("**RES-001**"));
    assert!(!fm_tag_md.contains("**AC-002**"));

    let grouped_md = roadmap_md(root, &["--group-by", "priority"]);
    assert!(grouped_md.contains("## priority: high"));
    assert!(grouped_md.contains("## priority: low"));
    assert!(grouped_md.contains("[priority: high]"));

    // Invalid --field syntax fails closed, and JSON format remains ANSI-free with badges + groups.
    let bad_field = run_acdd_roadmap(root, &["--field", "priority"], None);
    assert!(!bad_field.status.success());

    let json_out = crate::common::cli::run_acdd_with_root(
        "--root",
        root,
        &[
            "--format",
            "json",
            "roadmap",
            "--group-by",
            "priority",
            "--all",
        ],
    );
    assert!(json_out.status.success());
    let json_str = String::from_utf8_lossy(&json_out.stdout);
    assert!(!json_str.contains('\x1b'));
    let parsed: Value = serde_json::from_str(&json_str).unwrap();
    let payload = parsed.get("Roadmap").unwrap_or(&parsed);
    assert_eq!(payload["group_by"], "priority");
    assert!(payload["groups"].as_array().is_some_and(|g| g.len() >= 2));

    assert!(
        !root.join(".acdd/state.sqlite").exists(),
        "roadmap must stay read-only without creating state.sqlite"
    );
}

/// Two-checkout linked worktree fixture:
/// - migrated worktree resolves short prefix (`AC-009` -> `AC-009-long-stored-milestone`) structurally
///   while primary still has legacy top-level `architecture:`,
/// - divergent milestone `AC-009` and unrelated divergent archive `AR-003` across checkouts,
/// - primary-only `PRI-777-hidden-sibling` under its own `roadmap: false` collection (`private_specs`).
struct LinkedFx {
    dir: ScopedTempDir,
    _wt_dir: ScopedTempDir,
    wt: PathBuf,
}

fn linked_fixture() -> LinkedFx {
    let dir = ac08_fixture();
    let root = dir.path();
    crate::acdd::support::init_git_repo_on_branch(root, "main");
    let wt_dir = ScopedTempDir::create("acdd-roadmap-linked-wt").unwrap();
    let wt = wt_dir.path().join("migrated-wt");
    crate::acdd::support::git_cmd(
        root,
        &[
            "worktree",
            "add",
            "-b",
            "migrated-branch",
            wt.to_str().unwrap(),
        ],
    );
    // Long-ID milestone in both checkouts with divergent status (planned in primary, active in migrated)
    // plus an unrelated divergent archived spec (`AR-003`) to verify positional drill-down warning scoping.
    let ac009 = |status: &str| {
        spec_md(
            "AC-009-long-stored-milestone",
            "Long Stored Milestone",
            status,
            MILESTONE_FRONT,
            &task_md("long-task-alpha", "Long Task Alpha", "src/alpha.rs", ""),
        )
    };
    let ac009_rel = "docs/milestones/AC-009-long-stored-milestone.md";
    fs::write(root.join(ac009_rel), ac009("planned")).unwrap();
    fs::write(wt.join(ac009_rel), ac009("active")).unwrap();
    let ar003_rel = "docs/milestones/archive/AR-003-unrelated.md";
    for (checkout, title, message) in [
        (root, "Unrelated Primary", "archive AR-003 primary"),
        (
            wt.as_path(),
            "Unrelated Migrated",
            "archive AR-003 migrated",
        ),
    ] {
        fs::create_dir_all(checkout.join("docs/milestones/archive")).unwrap();
        fs::write(
            checkout.join(ar003_rel),
            spec_md("AR-003-unrelated", title, "completed", MILESTONE_FRONT, ""),
        )
        .unwrap();
        commit_path(checkout, ar003_rel, message);
    }
    // Primary-only spec under primary's own `roadmap: false` collection (`private_specs`) alongside legacy `architecture:`.
    fs::create_dir_all(root.join("docs/private_specs")).unwrap();
    fs::write(
        root.join("docs/private_specs/PRI-777-hidden-sibling.md"),
        spec_md(
            "PRI-777-hidden-sibling",
            "Hidden Sibling Spec",
            "planned",
            MILESTONE_FRONT,
            &task_md("sibling-task", "Sibling Task", "src/sibling.rs", ""),
        ),
    )
    .unwrap();
    // Insert `private_specs` (`roadmap: false`) under `specs:` cleanly and append top-level `architecture:`.
    let primary_cfg_with_sibling_col = AC08_CFG.replace(
        "specs:\n",
        "specs:\n  private_specs:\n    path: docs/private_specs\n    base: contract\n    prefixes: [PRI]\n    roadmap: false\n",
    ) + "\narchitecture:\n  zones:\n    legacy: [\"src/**\"]\n";
    set_cfg(root, &primary_cfg_with_sibling_col);
    // The primary also keeps a pre-migration lint file (removed `design_depth:` key).
    write_files(
        root,
        &[(
            ".acdd/lint/legacy.yaml",
            "design_depth:\n  invariant: INV-LEGACY\n",
        )],
    );
    LinkedFx {
        dir,
        _wt_dir: wt_dir,
        wt,
    }
}

#[test]
fn roadmap_linked_worktree_drilldown_resolves_short_prefix_and_scopes_divergence_warnings() {
    let fx = linked_fixture();

    let legacy_out = crate::common::cli::run_acdd_with_root(
        "-C",
        fx.dir.path(),
        &["roadmap", "AC-001", "--color", "never", "--format", "json"],
    );
    assert!(
        !legacy_out.status.success(),
        "primary checkout with legacy inline architecture: must still fail closed"
    );

    // Positional drill-down resolves `AC-009` -> `AC-009-long-stored-milestone`, keeps own-spec divergence,
    // and excludes unrelated divergent archive `AR-003-unrelated`.
    let migrated_payload = roadmap_json(&fx.wt, &["AC-009"]);
    let drill_warnings = payload_warnings(&migrated_payload);
    assert!(
        drill_warnings
            .iter()
            .any(|w| w.contains("AC-009-long-stored-milestone")),
        "positional drill-down must keep own-spec divergence warning: {drill_warnings:?}"
    );
    assert!(
        drill_warnings.iter().all(|w| !w.contains("AR-003-unrelated")),
        "positional drill-down must exclude unrelated divergent archive warnings: {drill_warnings:?}"
    );
    let ac009_entry = wave_specs(&migrated_payload)
        .find(|s| s["spec_id"] == "AC-009-long-stored-milestone")
        .expect("short prefix AC-009 must resolve structurally to AC-009-long-stored-milestone");
    assert_eq!(
        ac009_entry["tasks"][0]["task_ref"], "long-task-alpha",
        "resolved AC-009 entry must include its task identity structurally: {ac009_entry}"
    );
}

#[test]
fn roadmap_linked_worktree_uses_own_roadmap_false_collection_visibility() {
    let fx = linked_fixture();

    // Default migrated roadmap hides sibling-only `roadmap: false` (`PRI-777-hidden-sibling`) while
    // keeping overview divergence warnings (including `AR-003-unrelated`).
    let default_wt_payload = roadmap_json(&fx.wt, &[]);
    let default_wt_ids: Vec<&str> = wave_specs(&default_wt_payload)
        .filter_map(|s| s["spec_id"].as_str())
        .collect();
    assert!(
        !default_wt_ids.contains(&"PRI-777-hidden-sibling"),
        "sibling-only roadmap: false collection must be hidden by default: {default_wt_ids:?}"
    );
    let overview_warnings = payload_warnings(&default_wt_payload);
    assert!(
        overview_warnings
            .iter()
            .any(|w| w.contains("AR-003-unrelated")),
        "overview roadmap must retain cross-worktree divergence warnings: {overview_warnings:?}"
    );

    // `--all` and `--spec private_specs` both surface `PRI-777-hidden-sibling` using sibling's own collection.
    for extra_args in [&["--all"][..], &["--spec", "private_specs"][..]] {
        let sibling_col_payload = roadmap_json(&fx.wt, extra_args);
        let pri777_entry = wave_specs(&sibling_col_payload)
            .find(|s| s["spec_id"] == "PRI-777-hidden-sibling")
            .unwrap_or_else(|| {
                panic!("PRI-777-hidden-sibling must appear under {extra_args:?}: {sibling_col_payload}")
            });
        assert_eq!(pri777_entry["spec"], "private_specs");
    }
}

#[test]
fn roadmap_linked_worktree_fails_closed_on_unrelated_unknown_primary_key() {
    let fx = linked_fixture();

    // Unrelated unknown key (`roadmp: false`) in primary checkout must fail closed from migrated worktree.
    set_cfg(fx.dir.path(), &format!("{AC08_CFG}\nroadmp: false\n"));
    let bad_sibling_out = crate::common::cli::run_acdd_with_root(
        "-C",
        &fx.wt,
        &["roadmap", "AC-009", "--color", "never", "--format", "json"],
    );
    assert!(
        !bad_sibling_out.status.success(),
        "unrelated unknown key `roadmp: false` in sibling checkout must fail closed"
    );
}

const STRICT_CFG: &str = "\
preset: full
roots: [src]
specs:
  milestones:
    base: contract
    path: docs/milestones
    prefixes: [AC]
    roadmap: true
";

fn hidden_cfg() -> String {
    STRICT_CFG.replace("roadmap: true", "roadmap: false")
}

fn custom_field_cfg() -> String {
    format!("{STRICT_CFG}    fields:\n      priority: {{ type: string, enum: [high, low] }}\n")
}

fn shared_task() -> String {
    task_md("shared-task", "Shared Task", "src/lib.rs", "")
}

/// Starts run `name` for `AC-901-shared` from checkout `cwd`.
fn start_run(cwd: &Path, name: &str, extra: &[&str]) {
    let mut args = vec!["start", "docs/milestones/AC-901-shared.md"];
    args.extend_from_slice(extra);
    args.extend_from_slice(&["--name", name]);
    let out = crate::common::cli::run_acdd_with_root("-C", cwd, &args);
    assert!(
        out.status.success(),
        "start {name} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Default roadmap from `wt` must show exactly the `b-visible` run.
fn assert_only_b_visible(wt: &Path, ctx: &str) {
    let runs = in_progress_worktrees(&roadmap_json(wt, &[]));
    assert_eq!(
        runs.len(),
        1,
        "{ctx}: default roadmap from {} must show only b-visible: {runs:?}",
        wt.display()
    );
    assert!(
        runs[0].ends_with("b-visible"),
        "{ctx}: default roadmap from {} must return b-visible, got {runs:?}",
        wt.display()
    );
}

/// Two active runs for the same `AC-901-shared` milestone in separate managed worktrees:
/// `a-hidden` sets `roadmap: false` while `b-visible` keeps `roadmap: true`.
struct RunsFx {
    dir: ScopedTempDir,
    wt_a: PathBuf,
    wt_b: PathBuf,
}

impl RunsFx {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    /// `wt_b` additionally declares the custom `priority` field and a `priority: high` visible milestone.
    fn with_visible_priority_sibling(self) -> Self {
        set_cfg(&self.wt_b, &custom_field_cfg());
        fs::write(
            self.wt_b.join("docs/milestones/AC-901-shared.md"),
            spec_md(
                "AC-901-shared",
                "Visible Sibling Milestone",
                "planned",
                "doc_type: milestone\npriority: high\n",
                &shared_task(),
            ),
        )
        .unwrap();
        self
    }

    /// Replaces `a-hidden`'s recorded worktree directory with a symlink to `b-visible` (unix only).
    fn symlink_a_to_b(&self) {
        #[cfg(unix)]
        {
            fs::remove_dir_all(&self.wt_a).unwrap();
            std::os::unix::fs::symlink(&self.wt_b, &self.wt_a).unwrap();
        }
    }
}

fn runs_fixture() -> RunsFx {
    let dir = ScopedTempDir::create("acdd_roadmap_r5_isolation").unwrap();
    let root = dir.path();
    write_files(
        root,
        &[
            ("acdd.yaml", STRICT_CFG),
            (
                ".acdd/workflows/default.yaml",
                "\
version: 2
inherit: code
commands:
  build_check: \"true\"
  verify_all: \"true\"
  check_full_repo: \"true\"
  polish_check: \"true\"
",
            ),
            ("src/lib.rs", "pub fn ok() {}\n"),
            (
                "docs/milestones/AC-901-shared.md",
                &spec_md(
                    "AC-901-shared",
                    "Shared Active Milestone",
                    "planned",
                    "depends_on:\n  - AC-903-done\ndoc_type: milestone\n",
                    &shared_task(),
                ),
            ),
            (
                "docs/milestones/archive/AC-903-done.md",
                &spec_md(
                    "AC-903-done",
                    "Done Dependency",
                    "completed",
                    MILESTONE_FRONT,
                    "",
                ),
            ),
            (
                "docs/milestones/archive/AC-902-archive.md",
                &spec_md(
                    "AC-902-archive",
                    "Custom Field Archive",
                    "completed",
                    "doc_type: milestone\npriority: high\n",
                    "",
                ),
            ),
        ],
    );
    crate::acdd::support::init_git_repo_on_branch(root, "main");
    for run_name in ["a-hidden", "b-visible"] {
        start_run(root, run_name, &["--worktree"]);
    }
    let wt_a = root.join(".worktrees/a-hidden");
    let wt_b = root.join(".worktrees/b-visible");
    set_cfg(&wt_a, &hidden_cfg());
    RunsFx { dir, wt_a, wt_b }
}

#[test]
fn roadmap_hidden_run_visibility_and_dependency_status_ignore_foreign_lint() {
    let fx = runs_fixture();
    let (root, wt_a, wt_b) = (fx.root(), &fx.wt_a, &fx.wt_b);

    for wt in [wt_a, wt_b] {
        assert_only_b_visible(wt, "hidden-run");
    }
    for extra in [&["--all"][..], &["--spec", "milestones"][..]] {
        let runs = in_progress_worktrees(&roadmap_json(wt_a, extra));
        assert_eq!(
            runs.len(),
            2,
            "roadmap {extra:?} from a-hidden must return both active runs: {runs:?}"
        );
    }

    // The primary checkout keeps a pre-migration lint file (removed `design_depth:` key). Roadmap and
    // state dependency reads never load another checkout's lint configuration, so the active run's
    // dependency keeps its real status with no lint error.
    write_files(
        root,
        &[(
            ".acdd/lint/legacy.yaml",
            "design_depth:\n  invariant: INV-LEGACY\n",
        )],
    );
    let payload = roadmap_json(wt_b, &[]);
    let deps: Vec<Value> = ["waves", "in_progress"]
        .into_iter()
        .flat_map(|key| payload[key].as_array().into_iter().flatten())
        .flat_map(|w| {
            w["specs"]
                .as_array()
                .cloned()
                .unwrap_or_else(|| vec![w.clone()])
        })
        .filter(|s| s["spec_id"] == "AC-901-shared")
        .flat_map(|s| s["depends_on"].as_array().cloned().unwrap_or_default())
        .collect();
    assert!(
        !deps.is_empty()
            && deps
                .iter()
                .all(|d| d["status"] != "invalid" && d["satisfied"] == true),
        "active run dependency must keep its real status: {payload}"
    );
}

/// `wt_a` and `wt_b` share the exact same Git HEAD and `docs/milestones` path, but only `wt_b` declares
/// the custom `priority` field used by archived `AC-902-archive`. Querying from strict `wt_a` must not
/// poison `wt_b`'s archive parse.
#[test]
fn roadmap_archive_schema_registry_cache_is_isolated_per_checkout() {
    let fx = runs_fixture();
    set_cfg(&fx.wt_b, &custom_field_cfg());
    for wt in [&fx.wt_a, &fx.wt_b] {
        let payload = roadmap_json(wt, &["AC-902-archive", "--all"]);
        assert_eq!(
            payload["archived_count"].as_u64(),
            Some(2), // AC-902-archive plus the AC-903-done dependency
            "roadmap AC-902-archive --all from {} must discover archived spec via schema-isolated cache: {payload}",
            wt.display()
        );
    }
}

/// Unresolved active-run checkout isolation (#695): pointing `a-hidden`'s `specs.milestones` collection
/// path to an empty `docs/hidden` while its active run and file stay in place must never borrow
/// `b-visible`'s `SpecInfo`.
#[test]
fn roadmap_unresolved_active_run_never_borrows_sibling_spec_info() {
    let fx = runs_fixture();
    set_cfg(&fx.wt_b, &custom_field_cfg());
    fs::create_dir_all(fx.wt_a.join("docs/hidden")).unwrap();
    set_cfg(
        &fx.wt_a,
        &STRICT_CFG.replace("path: docs/milestones", "path: docs/hidden"),
    );
    for wt in [&fx.wt_a, &fx.wt_b] {
        assert_only_b_visible(wt, "a-hidden spec unresolved");
    }
}

/// Swapped linked checkout directories isolation (#700): swapping `wt_a` and `wt_b` on disk without
/// updating `.git/worktrees/*/gitdir` must never attribute `b-visible`'s spec metadata (`title`,
/// `priority: high`) to `a-hidden` in either default or priority-grouped roadmap JSON.
#[test]
fn roadmap_swapped_checkout_directories_never_attribute_sibling_metadata() {
    let fx = runs_fixture().with_visible_priority_sibling();
    let (root, wt_a, wt_b) = (fx.root(), &fx.wt_a, &fx.wt_b);
    let swap_tmp = root.join(".worktrees/swap-tmp");
    fs::rename(wt_a, &swap_tmp).unwrap();
    fs::rename(wt_b, wt_a).unwrap();
    fs::rename(&swap_tmp, wt_b).unwrap();
    for wt in [root, wt_a.as_path(), wt_b.as_path()] {
        let payload = roadmap_json(wt, &[]);
        let runs = in_progress_worktrees(&payload);
        assert!(
            !runs.iter().any(|w| w.ends_with("a-hidden")),
            "swapped checkouts from {} must never attribute b-visible to a-hidden: {payload}",
            wt.display()
        );
        let grouped = roadmap_json(wt, &["--group-by", "priority"]);
        assert!(
            !grouped_worktrees(&grouped)
                .iter()
                .any(|w| w.ends_with("a-hidden")),
            "grouped roadmap on swapped checkouts from {} must never attribute b-visible to a-hidden: {grouped}",
            wt.display()
        );
    }
}

/// Stale symlinked/aliased worktree isolation (#698): replacing `a-hidden`'s recorded worktree directory
/// with a symlink to `b-visible` while `a-hidden` has a distinct recorded branch must never emit an
/// entry or group borrowing `b-visible`'s metadata.
#[cfg(unix)]
#[test]
fn roadmap_symlinked_worktree_alias_never_borrows_sibling_metadata() {
    let fx = runs_fixture().with_visible_priority_sibling();
    fx.symlink_a_to_b();
    for wt in [&fx.wt_b, &fx.wt_a] {
        assert_only_b_visible(wt, "symlinked a-hidden -> b-visible");
        let grouped = roadmap_json(wt, &["--group-by", "priority"]);
        let grouped_runs = grouped_worktrees(&grouped);
        assert_eq!(
            grouped_runs.len(),
            1,
            "grouped roadmap from {} must show only b-visible: {grouped}",
            wt.display()
        );
        assert!(
            grouped_runs[0].ends_with("b-visible"),
            "grouped roadmap from {} must not borrow b-visible for a-hidden: {grouped}",
            wt.display()
        );
    }
}

/// Starts detached runs `det-alias` and `det-intact`, rewrites `b-visible`'s private `HEAD` to use a tab
/// separator (`ref:\trefs/heads/...`), detaches primary, and repoints `det-alias/.git` to `<primary>/.git`.
/// Returns `(det-alias path, primary git dir)`.
fn detached_alias_setup(fx: &RunsFx) -> (PathBuf, PathBuf) {
    let root = fx.root();
    let wt_det_alias = root.join(".worktrees/det-alias");
    let wt_det_intact = root.join(".worktrees/det-intact");
    for (wt_path, run_name) in [(&wt_det_alias, "det-alias"), (&wt_det_intact, "det-intact")] {
        crate::acdd::support::git_cmd(
            root,
            &["worktree", "add", "--detach", wt_path.to_str().unwrap()],
        );
        set_cfg(wt_path, &custom_field_cfg());
        start_run(wt_path, run_name, &[]);
    }

    let wt_b_git_dir = PathBuf::from(crate::acdd::support::git_cmd(
        &fx.wt_b,
        &["rev-parse", "--path-format=absolute", "--git-dir"],
    ));
    let orig_head = fs::read_to_string(wt_b_git_dir.join("HEAD")).unwrap();
    assert!(orig_head.starts_with("ref: refs/heads/"));
    fs::write(
        wt_b_git_dir.join("HEAD"),
        orig_head.replacen("ref: ", "ref:\t", 1),
    )
    .unwrap();

    crate::acdd::support::git_cmd(root, &["checkout", "--detach", "HEAD"]);
    let primary_git_dir = root.join(".git").canonicalize().unwrap();
    fs::write(
        wt_det_alias.join(".git"),
        format!("gitdir: {}\n", primary_git_dir.display()),
    )
    .unwrap();
    (wt_det_alias, primary_git_dir)
}

/// Adds a detached linked checkout `.worktrees/<src_name>` carrying one active milestone, then returns its path.
fn add_detached_sibling_spec(root: &Path, src_name: &str, spec_rel: &str, spec: &str) -> PathBuf {
    let src = root.join(".worktrees").join(src_name);
    crate::acdd::support::git_cmd(
        root,
        &["worktree", "add", "--detach", src.to_str().unwrap()],
    );
    fs::write(src.join(spec_rel), spec).unwrap();
    src
}

fn active_sibling_spec_md(id: &str, title: &str, task_ref: &str, target: &str) -> String {
    spec_md(
        id,
        title,
        "active",
        MILESTONE_FRONT,
        &task_md(task_ref, target, "src/lib.rs", ""),
    )
}

/// Spec must be discoverable from `root` either as a wave spec or an in-progress run.
fn assert_discoverable_from_root(root: &Path, spec_id: &str, what: &str) {
    let payload = roadmap_json(root, &[spec_id]);
    assert!(
        !payload["waves"].as_array().is_none_or(Vec::is_empty)
            || !payload["in_progress"].as_array().is_none_or(Vec::is_empty),
        "{what} must remain discoverable from root: {payload}"
    );
}

/// Detached linked common-dir alias rejection + valid Git coordinates (#701):
/// - A detached linked checkout whose `.git` file is repointed to `<primary>/.git` while primary is
///   detached must be omitted in both default and priority-grouped JSON.
/// - An intact detached checkout (moved to a `0xFF` Unix name) and a linked checkout whose private
///   `HEAD` uses `ref:\trefs/heads/...` must remain discoverable.
#[test]
fn roadmap_detached_common_dir_alias_is_rejected_while_valid_git_coordinates_stay_discoverable() {
    let fx = runs_fixture().with_visible_priority_sibling();
    let root = fx.root();
    // Unix non-UTF-8 (`0xFF`) moved detached checkout. macOS APFS rejects non-UTF-8 filenames with EILSEQ.
    // Canonical git helpers only take UTF-8 args, so the checkout is renamed on disk and Git repairs its
    // link records from inside it; this must precede both `symlink_a_to_b` and the alias repoint below
    // because `worktree repair` scans every registered worktree (on Git <=2.43 it rewrites a symlinked
    // worktree's target `.git` file).
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::ffi::OsStrExt;
        let wt_raw_src = add_detached_sibling_spec(
            root,
            "det-raw-src",
            "docs/milestones/AC-903-nonutf8.md",
            &active_sibling_spec_md(
                "AC-903-nonutf8",
                "Non-UTF8 Sibling Spec",
                "raw-task",
                "Raw Task",
            ),
        );
        let wt_raw_dst = root
            .join(".worktrees")
            .join(std::ffi::OsStr::from_bytes(b"det-raw-\xff"));
        fs::rename(&wt_raw_src, &wt_raw_dst).unwrap();
        crate::acdd::support::git_cmd(&wt_raw_dst, &["worktree", "repair", "."]);
    }
    fx.symlink_a_to_b();
    let _ = detached_alias_setup(&fx);

    // Moved 0xFF detached checkout remains discoverable from primary root.
    #[cfg(all(unix, not(target_os = "macos")))]
    assert_discoverable_from_root(root, "AC-903-nonutf8", "moved 0xFF detached checkout spec");

    let payload = roadmap_json(root, &[]);
    let runs = in_progress_worktrees(&payload);
    assert!(
        !runs.iter().any(|w| w.contains("det-alias")),
        "detached alias repointed to primary .git must be omitted: {payload}"
    );
    assert!(
        runs.iter().any(|w| w.contains("det-intact")),
        "intact detached checkout must remain discoverable: {payload}"
    );
    assert!(
        runs.iter().any(|w| w.ends_with("b-visible")),
        "tab-delimited HEAD checkout b-visible must remain discoverable: {payload}"
    );

    let grouped = roadmap_json(root, &["--group-by", "priority"]);
    let grouped_runs = grouped_worktrees(&grouped);
    assert!(
        !grouped_runs.iter().any(|w| w.contains("det-alias")),
        "grouped roadmap must omit detached alias repointed to primary .git: {grouped}"
    );
    assert!(
        grouped_runs.iter().any(|w| w.contains("det-intact")),
        "grouped roadmap must keep intact detached checkout: {grouped}"
    );
    assert!(
        grouped_runs.iter().any(|w| w.ends_with("b-visible")),
        "grouped roadmap must keep tab-delimited HEAD checkout b-visible: {grouped}"
    );
}

/// Symlinked `.git` alias rejection & trailing `\r` worktree discovery (#703).
#[cfg(unix)]
#[test]
fn roadmap_symlinked_git_alias_is_rejected_and_trailing_cr_worktree_is_discovered() {
    let fx = runs_fixture().with_visible_priority_sibling();
    fx.symlink_a_to_b();
    let root = fx.root();
    let (wt_det_alias, primary_git_dir) = detached_alias_setup(&fx);

    fs::remove_file(wt_det_alias.join(".git")).unwrap();
    std::os::unix::fs::symlink(&primary_git_dir, wt_det_alias.join(".git")).unwrap();

    let sym_payload = roadmap_json(root, &[]);
    let sym_runs = in_progress_worktrees(&sym_payload);
    assert!(
        !sym_runs.iter().any(|w| w.contains("det-alias")),
        "symlinked .git alias must be omitted from default roadmap: {sym_payload}"
    );
    assert!(
        sym_runs.iter().any(|w| w.contains("det-intact")),
        "intact detached checkout must remain visible with symlinked alias present: {sym_payload}"
    );
    for group_by in ["spec", "priority"] {
        let sym_grouped = roadmap_json(root, &["--group-by", group_by]);
        let sym_grouped_runs = grouped_worktrees(&sym_grouped);
        assert!(
            !sym_grouped_runs.iter().any(|w| w.contains("det-alias")),
            "--group-by {group_by} must omit symlinked .git alias: {sym_grouped}"
        );
        assert!(
            sym_grouped_runs.iter().any(|w| w.contains("det-intact")),
            "--group-by {group_by} must keep intact detached checkout: {sym_grouped}"
        );
    }

    let wt_cr_src = add_detached_sibling_spec(
        root,
        "det-cr-src",
        "docs/milestones/AC-904-cr.md",
        &active_sibling_spec_md(
            "AC-904-cr",
            "Trailing CR Sibling Spec",
            "cr-task",
            "CR Task",
        ),
    );
    let wt_cr_dst = root.join(".worktrees/det-cr-\r");
    crate::acdd::support::git_cmd(
        root,
        &[
            "worktree",
            "move",
            wt_cr_src.to_str().unwrap(),
            wt_cr_dst.to_str().unwrap(),
        ],
    );
    assert_discoverable_from_root(
        root,
        "AC-904-cr",
        "moved trailing-CR detached checkout spec",
    );
}

/// Roadmap discovery fails closed on the typed confinement signal only: a malformed manifest whose error text
/// mentions symlinks stays a warning, while a symlinked spec entry aborts the scan.
#[cfg(unix)]
#[test]
fn roadmap_fails_closed_on_typed_spec_confinement_not_message_text() {
    let dir = ScopedTempDir::create("acdd_roadmap_confinement").unwrap();
    let root = dir.path();
    let spec = |id: &str, status: &str| format!("---\nid: {id}\ntitle: T\nstatus: {status}\n---\n");
    write_files(
        root,
        &[
            (
                "acdd.yaml",
                "roots: [src]\nspecs:\n  milestones:\n    path: docs/milestones\n    prefixes: [AC]\n",
            ),
            ("docs/milestones/AC-001.md", &spec("AC-001", "planned")),
            ("docs/milestones/AC-002.md", &spec("AC-002", "symlink-confinement")),
        ],
    );
    let adapter = load_adapter(root, None).unwrap();
    let linked = BTreeMap::new();
    let cfg = RoadmapConfig {
        workspace_root: root,
        worktree: root,
        spec_collections: &adapter.specs,
        linked_workspaces: &linked,
    };
    let resp = build_roadmap(&cfg, &NoopRuntimeOverlay, RoadmapReq::default()).unwrap();
    assert!(
        resp.warnings
            .iter()
            .any(|w| w.contains("AC-002.md") && w.contains("symlink")),
        "{:?}",
        resp.warnings
    );
    std::os::unix::fs::symlink(
        root.join("docs/milestones/AC-001.md"),
        root.join("docs/milestones/AC-003.md"),
    )
    .unwrap();
    let err = build_roadmap(&cfg, &NoopRuntimeOverlay, RoadmapReq::default()).unwrap_err();
    assert_eq!(
        err.code,
        acdd_core::errors::ErrorCode::SpecSchemaInvalid,
        "{err}"
    );
    assert!(err.message.contains("AC-003.md"), "{err}");
}
