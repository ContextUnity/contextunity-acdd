//! Pure table-driven unit tests for macOS Seatbelt (SBPL) profile generation.

use super::profile::{
    build_sandbox_exec_args, classify_sandbox_exec_outcome, render_seatbelt_profile,
};
use crate::sandbox::policy::{
    SandboxCommand, SandboxEnforcement, SandboxExclusions, SandboxGitEntryKind, SandboxNetworkMode,
    SandboxPolicy, SandboxResourceLimits,
};
use acdd_core::contracts::guard::TaintClass;
use acdd_core::errors::ErrorCode;
use std::path::{Path, PathBuf};

fn sample_policy(
    worktree: &str,
    git_entry: SandboxGitEntryKind,
    denied_paths: Vec<&str>,
    ro_prefixes: Vec<&str>,
) -> SandboxPolicy {
    SandboxPolicy {
        worktree_root: PathBuf::from(worktree),
        enforcement: SandboxEnforcement::Required,
        network: SandboxNetworkMode::None,
        taint: TaintClass::Trusted,
        resource_limits: SandboxResourceLimits::default(),
        ro_toolchain_prefixes: ro_prefixes.into_iter().map(PathBuf::from).collect(),
        exclusions: SandboxExclusions {
            git_entry,
            denied_paths: denied_paths.into_iter().map(PathBuf::from).collect(),
            overmount_targets: Vec::new(),
        },
        env_allowlist: Vec::new(),
    }
}

#[test]
fn sbpl_determinism_precedence_and_git_isolation() {
    let cases = [
        (
            "primary_git_dir",
            "/var/folders/dev/repo",
            "/private/var/folders/dev/repo",
            SandboxGitEntryKind::Directory,
            vec![
                "/Users/dev/.acdd",
                "/Users/dev/.ssh",
                "/Users/dev/.cargo/credentials.toml",
                "/var/folders/dev/repo/.acdd/state.sqlite",
                "/var/folders/dev/repo/.acdd/state.sqlite-wal",
                "/var/folders/dev/repo/.env",
                "/var/folders/dev/repo/sub/.env.prod",
            ],
            vec![
                "/private/var/folders/dev/repo/.git",
                "/Users/dev/.acdd",
                "/Users/dev/.ssh",
                "/Users/dev/.cargo/credentials.toml",
                "/private/var/folders/dev/repo/.acdd/state.sqlite",
                "/private/var/folders/dev/repo/sub/.env.prod",
            ],
        ),
        (
            "linked_git_file",
            "/tmp/wt-link",
            "/private/tmp/wt-link",
            SandboxGitEntryKind::LinkedGitFile {
                gitdir: PathBuf::from("/var/primary/.git/worktrees/wt-link"),
            },
            vec!["/tmp/wt-link/.env.local"],
            vec![
                "/private/tmp/wt-link/.git",
                "/private/var/primary/.git/worktrees/wt-link",
                "/private/tmp/wt-link/.env.local",
            ],
        ),
    ];

    for (name, root, norm_root, git_entry, denied, expected_denies) in cases {
        let p = sample_policy(root, git_entry, denied, vec!["/Users/dev/.cargo/bin"]);
        let sbpl = render_seatbelt_profile(&p, Some(&PathBuf::from("/tmp/sb-scratch"))).unwrap();
        assert_eq!(
            sbpl,
            render_seatbelt_profile(&p, Some(&PathBuf::from("/tmp/sb-scratch"))).unwrap(),
            "{name}: non-deterministic"
        );
        assert!(sbpl.contains("(version 1)\n(deny default)\n"), "{name}");
        assert!(sbpl.contains("(deny network*)\n"), "{name}");
        assert!(
            sbpl.contains("(allow file-read* (subpath \"/Users/dev/.cargo/bin\"))"),
            "{name}"
        );
        let wt_allow = format!("(allow file-read* file-write* (subpath \"{norm_root}\"))");
        let tgt_allow = format!("(allow file-read* file-write* (subpath \"{norm_root}/target\"))");
        let wt_pos = sbpl
            .find(&wt_allow)
            .unwrap_or_else(|| panic!("{name}: missing worktree write rule\n{sbpl}"));
        let tgt_pos = sbpl
            .find(&tgt_allow)
            .unwrap_or_else(|| panic!("{name}: missing target write rule\n{sbpl}"));
        let allow_pos = wt_pos.max(tgt_pos);
        assert!(
            sbpl.contains("(allow file-read* file-write* (subpath \"/private/tmp/sb-scratch\"))"),
            "{name}"
        );
        for d in expected_denies {
            let needle =
                format!("(deny file-read* file-write* (literal \"{d}\") (subpath \"{d}\"))");
            let deny_pos = sbpl
                .find(&needle)
                .unwrap_or_else(|| panic!("{name}: missing deny rule for {d}\n{sbpl}"));
            assert!(
                deny_pos > allow_pos,
                "{name}: deny rule for {d} must appear after worktree allow"
            );
        }
        assert!(sbpl.contains(r#"/\.env(\.[^/]+)?$"#), "{name}");
        assert!(
            sbpl.contains(r#"/\.acdd/state\.sqlite(-wal|-shm|-journal)?$"#),
            "{name}"
        );
    }
}

#[test]
fn sbpl_escaping_and_injection_rejection() {
    let tricky = sample_policy(
        "/Users/dev/My \"Repo\" (1)\\dir",
        SandboxGitEntryKind::Absent,
        Vec::new(),
        Vec::new(),
    );
    let sbpl = render_seatbelt_profile(&tricky, None).unwrap();
    assert!(sbpl.contains(r#"(subpath "/Users/dev/My \"Repo\" (1)\\dir")"#));
    let mut depth = 0i32;
    for line in sbpl.lines() {
        let mut in_str = false;
        let mut esc = false;
        for ch in line.chars() {
            if esc {
                esc = false;
            } else if ch == '\\' && in_str {
                esc = true;
            } else if ch == '"' {
                in_str = !in_str;
            } else if !in_str && ch == '(' {
                depth += 1;
            } else if !in_str && ch == ')' {
                depth -= 1;
            }
        }
    }
    assert_eq!(depth, 0, "unbalanced SBPL S-expressions:\n{sbpl}");

    for bad in [
        "/tmp/bad\n(allow default)",
        "/tmp/bad\rpath",
        "/tmp/bad\0path",
        "relative/path",
    ] {
        let p = sample_policy(bad, SandboxGitEntryKind::Absent, Vec::new(), Vec::new());
        let err = render_seatbelt_profile(&p, None).unwrap_err();
        assert_eq!(err.code, ErrorCode::GuardIsolationUnavailable, "{bad:?}");
    }

    let argv = build_sandbox_exec_args(
        Path::new("/private/tmp/sb/profile.sb"),
        &SandboxCommand {
            program: "-p".to_owned(),
            args: vec!["(allow default)".to_owned()],
            env: Vec::new(),
        },
    );
    assert_eq!(
        argv,
        vec![
            "-f",
            "/private/tmp/sb/profile.sb",
            "--",
            "-p",
            "(allow default)"
        ]
    );
    assert_eq!(
        classify_sandbox_exec_outcome(65, "sandbox-exec: line 1: syntax error\n")
            .unwrap_err()
            .code,
        ErrorCode::GuardIsolationUnavailable
    );
    assert_eq!(
        classify_sandbox_exec_outcome(2, "cargo: build failed\n")
            .unwrap()
            .exit_code,
        2
    );
}
