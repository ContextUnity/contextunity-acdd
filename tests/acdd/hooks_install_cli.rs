use crate::common::Workspace;
use serde_json::Value;
use std::path::Path;

fn init_hooks(root: &Path, args: &[&str]) -> (bool, Value) {
    let out = crate::common::cli::run_acdd_with_root(
        "--root",
        root,
        &[&["--format", "json", "init", "--hooks"][..], args].concat(),
    );
    let report = serde_json::from_slice(&out.stdout).expect("json report");
    (out.status.success(), report)
}

fn statuses(report: &Value) -> Vec<(String, String)> {
    report["harnesses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            (
                h["harness"].as_str().unwrap().into(),
                h["status"].as_str().unwrap().into(),
            )
        })
        .collect()
}

#[test]
fn init_hooks_merges_idempotently_dry_runs_and_isolates_malformed_configs() {
    let ws = Workspace::new();
    let files = [
        ".claude/settings.json",
        ".cursor/hooks.json",
        ".gemini/settings.json",
    ];
    let all = |expected: [&str; 5]| {
        ["claude", "codex", "cursor", "gemini", "antigravity"]
            .into_iter()
            .map(String::from)
            .zip(expected.map(String::from))
            .collect::<Vec<_>>()
    };

    // --dry-run plans without writing, printing the merged documents and snippets as parsed JSON.
    let (ok, dry) = init_hooks(ws.root(), &["all", "--dry-run"]);
    assert!(ok);
    assert_eq!(
        statuses(&dry),
        all(["created", "snippet", "created", "created", "snippet"])
    );
    assert!(files.iter().all(|f| !ws.root().join(f).exists()));
    let command = |harness: usize, group: &str, event: &str, nested: bool| {
        let entry = &dry["harnesses"][harness]["content"][group][event][0];
        let hook = if nested { &entry["hooks"][0] } else { entry };
        hook["command"].as_str().unwrap().to_owned()
    };
    assert_eq!(
        command(0, "hooks", "PostToolUse", true),
        "acdd lint --live-edit --harness claude"
    );
    assert_eq!(
        command(1, "hooks", "PreToolUse", true),
        "acdd hook pre-tool --harness codex"
    );
    assert_eq!(
        command(3, "hooks", "BeforeTool", true),
        "acdd hook pre-tool --harness gemini"
    );
    assert_eq!(
        command(3, "hooks", "AfterTool", true),
        "acdd lint --live-edit --harness gemini"
    );
    // Antigravity's native hooks.json: a named hook group with PreToolUse/PostToolUse entries.
    assert_eq!(dry["harnesses"][4]["path"], ".agents/hooks.json");
    assert_eq!(
        command(4, "acdd", "PreToolUse", true),
        "acdd hook pre-tool --harness antigravity"
    );
    assert_eq!(
        command(4, "acdd", "PostToolUse", true),
        "acdd lint --live-edit --harness antigravity"
    );
    assert!(dry["harnesses"][4]["content"].get("hooks").is_none());
    // Installed PreToolUse matchers dispatch lean-ctx MCP tools (and Gemini search_file_content).
    let pre_matcher = |harness: usize, group: &str, event: &str| {
        dry["harnesses"][harness]["content"][group][event][0]["matcher"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(pre_matcher(0, "hooks", "PreToolUse").contains("mcp__.*__ctx_(read|tree|shell)"));
    assert!(pre_matcher(1, "hooks", "PreToolUse").contains("mcp__.*__ctx_(read|tree|shell)"));
    assert!(pre_matcher(2, "hooks", "preToolUse").contains("ctx_read|ctx_tree|ctx_shell"));
    let gemini_pre = pre_matcher(3, "hooks", "BeforeTool");
    assert!(
        gemini_pre.contains("search_file_content")
            && gemini_pre.contains("mcp_.*_ctx_(read|tree|shell)")
    );
    assert!(pre_matcher(4, "acdd", "PreToolUse").contains("ctx_read|ctx_tree|ctx_shell"));

    // The human report prints copyable JSON and the paste destination of snippets.
    let text = crate::common::cli::run_acdd_with_root(
        "--root",
        ws.root(),
        &["init", "--hooks", "codex", "--dry-run"],
    );
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(text.contains(".codex/hooks.json") && text.contains("paste"));
    let snippet = &text[text.find('{').unwrap()..];
    let parsed: Value = serde_json::from_str(snippet.trim()).expect("copyable snippet");
    assert!(parsed["hooks"]["PreToolUse"].is_array());

    // Foreign settings survive; the rerun is byte-identical and reports unchanged.
    ws.write(
        ".claude/settings.json",
        r#"{"model":"x","hooks":{"Stop":[]}}"#,
    );
    let (ok, first) = init_hooks(ws.root(), &["all", "--mode", "advisory"]);
    assert!(ok);
    assert_eq!(
        statuses(&first),
        all(["updated", "snippet", "created", "created", "snippet"])
    );
    let claude: Value =
        serde_json::from_slice(&std::fs::read(ws.root().join(files[0])).unwrap()).unwrap();
    assert_eq!(claude["model"], "x");
    assert!(claude["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap()
        .ends_with("--mode advisory --harness claude"));
    let before: Vec<_> = files
        .iter()
        .map(|f| std::fs::read(ws.root().join(f)).unwrap())
        .collect();
    let (ok, rerun) = init_hooks(ws.root(), &["all", "--mode", "advisory"]);
    assert!(ok);
    assert_eq!(
        statuses(&rerun),
        all(["unchanged", "snippet", "unchanged", "unchanged", "snippet"])
    );
    let after: Vec<_> = files
        .iter()
        .map(|f| std::fs::read(ws.root().join(f)).unwrap())
        .collect();
    assert_eq!(before, after);

    // An existing malformed, empty, or whitespace-only config fails that harness only: bytes preserved,
    // nonzero exit, the other harnesses still processed.
    ws.write(".cursor/hooks.json", "{}");
    for broken in ["not json", "", " \n"] {
        ws.write(".claude/settings.json", broken);
        let (ok, report) = init_hooks(ws.root(), &["all"]);
        assert!(!ok, "{broken:?}");
        assert_eq!(statuses(&report)[0], ("claude".into(), "error".into()));
        assert_eq!(statuses(&report)[2], ("cursor".into(), "updated".into()));
        assert_eq!(
            std::fs::read_to_string(ws.root().join(files[0])).unwrap(),
            broken
        );
        ws.write(".cursor/hooks.json", "{}");
    }

    // The installer's publish stages first and re-checks the merged revision at the publish boundary: an
    // editor save after staging wins, and creation never replaces a file that appeared meanwhile.
    let (saved, settings) = ("{\"saved_by_editor\":true}", ws.root().join(files[0]));
    let editor_save = |path: &Path| -> anyhow::Result<bool> {
        std::fs::write(path, saved)?;
        Ok(std::fs::read_to_string(path)? == "{}")
    };
    let fresh = ws.root().join(".gemini/fresh.json");
    for (path, create) in [(&settings, false), (&fresh, true)] {
        let published = acdd_core::fs::atomic::atomic_write_if(path, b"{}\n", create, &|| {
            editor_save(path)
                .map(|_| create)
                .map_err(std::io::Error::other)
        });
        assert_eq!(published.is_err(), create, "{path:?}");
        assert!(!published.unwrap_or_default());
        assert_eq!(std::fs::read_to_string(path).unwrap(), saved);
        let dir = std::fs::read_dir(path.parent().unwrap()).unwrap();
        assert!(dir
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().starts_with(".acdd-")));
    }
}
