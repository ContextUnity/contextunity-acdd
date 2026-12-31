use crate::cli::{run_cli, run_cli_args, run_cli_json};
use crate::common::Workspace;
use serde_json::Value;
use std::ffi::OsString;
use std::process::Output;

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_failed_with(output: &Output, code: &str, context: &str) {
    assert!(!output.status.success(), "{context}: expected failure");
    assert!(
        stderr(output).contains(code),
        "{context}: {}",
        stderr(output)
    );
}

fn assert_succeeded(output: &Output, context: &str) {
    assert!(output.status.success(), "{context}: {}", stderr(output));
}

#[test]
fn init_selects_inherit_from_modules_and_writes_gitignore_block() {
    for (acdd_yaml, expected_inherit) in [
        (
            "modules:\n  code: true\n  docs: true\n  state: true\n",
            "inherit: code",
        ),
        (
            "modules:\n  code: false\n  docs: true\n  state: true\n",
            "inherit: base",
        ),
    ] {
        let ws = Workspace::with_files(&[("acdd.yaml", acdd_yaml)]);
        ws.run_git(&["init"]).unwrap();
        assert_succeeded(&run_cli(&ws, &["init"]), expected_inherit);

        let profile = std::fs::read_to_string(ws.path(".acdd/workflows/default.yaml")).unwrap();
        assert!(profile.contains(expected_inherit), "{profile}");
        let gitignore = std::fs::read_to_string(ws.path(".gitignore")).unwrap();
        assert!(gitignore.contains(".acdd/*.sqlite*"), "{gitignore}");
        ws.run_git(&["check-ignore", "-q", ".acdd/state.sqlite"])
            .unwrap();

        if expected_inherit == "inherit: base" {
            assert_succeeded(&run_cli(&ws, &["init", "--force"]), "init --force");
            assert!(
                std::fs::read_to_string(ws.path(".acdd/workflows/default.yaml"))
                    .unwrap()
                    .contains("inherit: code")
            );
        }
    }
}

#[test]
fn validate_reports_bound_unbound_and_broken_workflow_profiles() {
    let ws = Workspace::with_files(&[(
        "acdd.yaml",
        "modules:\n  code: true\n  docs: true\n  state: true\n",
    )]);
    let validate = |profile: &str| {
        ws.write(".acdd/workflows/default.yaml", profile);
        let output = run_cli_json(&ws, &["validate"]);
        let report: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", stderr(&output)));
        (output, report)
    };

    let (output, report) = validate(
        "version: 2\ninherit: code\ncommands:\n  test: \"cargo test --lib {test_filter}\"\n  build_check: \"cargo check --lib\"\n  verify_all: \"cargo test --lib\"\n",
    );
    assert_succeeded(&output, "bound commands");
    assert_eq!(report["valid"], serde_json::json!(true), "{report}");

    let (output, report) = validate("version: 2\ninherit: code\n");
    assert_failed_with(&output, "VALIDATION_FAILED", "unbound commands");
    assert_eq!(report["valid"], serde_json::json!(false), "{report}");
    assert_eq!(report["diagnostics"][1]["code"], "COMMAND_UNBOUND");

    let (output, report) = validate("version: 1\nbogus: true\n");
    assert_failed_with(&output, "VALIDATION_FAILED", "broken profile");
    assert_eq!(report["valid"], serde_json::json!(false), "{report}");
}

#[test]
fn stateless_tool_dispatch_fails_closed_without_opening_state_db() {
    let ws = Workspace::with_files(&[(
        "acdd.yaml",
        "modules:\n  code: true\n  docs: true\n  state: false\n",
    )]);
    assert_failed_with(
        &run_cli(&ws, &["tool", "missing_plugin"]),
        "DOMAIN_CAPABILITY_UNAVAILABLE",
        "stateless tool",
    );
    assert!(!ws.path(".acdd/state.sqlite").exists());
}

#[test]
fn explicit_config_and_adapter_must_select_the_same_file() {
    let ws = Workspace::with_files(&[
        ("a.yaml", "modules:\n  code: true\n"),
        ("b.yaml", "modules:\n  code: true\n"),
        ("src/lib.rs", "pub fn demo() {}\n"),
    ]);
    for (config, adapter, conflict) in [("a.yaml", "a.yaml", false), ("a.yaml", "b.yaml", true)] {
        let output = run_cli(&ws, &["--config", config, "scan", "--adapter", adapter]);
        if conflict {
            assert_failed_with(&output, "CLI_CONFIG_CONFLICT", "mismatched adapter");
        } else {
            assert_succeeded(&output, "matching adapter");
        }
    }
}

#[test]
fn spec_preset_serves_spec_commands_and_index_preset_rejects_them() {
    let ws = Workspace::with_files(&[(
        "docs/milestones/AC-001.md",
        "---\nid: AC-001\ntitle: \"Spec preset\"\ndoc_type: contract\nstatus: planned\n---\n\n### task: t1\n\n```yaml\ntarget: \"Verify\"\nscope: [src/**]\n```\n",
    )]);
    let commands: [&[&str]; 3] = [
        &["validate"],
        &["roadmap"],
        &["draft", "milestones", "stateless-draft"],
    ];
    ws.write("acdd.yaml", "preset: spec\n");
    for argv in commands {
        assert_succeeded(&run_cli(&ws, argv), &format!("preset: spec {argv:?}"));
    }
    assert!(
        !ws.path(".acdd/state.sqlite").exists(),
        "preset: spec must not materialize state.sqlite"
    );
    ws.write("acdd.yaml", "preset: index\n");
    for argv in commands {
        assert_failed_with(
            &run_cli(&ws, argv),
            "FEATURE_DISABLED",
            &format!("preset: index {argv:?}"),
        );
    }
}

#[test]
fn workflow_profile_resolution_confines_alias_roots_to_the_selected_root() {
    let repo = Workspace::with_files(&[(
        ".acdd/workflows/default.yaml",
        "version: 2\ninherit: code\n",
    )]);
    let base = Workspace::new();
    let root = repo.root().canonicalize().unwrap();
    let outside = base.path("outside-profile.yaml");
    std::fs::write(&outside, "version: 2\n").unwrap();
    #[cfg(unix)]
    {
        let alias = base.path("var_repo");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        let alias_profile = alias.join(".acdd/workflows/default.yaml");
        let output = run_cli_args(&[
            OsString::from("--root"),
            root.clone().into_os_string(),
            OsString::from("--workflow"),
            alias_profile.into_os_string(),
            OsString::from("list"),
        ]);
        assert_succeeded(&output, "alias profile");
    }
    let output = run_cli_args(&[
        OsString::from("--root"),
        root.into_os_string(),
        OsString::from("--workflow"),
        outside.into_os_string(),
        OsString::from("list"),
    ]);
    assert_failed_with(&output, "CLI_PATH_INVALID", "outside profile");
}

#[cfg(unix)]
mod output_failures {
    use super::*;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::{Command, Stdio};

    fn run_with_stdout(root: &std::path::Path, args: &[&str], stdout: Stdio) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_acdd"));
        crate::common::isolate_acdd_env(&mut command)
            .arg("--root")
            .arg(root)
            .args(args)
            .stdout(stdout)
            .stderr(Stdio::piped());
        command.spawn().unwrap().wait_with_output().unwrap()
    }

    fn broken_pipe_stdout() -> Stdio {
        let (reader, writer) = UnixStream::pair().unwrap();
        drop(reader);
        Stdio::from(OwnedFd::from(writer))
    }

    const DOCS_CHECK: [&str; 4] = ["--format", "json", "docs", "check"];

    #[test]
    fn closed_stdout_pipe_is_not_a_cli_failure_but_command_failures_still_surface() {
        let ws =
            Workspace::with_files(&[("acdd.yaml", "preset: minimal\n"), ("notes.txt", "hello\n")]);
        let read = run_with_stdout(ws.root(), &["read", "notes.txt"], broken_pipe_stdout());
        assert_succeeded(&read, "read with closed stdout");

        for (case, _docs, target) in docs_check_cases() {
            let output = run_with_stdout(&target, &DOCS_CHECK, broken_pipe_stdout());
            if case == "success" {
                assert_succeeded(&output, case);
            } else {
                assert!(
                    !output.status.success() && stderr(&output).is_empty(),
                    "{case}: {:?} {}",
                    output.status.code(),
                    stderr(&output)
                );
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn non_pipe_stdout_write_errors_propagate_to_the_process_exit_status() {
        let ws =
            Workspace::with_files(&[("acdd.yaml", "preset: minimal\n"), ("notes.txt", "hello\n")]);
        let full = || {
            Stdio::from(
                std::fs::OpenOptions::new()
                    .write(true)
                    .open("/dev/full")
                    .unwrap(),
            )
        };
        let read = run_with_stdout(ws.root(), &["read", "notes.txt"], full());
        assert_failed_with(&read, "No space left on device", "read to full device");

        for (case, _docs, target) in docs_check_cases() {
            let output = run_with_stdout(&target, &DOCS_CHECK, full());
            assert_failed_with(&output, "No space left on device", case);
        }
    }
}

#[test]
fn explicit_config_selects_the_scan_adapter_while_discovered_config_does_not() {
    let ws = Workspace::with_files(&[
        ("acdd.yaml", "modules:\n  code: true\nroots: [.]\n"),
        ("a.yaml", "modules:\n  code: true\nroots: [src]\n"),
        ("src/lib.rs", "pub fn a() {}\n"),
        ("other/o.rs", "pub fn b() {}\n"),
    ]);
    for (args, expect_other) in [
        (&["--format", "json", "scan"][..], true),
        (
            &["--config", "a.yaml", "--format", "json", "scan"][..],
            false,
        ),
    ] {
        let output = run_cli(&ws, args);
        assert_succeeded(&output, &format!("{args:?}"));
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let paths: Vec<&str> = report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["path"].as_str().unwrap())
            .collect();
        assert!(paths.contains(&"src/lib.rs"), "{args:?}: {paths:?}");
        assert_eq!(
            paths.contains(&"other/o.rs"),
            expect_other,
            "{args:?}: {paths:?}"
        );
    }
}

fn docs_check_cases() -> Vec<(&'static str, Workspace, std::path::PathBuf)> {
    ["success", "broken-link", "missing-root"]
        .into_iter()
        .map(|case| {
            let docs = Workspace::with_files(&[(
                "README.md",
                if case == "broken-link" {
                    "[bad](absent.md)\n"
                } else {
                    "# Valid\n"
                },
            )]);
            let target = if case == "missing-root" {
                docs.path("absent")
            } else {
                docs.root().to_path_buf()
            };
            (case, docs, target)
        })
        .collect()
}

#[test]
fn cli_writer_handles_broken_pipe_and_docs_check_write_failures() {
    use acdd::cli::run_argv_with_writer;
    use std::io::{self, Write};

    struct FailingWriter(io::ErrorKind);
    impl Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(self.0, "output unavailable"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let ws = Workspace::with_files(&[("acdd.yaml", "preset: minimal\n"), ("notes.txt", "hello\n")]);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let root = ws.root().to_str().unwrap();
    for kind in [io::ErrorKind::BrokenPipe, io::ErrorKind::Other] {
        let result = rt.block_on(run_argv_with_writer(
            &["fixture", "--root", root, "read", "notes.txt"],
            &mut FailingWriter(kind),
        ));
        if kind == io::ErrorKind::BrokenPipe {
            assert!(result.is_ok());
        } else {
            let error = result.unwrap_err();
            assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), kind);
        }
    }

    for (case, _docs, target) in docs_check_cases() {
        let argv = [
            "fixture",
            "--root",
            target.to_str().unwrap(),
            "--format",
            "json",
            "docs",
            "check",
        ];
        let result = rt.block_on(run_argv_with_writer(
            &argv,
            &mut FailingWriter(io::ErrorKind::BrokenPipe),
        ));
        if case == "success" {
            assert!(result.is_ok(), "{case}: {result:?}");
        } else {
            let error = result.expect_err(case);
            assert!(
                error.to_string().contains("ACDD_WORKFLOW_SCHEMA_INVALID"),
                "{case}: {error}"
            );
        }
        let non_pipe = rt.block_on(run_argv_with_writer(
            &argv,
            &mut FailingWriter(io::ErrorKind::Other),
        ));
        assert_eq!(
            non_pipe
                .unwrap_err()
                .downcast_ref::<io::Error>()
                .unwrap()
                .kind(),
            io::ErrorKind::Other,
            "{case}"
        );
    }
}

#[test]
fn roadmap_current_flag_scopes_to_active_checkout() {
    let ws = Workspace::with_files(&[
        ("acdd.yaml", "preset: spec\n"),
        (
            "docs/milestones/AC-001.md",
            "---\nid: AC-001\ntitle: \"Primary spec\"\ndoc_type: contract\nstatus: planned\n---\n\n### task: t1\n\n```yaml\ntarget: \"Verify\"\nscope: [src/**]\n```\n",
        ),
    ]);
    ws.run_git(&["init"]).unwrap();
    ws.run_git(&["config", "user.email", "test@example.com"])
        .unwrap();
    ws.run_git(&["config", "user.name", "Test"]).unwrap();
    ws.run_git(&["config", "commit.gpgsign", "false"]).unwrap();
    ws.run_git(&["add", "."]).unwrap();
    ws.run_git(&["commit", "-m", "init"]).unwrap();

    let wt_dir = ws.path(".worktrees/wt-other");
    ws.run_git(&[
        "worktree",
        "add",
        "-b",
        "feat/other",
        wt_dir.to_str().unwrap(),
    ])
    .unwrap();
    std::fs::write(
        wt_dir.join("docs/milestones/AC-002.md"),
        "---\nid: AC-002\ntitle: \"Other worktree spec\"\ndoc_type: contract\nstatus: active\n---\n\n### task: t2\n\n```yaml\ntarget: \"Verify\"\nscope: [src/**]\n```\n",
    )
    .unwrap();

    let all_out = run_cli_json(&ws, &["roadmap"]);
    assert_succeeded(&all_out, "roadmap default");
    let all_text = String::from_utf8_lossy(&all_out.stdout);
    assert!(all_text.contains("AC-001"), "{all_text}");
    assert!(all_text.contains("AC-002"), "{all_text}");

    let cur_out = run_cli_json(&ws, &["roadmap", "--current"]);
    assert_succeeded(&cur_out, "roadmap --current");
    let cur_text = String::from_utf8_lossy(&cur_out.stdout);
    assert!(cur_text.contains("AC-001"), "{cur_text}");
    assert!(!cur_text.contains("AC-002"), "{cur_text}");

    ws.run_git(&["worktree", "remove", "--force", wt_dir.to_str().unwrap()])
        .unwrap();
}

#[cfg(unix)]
#[test]
fn sibling_delegation_resolves_table_and_fails_closed_when_missing() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let iso = Workspace::new();
    let bin_dir = iso.path("bin");
    let path_dir = iso.path("path_bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    std::fs::create_dir_all(&path_dir).unwrap();
    let acdd_tmp = bin_dir.join("acdd.tmp");
    let acdd_copy = bin_dir.join("acdd");
    std::fs::hard_link(env!("CARGO_BIN_EXE_acdd"), &acdd_tmp)
        .or_else(|_| std::fs::copy(env!("CARGO_BIN_EXE_acdd"), &acdd_tmp).map(|_| ()))
        .unwrap();
    std::fs::rename(&acdd_tmp, &acdd_copy).unwrap();

    let cases = [
        ("cas", "acdd-cas", false),
        ("gw", "acdd-gw", false),
        ("up", "acdd-gw", true),
        ("workspace", "acdd-gw", true),
        ("memory", "acdd-gw", true),
        ("ui", "acdd-ui", false),
    ];

    let run_stable = |cmd: &mut Command| -> Output {
        for attempt in 0..10 {
            match cmd.output() {
                Ok(out) => return out,
                Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy && attempt < 9 => {
                    std::thread::yield_now();
                }
                Err(err) => panic!("failed to spawn command: {err}"),
            }
        }
        unreachable!()
    };

    for (subcmd, binary, prepend) in cases {
        let mut missing_cmd = Command::new(&acdd_copy);
        crate::common::isolate_acdd_env(&mut missing_cmd)
            .env("PATH", "")
            .args([subcmd, "--version"]);
        let out = run_stable(&mut missing_cmd);
        assert_eq!(out.status.code(), Some(2), "{subcmd}: {}", stderr(&out));
        assert_failed_with(&out, "SIBLING_BINARY_MISSING", subcmd);
        assert!(stderr(&out).contains(binary), "{subcmd}: {}", stderr(&out));

        let write_stub = |dir: &std::path::Path, tag: &str| {
            let p = dir.join(binary);
            let tmp = dir.join(format!("{binary}.{subcmd}.tmp"));
            std::fs::write(&tmp, format!("#!/bin/sh\necho \"{tag}:$*\"\nexit 17\n")).unwrap();
            let mut perms = std::fs::metadata(&tmp).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&tmp, perms).unwrap();
            std::fs::rename(&tmp, &p).unwrap();
        };
        write_stub(&path_dir, "from-path");
        write_stub(&bin_dir, "from-adj");

        let mut present_cmd = Command::new(&acdd_copy);
        crate::common::isolate_acdd_env(&mut present_cmd)
            .env("PATH", &path_dir)
            .args([subcmd, "--flag", "val"]);
        let out = run_stable(&mut present_cmd);
        assert_eq!(out.status.code(), Some(17), "{subcmd}: {}", stderr(&out));
        let stdout = String::from_utf8_lossy(&out.stdout);
        let expected = if prepend {
            format!("from-adj:{subcmd} --flag val")
        } else {
            "from-adj:--flag val".to_string()
        };
        assert_eq!(stdout.trim(), expected, "{subcmd}");
        std::fs::remove_file(bin_dir.join(binary)).unwrap();

        if subcmd == "cas" {
            let mut path_cmd = Command::new(&acdd_copy);
            crate::common::isolate_acdd_env(&mut path_cmd)
                .env("PATH", &path_dir)
                .args([
                    "cas", "--format", "table", "--config", "foo.yaml", "-C", "/tmp", "--foo",
                    "bar",
                ]);
            let out = run_stable(&mut path_cmd);
            assert_eq!(
                out.status.code(),
                Some(17),
                "path fallback: {}",
                stderr(&out)
            );
            assert_eq!(
                String::from_utf8_lossy(&out.stdout).trim(),
                "from-path:--format table --config foo.yaml -C /tmp --foo bar"
            );
        }
        std::fs::remove_file(path_dir.join(binary)).unwrap();
    }

    let cwd_dir = iso.path("cwd_hijack");
    std::fs::create_dir_all(&cwd_dir).unwrap();
    let hijack = cwd_dir.join("acdd-cas");
    std::fs::write(&hijack, "#!/bin/sh\necho HIJACK:$*\nexit 42\n").unwrap();
    let mut perms = std::fs::metadata(&hijack).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&hijack, perms).unwrap();
    for path_env in ["", ".:/nonexistent"] {
        let mut cmd = Command::new(&acdd_copy);
        crate::common::isolate_acdd_env(&mut cmd)
            .current_dir(&cwd_dir)
            .env("PATH", path_env)
            .args(["cas", "--version"]);
        let out = run_stable(&mut cmd);
        assert_eq!(out.status.code(), Some(2), "{path_env}: {}", stderr(&out));
        assert_failed_with(&out, "SIBLING_BINARY_MISSING", path_env);
    }

    // Providerless pure-FS read parity between CLI and MCP when `acdd-code` is absent:
    // supports `lines`, `raw`, `search` (literal + regex + context), rejects `--selector` with
    // `SIBLING_BINARY_MISSING`, and bounds >1.6 MiB raw reads without blowing output budgets.
    let read_ws = Workspace::new();
    read_ws.write(
        "src/sample.rs",
        "line_one\nneedle_alpha\nmiddle_line\nneedle_beta\nline_five\n",
    );
    read_ws.write("huge.txt", &"x".repeat(1_700_000));
    let run_providerless_cli = |args: &[&str]| {
        let mut cmd = Command::new(&acdd_copy);
        crate::common::isolate_acdd_env(&mut cmd)
            .env("PATH", "")
            .arg("-C")
            .arg(read_ws.root())
            .args(args);
        run_stable(&mut cmd)
    };
    let cli_search = run_providerless_cli(&[
        "--format",
        "json",
        "read",
        "src/sample.rs",
        "--mode",
        "search",
        "--pattern",
        "needle_beta",
        "--context",
        "1",
    ]);
    assert!(cli_search.status.success(), "{}", stderr(&cli_search));
    let cli_search_val: Value = serde_json::from_slice(&cli_search.stdout).unwrap();
    assert_eq!(cli_search_val["fallback"], "pure_fs");
    assert_eq!(cli_search_val["mode"], "search");
    let search_text = cli_search_val["content"].as_str().unwrap();
    assert!(
        search_text.contains("3: middle_line")
            && search_text.contains("4: needle_beta")
            && search_text.contains("5: line_five"),
        "{cli_search_val}"
    );
    let cli_regex = run_providerless_cli(&[
        "--format",
        "json",
        "read",
        "src/sample.rs",
        "--pattern",
        "needle_(alpha|beta)",
        "--regex",
    ]);
    assert!(cli_regex.status.success(), "{}", stderr(&cli_regex));
    let cli_regex_val: Value = serde_json::from_slice(&cli_regex.stdout).unwrap();
    assert_eq!(cli_regex_val["mode"], "search");
    assert!(cli_regex_val["content"]
        .as_str()
        .unwrap()
        .contains("needle_alpha"));
    assert!(cli_regex_val["content"]
        .as_str()
        .unwrap()
        .contains("needle_beta"));

    let cli_selector_err = run_providerless_cli(&[
        "--format",
        "json",
        "read",
        "src/sample.rs",
        "--selector",
        "needle_alpha",
    ]);
    assert_eq!(cli_selector_err.status.code(), Some(2));
    assert_failed_with(&cli_selector_err, "SIBLING_BINARY_MISSING", "selector read");

    for fmt in ["json", "markdown"] {
        let huge = run_providerless_cli(&["--format", fmt, "read", "huge.txt", "--mode", "raw"]);
        assert!(
            huge.status.success(),
            "providerless {fmt} raw read of 1.7MB file must return bounded truncated output: {}",
            stderr(&huge)
        );
        if fmt == "json" {
            let huge_val: Value = serde_json::from_slice(&huge.stdout).unwrap();
            assert_eq!(huge_val["truncated"], true, "{huge_val}");
            assert_eq!(huge_val["fallback"], "pure_fs");
            assert!(!huge_val["content"].as_str().unwrap().is_empty());
        } else {
            let md = String::from_utf8_lossy(&huge.stdout);
            assert!(md.contains("truncated=true"), "{md}");
        }
    }

    // Mirror the same providerless checks over MCP stdio (`acdd_read`).
    let mut mcp_cmd = Command::new(&acdd_copy);
    crate::common::isolate_acdd_env(&mut mcp_cmd)
        .env("PATH", "")
        .arg("-C")
        .arg(read_ws.root())
        .arg("serve");
    let mut mcp_client = crate::common::mcp_client::StdioClient::with_command(&mut mcp_cmd)
        .expect("providerless MCP serve");
    let mcp_call = |client: &mut crate::common::mcp_client::StdioClient, args: Value| {
        client
            .request_value(
                "tools/call",
                serde_json::json!({ "name": "acdd_read", "arguments": args }),
            )
            .expect("MCP transport")
    };
    let mcp_search_resp = mcp_call(
        &mut mcp_client,
        serde_json::json!({
            "path": "src/sample.rs",
            "mode": "search",
            "pattern": "needle_beta",
            "context": 1,
            "format": "json"
        }),
    );
    assert_eq!(
        mcp_search_resp["result"]["isError"], false,
        "{mcp_search_resp}"
    );
    let mcp_search: Value = serde_json::from_str(
        mcp_search_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(mcp_search["fallback"], "pure_fs");
    assert_eq!(mcp_search["content"], cli_search_val["content"]);
    let mcp_huge_resp = mcp_call(
        &mut mcp_client,
        serde_json::json!({ "path": "huge.txt", "mode": "raw", "format": "json" }),
    );
    assert_eq!(mcp_huge_resp["result"]["isError"], false, "{mcp_huge_resp}");
    let mcp_huge: Value = serde_json::from_str(
        mcp_huge_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(mcp_huge["truncated"], true, "{mcp_huge}");
    assert_eq!(mcp_huge["fallback"], "pure_fs");
    // Escaped control-char Raw + Lines continuation parity on CLI and MCP (default & 4096-byte caps).
    std::fs::write(read_ws.path("ctrl_raw.txt"), "\x01".repeat(96 * 1024)).unwrap();
    let cli_ctrl_default =
        run_providerless_cli(&["--format", "json", "read", "ctrl_raw.txt", "--mode", "raw"]);
    assert!(
        cli_ctrl_default.status.success(),
        "{}",
        stderr(&cli_ctrl_default)
    );
    let cli_ctrl_default_val: Value = serde_json::from_slice(&cli_ctrl_default.stdout).unwrap();
    assert_eq!(
        cli_ctrl_default_val["truncated"], true,
        "{cli_ctrl_default_val}"
    );
    assert!(
        !cli_ctrl_default_val["content"].as_str().unwrap().is_empty(),
        "{cli_ctrl_default_val}"
    );

    let capped_ws = Workspace::new();
    std::fs::write(
        capped_ws.path("acdd.yaml"),
        "response:\n  max_output_bytes: 4096\n",
    )
    .unwrap();
    std::fs::write(capped_ws.path("ctrl_raw.txt"), "\x01".repeat(96 * 1024)).unwrap();
    std::fs::write(
        capped_ws.path("ctrl_lines.txt"),
        format!("{}\nnext\n", "\x01".repeat(600)),
    )
    .unwrap();
    for (file, mode, expect_next) in [
        ("ctrl_raw.txt", "raw", None),
        ("ctrl_lines.txt", "lines", Some(2u64)),
    ] {
        let mut cmd = Command::new(&acdd_copy);
        crate::common::isolate_acdd_env(&mut cmd)
            .env("PATH", "")
            .arg("-C")
            .arg(capped_ws.root())
            .args(["--format", "json", "read", file, "--mode", mode]);
        let out = run_stable(&mut cmd);
        assert!(out.status.success(), "{file}/{mode}: {}", stderr(&out));
        let val: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(val["truncated"], true, "{val}");
        assert!(!val["content"].as_str().unwrap().is_empty(), "{val}");
        assert_eq!(val["next_start_line"].as_u64(), expect_next, "{val}");
    }
    let mut capped_mcp_cmd = Command::new(&acdd_copy);
    crate::common::isolate_acdd_env(&mut capped_mcp_cmd)
        .env("PATH", "")
        .arg("-C")
        .arg(capped_ws.root())
        .arg("serve");
    let mut capped_mcp = crate::common::mcp_client::StdioClient::with_command(&mut capped_mcp_cmd)
        .expect("capped providerless MCP serve");
    for (file, mode, expect_next) in [
        ("ctrl_raw.txt", "raw", None),
        ("ctrl_lines.txt", "lines", Some(2u64)),
    ] {
        let resp = mcp_call(
            &mut capped_mcp,
            serde_json::json!({ "path": file, "mode": mode, "format": "json" }),
        );
        assert_eq!(resp["result"]["isError"], false, "{resp}");
        let val: Value =
            serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(val["truncated"], true, "{val}");
        assert!(!val["content"].as_str().unwrap().is_empty(), "{val}");
        assert_eq!(val["next_start_line"].as_u64(), expect_next, "{val}");
    }
    drop(capped_mcp);

    let mcp_sel_err = mcp_call(
        &mut mcp_client,
        serde_json::json!({
            "path": "src/sample.rs",
            "selector": "needle_alpha",
            "format": "json"
        }),
    );
    assert_eq!(mcp_sel_err["result"]["isError"], true, "{mcp_sel_err}");
    assert!(
        mcp_sel_err["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("SIBLING_BINARY_MISSING"),
        "{mcp_sel_err}"
    );
    drop(mcp_client);
}

#[test]
fn lint_eval_and_standalone_acdd_code_lint_contract() {
    let ws = Workspace::new();
    ws.write("src/lib.rs", "pub fn ok() -> i32 { 1 }\n");
    ws.write(
        ".acdd/lint/rules.yaml",
        concat!(
            "rules:\n",
            "  - id: ARCH-TEST-EVAL-PASS\n",
            "    kind: forbid_dependency\n",
            "    severity: error\n",
            "    from:\n",
            "      paths: [\"src/**\"]\n",
            "    to:\n",
            "      external_symbols: [\"std::fs\"]\n",
            "    message: \"avoid std::fs\"\n",
            "    examples:\n",
            "      fail:\n",
            "        - path: \"src/bad.rs\"\n",
            "          code: \"use std::fs; pub fn bad() { let _ = fs::read_to_string(\\\"a\\\"); }\\n\"\n",
            "      pass:\n",
            "        - path: \"src/good.rs\"\n",
            "          code: \"pub fn good() -> i32 { 1 }\\n\"\n",
        ),
    );
    let build_out = run_cli(&ws, &["build"]);
    assert_succeeded(&build_out, "build ws");

    // 1. Passing `acdd lint eval` succeeds with rendered lint_eval payload.
    let eval_pass = run_cli(
        &ws,
        &[
            "--format",
            "json",
            "lint",
            "eval",
            "--rule",
            "ARCH-TEST-EVAL-PASS",
        ],
    );
    assert_succeeded(&eval_pass, "acdd lint eval pass");
    let pass_val: Value = serde_json::from_slice(&eval_pass.stdout).expect("eval pass json");
    assert_eq!(pass_val["mode"], "lint_eval");
    assert_eq!(pass_val["summary"]["errors"], 0, "{pass_val}");

    // 2. Failing `acdd lint eval` returns the rendered report with exit 1 (NOT STORAGE_ERROR).
    ws.write(
        ".acdd/lint/rules.yaml",
        concat!(
            "rules:\n",
            "  - id: ARCH-TEST-EVAL-FAIL\n",
            "    kind: forbid_dependency\n",
            "    severity: error\n",
            "    from:\n",
            "      paths: [\"src/**\"]\n",
            "    to:\n",
            "      external_symbols: [\"std::fs\"]\n",
            "    message: \"avoid std::fs\"\n",
            "    examples:\n",
            "      fail:\n",
            "        - path: \"src/not_bad.rs\"\n",
            "          code: \"pub fn ok() -> i32 { 1 }\\n\"\n",
        ),
    );
    let eval_fail = run_cli(
        &ws,
        &[
            "--format",
            "json",
            "lint",
            "eval",
            "--rule",
            "ARCH-TEST-EVAL-FAIL",
        ],
    );
    assert_eq!(
        eval_fail.status.code(),
        Some(1),
        "failing eval must exit 1, stderr: {}",
        stderr(&eval_fail)
    );
    assert!(
        !stderr(&eval_fail).contains("STORAGE_ERROR"),
        "failing eval must not fail with STORAGE_ERROR: {}",
        stderr(&eval_fail)
    );
    let fail_val: Value = serde_json::from_slice(&eval_fail.stdout).expect("eval fail json");
    assert_eq!(fail_val["mode"], "lint_eval");
    assert_eq!(fail_val["summary"]["errors"], 1, "{fail_val}");

    // 3. Explicit foreign `--db` fails closed with exit 2 and DB_WORKSPACE_ROOT_MISMATCH.
    let foreign = Workspace::new();
    foreign.write("src/b.rs", "pub fn b() {}\n");
    let foreign_db = foreign.path("index.sqlite");
    let foreign_build = run_cli(&foreign, &["--db", foreign_db.to_str().unwrap(), "build"]);
    assert_succeeded(&foreign_build, "build foreign");
    let before = std::fs::read(&foreign_db).expect("read foreign db");
    let foreign_eval = run_cli(&ws, &["--db", foreign_db.to_str().unwrap(), "lint", "eval"]);
    assert_eq!(
        foreign_eval.status.code(),
        Some(2),
        "foreign --db lint eval must exit 2: {}",
        stderr(&foreign_eval)
    );
    assert_failed_with(
        &foreign_eval,
        "DB_WORKSPACE_ROOT_MISMATCH",
        "foreign lint eval",
    );
    assert_eq!(std::fs::read(&foreign_db).expect("read after"), before);

    // 4. Direct sibling `acdd-code` supports `lint eval` and `lint --categories all --severity error`.
    let acdd_code_bin = std::path::Path::new(env!("CARGO_BIN_EXE_acdd"))
        .parent()
        .expect("bin dir")
        .join(format!("acdd-code{}", std::env::consts::EXE_SUFFIX));
    if acdd_code_bin.is_file() {
        let mut cmd_all = std::process::Command::new(&acdd_code_bin);
        crate::common::isolate_acdd_env(&mut cmd_all)
            .arg("-C")
            .arg(ws.root())
            .args(["lint", "--categories", "all", "--severity", "error"]);
        let out_all = cmd_all.output().expect("acdd-code lint --categories all");
        assert_succeeded(&out_all, "acdd-code lint --categories all --severity error");

        let mut cmd_eval = std::process::Command::new(&acdd_code_bin);
        crate::common::isolate_acdd_env(&mut cmd_eval)
            .arg("-C")
            .arg(ws.root())
            .args(["lint", "eval", "--rule", "ARCH-TEST-EVAL-FAIL"]);
        let out_eval = cmd_eval.output().expect("acdd-code lint eval");
        assert_eq!(out_eval.status.code(), Some(1), "{}", stderr(&out_eval));
        let direct_val: Value = serde_json::from_slice(&out_eval.stdout).expect("direct eval json");
        assert_eq!(direct_val["mode"], "lint_eval");
        assert_eq!(direct_val["summary"]["errors"], 1, "{direct_val}");
    }
}
