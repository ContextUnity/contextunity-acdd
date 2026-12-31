//! Pre-edit governance: source-side rule filtering, structural headroom, read-only lint counts,
//! bounded shield ordering, and canonical-owner cards in overview.

use crate::common::cli::run_cli_subprocess;
use crate::common::Workspace;
use acdd::format::{render_for_operation, DiscoveryKind, OperationKind, OutputFormat};
use acdd_code::reader::codemap::search::overview_with_options;
use acdd_code::reader::codemap::CodeMapReader;
use acdd_code::reader::governance::{preload_governance, Headroom};
use acdd_code::reader::shields::outline_pre_edit_shields;
use acdd_code::reader::{acdd_read_tool, ReadConfig, ReadRequest};
use acdd_code::store::reader::OverviewOptions;
use acdd_core::contracts::model::ReadMode;
use acdd_core::response::{QueryOptions, ResponsePolicy, SourceOptions};
use serde_json::json;

/// 48 long `from: core` rules overflow the shield byte cap; `R-TO-CORE` targets core only from its `to:` side and
/// `R-BOTH` from both sides. A multibyte zone name longer than the cap overflows the shield head.
fn governance_workspace(docs: bool) -> Workspace {
    let mut rules = format!(
        "zones:\n  core: [\"src/core/**\"]\n  ? {}\n  : [\"src/core/**\"]\n{}",
        "ядро".repeat(140),
        concat!(
            "settings:\n  syntax.file_prod_lines_exceeded:\n    enabled: true\n    max_file_prod_lines: 50\n",
            "  arch.design_depth.wide_directory:\n    enabled: true\n    max_entries: 10\n",
            "rules:\n",
            "  - id: R-TO-CORE\n    kind: forbid_dependency\n    from: { paths: [\"src/ui.rs\"] }\n    to: { zones: [core] }\n",
            "  - id: R-BOTH\n    kind: forbid_dependency\n    from: { zones: [core] }\n    to: { zones: [core] }\n",
            "  - id: OWN-CORE\n    kind: single_owner\n    to: { external_symbols: [\"walkdir\"] }\n",
            "    owner_paths: [\"src/core/**\"]\n    message: \"directory walks stay in core\"\n",
        )
    );
    for i in 0..48 {
        rules.push_str(&format!(
            "  - id: R-FROM-CORE-{i:02}-KEEP-CORE-FREE-OF-IO\n    severity: error\n    kind: forbid_dependency\n    from: {{ zones: [core] }}\n    to: {{ paths: [\"src/io.rs\"] }}\n"
        ));
    }
    let modules = format!("roots: [.]\nmodules:\n  code: true\n  docs: {docs}\n");
    // Three 351-byte invariant IDs beside `INV-CORE-PURE` overflow the room left for `inv=`.
    let mut arch = String::from(
        "# Core\n\n- INV-CORE-PURE: Core stays pure through [`core_api`](../src/core/lib.rs#L1).\n",
    );
    for tag in ['A', 'B', 'C'] {
        let id = format!("INV-LONG-{tag}-{}", "X".repeat(340));
        arch.push_str(&format!(
            "- {id}: Also [`core_api`](../src/core/lib.rs#L1).\n"
        ));
    }
    let ws = Workspace::with_files(&[
        ("acdd.yaml", modules.as_str()),
        (".acdd/lint/architecture.yaml", rules.as_str()),
        (
            "Cargo.toml",
            "[package]\nname = \"gov\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("src/lib.rs", "pub mod core;\npub mod io;\npub mod ui;\n"),
        ("src/core/mod.rs", "pub mod lib;\n"),
        (
            "src/core/lib.rs",
            "pub fn core_api() -> u32 {\n    1\n}\n\npub fn core_two() -> u32 {\n    crate::io::io_api()\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn api() {\n        assert_eq!(super::core_api(), 1);\n    }\n}\n",
        ),
        ("src/io.rs", "pub fn io_api() -> u32 { 3 }\n"),
        (
            "src/ui.rs",
            "pub fn render() -> u32 { crate::core::lib::core_api() }\n",
        ),
        ("util.rs", "pub fn util() -> u32 {\n    4\n}\n"),
        ("src/core/tests/helpers.rs", "pub fn helper() -> u32 {\n    2\n}\n"),
        ("src/core/shapes.pyi", "def shape() -> int: ...\n"),
        ("docs/arch.md", arch.as_str()),
    ]);
    ws.build();
    ws
}

#[test]
fn pre_edit_governance_filters_by_source_side_and_bounds_the_shield() {
    if let Some(root) = std::env::var_os(HOOK_PROBE_ROOT) {
        return hook_probe_child(std::path::Path::new(&root));
    }
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(20), 0, None, None).unwrap();
    let source = SourceOptions::resolve(&ResponsePolicy::default(), None, None, None, 0).unwrap();
    // (docs enabled, shield head before the rule tail): invariants come from indexed docs. Near the cap, `inv=` and
    // `zones=` keep their leading ids with a `+N` tail, leaving room for the rule marker.
    let long = |tag: char| format!("INV-LONG-{tag}-{}", "X".repeat(340));
    for (docs, head) in [
        (
            true,
            format!(
                "callers=1 | inv=INV-CORE-PURE,{},{} +1 | lines=7/50 | dir_entries=2/10 | zones=core +1",
                long('A'),
                long('B')
            ),
        ),
        (false, "callers=1 | lines=7/50 | dir_entries=2/10 | zones=core +1".to_owned()),
    ] {
        let ws = governance_workspace(docs);
        let root = ws.root();
        let adapter = acdd_core::config::load_adapter(root, None).unwrap();
        let lint = crate::common::lint_of(root, &adapter);
        let conn = acdd_code::store::reader::open(&ws.db(), root).unwrap();
        let file = "src/core/lib.rs".to_owned();
        let paths = [
            file.clone(),
            "util.rs".to_owned(),
            "docs/arch.md".to_owned(),
        ];

        // Only rules whose source side governs the file reach pre-edit surfaces, each once, with structural
        // headroom measured by the lint owners: the inline test module, test files, and stubs never count.
        let gov = preload_governance(&conn, Some(&lint), &paths, &[], true).unwrap();
        let summary = gov.cached_summary(&file).unwrap();
        // `OWN-CORE` governs through `owner_paths`; `R-TO-CORE` only targets core.
        assert_eq!(summary.arch_rules.len(), 50);
        assert!(!summary.arch_rules.iter().any(|r| r == "R-TO-CORE"));
        assert_eq!(
            summary.arch_rules.iter().filter(|r| *r == "R-BOTH").count(),
            1
        );
        assert_eq!(summary.prod_lines, Some(Headroom { used: 7, limit: 50 }));
        assert_eq!(summary.dir_entries, Some(Headroom { used: 2, limit: 10 }));
        assert_eq!(summary.lint, None);
        // A root-level source file counts the root directory entries; Markdown has no production headroom.
        let util = gov.cached_summary("util.rs").unwrap();
        assert_eq!(util.prod_lines, Some(Headroom { used: 3, limit: 50 }));
        assert_eq!(util.dir_entries, Some(Headroom { used: 2, limit: 10 }));
        let doc = gov.cached_summary("docs/arch.md").unwrap();
        assert_eq!((doc.prod_lines, doc.dir_entries), (None, None));

        let outline = |lint: &acdd_code::lint_contract::ArchitectureConfig| {
            let reader = CodeMapReader::open(&ws.db(), root).unwrap();
            let request = ReadRequest {
                path: Some(file.clone()),
                mode: ReadMode::Outline,
                include_hints: true,
                ..Default::default()
            };
            let config = ReadConfig {
                adapter: &adapter,
                lint,
            };
            acdd_read_tool(root, config, &request, &page, &source, Some(&reader), None).unwrap()
        };
        // Sidecar reports and the index with its WAL, shared-memory, and rollback journals, byte for byte: outline
        // reads never evaluate or write lint.
        let snapshot = || {
            let mut files: Vec<_> = std::fs::read_dir(root.join(".acdd"))
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.to_string_lossy().contains(".lint-report-"))
                .map(|p| (p.clone(), std::fs::read(p).unwrap()))
                .collect();
            files.sort();
            let db = |suffix: &str| std::fs::read(format!("{}{suffix}", ws.db().display())).ok();
            (files, ["", "-wal", "-shm", "-journal"].map(db))
        };
        // Callers and invariants lead and survive the oversized multibyte zone; the rule tail ends with `+N`.
        let before = snapshot();
        let cold = outline(&lint);
        assert_eq!(snapshot(), before, "a read must never write the index or a lint report");
        let shield = cold["pre_edit_shield"].as_str().unwrap();
        assert!(
            shield.starts_with(&format!("{head} | rules=OWN-CORE,R-BOTH,R-FROM-CORE-00-")),
            "{shield}"
        );
        assert!(shield.len() <= 1024, "{shield}");
        let (listed, dropped) = shield.rsplit_once(" +").expect("dropped-rule marker");
        let listed = listed.rsplit_once("rules=").unwrap().1.split(',').count();
        assert_eq!(listed + dropped.parse::<usize>().unwrap(), 50, "{shield}");
        // No persisted report and no lint evaluation: the single-path outline shield carries no `lint=` counts.
        assert!(!shield.contains("lint="), "{shield}");
        assert!(
            snapshot().0.is_empty(),
            "a read must never persist a lint report"
        );

        // The CLI binary persists reports and reads outlines: the report key binds the running engine build.
        let cli = |args: &[&str]| run_cli_subprocess(&ws, args).stdout;
        let cli_shield = || {
            let out = cli(&["--format", "json", "read", &file, "--mode", "outline"]);
            let value: serde_json::Value = serde_json::from_slice(&out).unwrap();
            value["pre_edit_shield"].as_str().map(str::to_owned)
        };
        // Another key's report (a target-filtered lint) misses without touching any bytes; lint exits non-zero on
        // its error findings but still persists the report.
        assert!(!cli(&["lint", "src"]).is_empty());
        let other_key = snapshot();
        assert_eq!(cli_shield().as_deref(), Some(shield));
        assert_eq!(snapshot(), other_key);
        // The CLI default report hits for docs-enabled and docs-disabled workspaces alike.
        assert!(!cli(&["lint"]).is_empty());
        let warm_shield = cli_shield().unwrap();
        // `core_two` imports IO, violating every `from: core` rule in the persisted report.
        let (no_lint_head, _) = head.split_once(" | zones=").unwrap();
        assert!(
            warm_shield.starts_with(&format!("{no_lint_head} | lint=48E/")),
            "{warm_shield}"
        );
        // A regular outline under a lint configuration with every headroom rule disabled misses the warm report (its
        // key binds the configuration) and writes nothing: no `lint=` counts, no headroom, no zones, no rules.
        let disabled = acdd_code::lint_contract::lint_file::architecture_from_lint_yaml(&[(
            "off.yaml",
            "settings:\n  syntax.file_prod_lines_exceeded:\n    enabled: false\n  arch.design_depth.wide_directory:\n    enabled: false\n",
        )])
        .unwrap();
        let warm = snapshot();
        let off = outline(&disabled);
        assert_eq!(snapshot(), warm);
        assert_eq!(
            off["pre_edit_shield"].as_str(),
            Some(head.split_once(" | lines=").unwrap().0)
        );
        // The pre-tool hook seam (no lint counts) ignores the warm report, runs no lint, invokes no Git, and writes
        // nothing; an unconfigured (default) lint keeps only callers, invariants, and default directory headroom. A
        // `git` wrapper first on the probe child's `PATH` records every Git command run inside the workspace, the
        // report key's `rev-parse --verify HEAD^{commit}` included; this process's environment stays untouched.
        ws.seed_git().unwrap();
        let probe = root.join(".acdd/probe");
        std::fs::create_dir_all(&probe).unwrap();
        let (calls, path) = (probe.join("calls"), std::env::var_os("PATH").unwrap());
        let real_git = (std::env::split_paths(&path).map(|d| d.join("git")))
            .find(|g| g.is_file())
            .unwrap();
        let wrapper = probe.join("git");
        let inside = root.canonicalize().unwrap();
        std::fs::write(&wrapper, format!("#!/bin/sh\ncase \"$(pwd -P)\" in '{}'*) echo \"$*\" >> '{}';; esac\nexec '{}' \"$@\"\n", inside.display(), calls.display(), real_git.display())).unwrap();
        std::fs::set_permissions(&wrapper, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let probed = std::iter::once(probe.clone()).chain(std::env::split_paths(&path));
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([HOOK_PROBE_TEST, "--exact", "--nocapture", "--test-threads=1"])
            .env("PATH", std::env::join_paths(probed).unwrap())
            .env(HOOK_PROBE_ROOT, root)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&child.stdout);
        assert!(child.status.success(), "{stdout}{}", String::from_utf8_lossy(&child.stderr));
        let line = stdout.lines().find_map(|l| l.split_once("HOOK_PROBE ").map(|(_, r)| r)).expect("probe result");
        let result: serde_json::Value = serde_json::from_str(line).unwrap();
        let control = std::fs::read_to_string(&calls);
        assert_eq!(result["configured"].as_str(), Some(shield));
        let default_head = head.replace("lines=7/50 | dir_entries=2/10 | zones=core +1", "dir_entries=2/15");
        assert_eq!(result["bare"].as_str(), Some(default_head.as_str()));
        assert_eq!(snapshot(), warm);
        assert_eq!(result["hook_calls"], json!(null), "the hook seam must not invoke Git");
        assert_eq!(result["resolved"], json!(true));
        assert!(
            control.unwrap().starts_with("rev-parse --verify HEAD^{commit}"),
            "the probe records the report key's commit resolution"
        );
        // A new index generation makes the persisted report stale: counts disappear, bytes stay.
        ws.write("src/io.rs", "pub fn io_api() -> u32 { 4 }\n");
        ws.build();
        // The first CLI process opening a rebuilt index runs its own index upkeep; an unrelated query absorbs it, so
        // every stale outline read below is compared against its own pre-read bytes.
        assert!(!cli(&["query", "overview"]).is_empty());
        for _ in 0..2 {
            let stale = snapshot();
            assert_eq!(cli_shield().as_deref(), Some(shield));
            assert_eq!(snapshot(), stale);
        }
        if !docs {
            continue;
        }

        // The rendered outline lists the rules once (in the shield), never again under governance.
        let markdown = render_for_operation(
            &cold,
            OutputFormat::Markdown,
            "acdd_read",
            None,
            OperationKind::Navigation,
        );
        assert_eq!(markdown.matches("R-FROM-CORE-00-").count(), 1, "{markdown}");

        // Overview derives one Canonical Owners card per active single_owner rule.
        let aspects = vec!["topology".to_owned()];
        let overview = overview_with_options(
            &conn,
            &OverviewOptions {
                aspects: Some(&aspects),
                lint: Some(&lint),
                page: &page,
            },
        )
        .unwrap();
        assert_eq!(
            overview["canonical_owners"],
            json!([{"rule": "OWN-CORE", "owners": ["src/core/**"], "concern": "directory walks stay in core"}])
        );
        let markdown = render_for_operation(
            &overview,
            OutputFormat::Markdown,
            "code_map_overview",
            Some(DiscoveryKind::Overview),
            OperationKind::Navigation,
        );
        assert!(
            markdown.contains(
                "## Canonical Owners\n\n- `OWN-CORE`: `src/core/**` — directory walks stay in core\n"
            ),
            "{markdown}"
        );
    }
}

const HOOK_PROBE_ROOT: &str = "ACDD_TEST_HOOK_PROBE_ROOT";
const HOOK_PROBE_TEST: &str =
    "diagnostics_and_source::pre_edit_governance::pre_edit_governance_filters_by_source_side_and_bounds_the_shield";

/// Child half of the Git probe: the parent re-execs its own test with `PATH` set on the child command only.
fn hook_probe_child(root: &std::path::Path) {
    let adapter = acdd_core::config::load_adapter(root, None).unwrap();
    let lint = crate::common::lint_of(root, &adapter);
    let reader = CodeMapReader::open(&root.join(".acdd/code-map.sqlite"), root).unwrap();
    let paths = ["src/core/lib.rs".to_owned()];
    let hook = |lint| outline_pre_edit_shields(&reader, lint, &paths, &[]).remove(&paths[0]);
    let (configured, bare) = (hook(&lint), hook(&Default::default()));
    let hook_calls = std::fs::read_to_string(root.join(".acdd/probe/calls")).ok();
    let resolved = acdd_core::git::resolve_git_commit(root, "HEAD").is_ok();
    let result = json!({"configured": configured, "bare": bare, "hook_calls": hook_calls, "resolved": resolved});
    println!("HOOK_PROBE {result}");
}
