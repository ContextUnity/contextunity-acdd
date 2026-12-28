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
                assert_failed_with(&output, "documentation check failed", case);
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
    use contextunity_acdd::cli::run_argv_with_writer;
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
                error.to_string().contains("documentation check failed"),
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
}
