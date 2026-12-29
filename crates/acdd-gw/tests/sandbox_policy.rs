//! Integration tests pinning `SandboxPolicy::build` through the live `acdd-gw` CLI seam.

use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

fn run_probe(worktree: &Path, home: &Path, rustup_home: Option<&Path>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_acdd-gw"));
    cmd.args(["sandbox", "probe", "--json", "--worktree"])
        .arg(worktree)
        .env("HOME", home)
        .env_remove("RUSTUP_HOME")
        .env_remove("CARGO_HOME");
    if let Some(rustup) = rustup_home {
        cmd.env("RUSTUP_HOME", rustup);
    }
    cmd.output().expect("spawn acdd-gw")
}

fn init_primary_repo(dir: &Path) {
    let out = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir)
        .output()
        .expect("git init");
    assert!(out.status.success(), "git init failed: {out:?}");
}

#[test]
fn policy_probe_covers_git_entries_secrets_home_and_toolchain() {
    let root = TempDir::new().expect("tempdir");
    let home = root.path().join("home");
    fs::create_dir_all(home.join(".acdd")).unwrap();
    fs::create_dir_all(home.join(".ssh")).unwrap();
    fs::create_dir_all(home.join(".cargo")).unwrap();
    fs::write(home.join(".cargo/credentials.custom"), "tok").unwrap();

    // 1. Primary repo with gitignored .env, nested secret, and nested/.git/.env.nested.
    let primary = root.path().join("primary");
    fs::create_dir_all(primary.join("nested/.git")).unwrap();
    fs::create_dir_all(primary.join("src")).unwrap();
    init_primary_repo(&primary);
    fs::write(primary.join(".gitignore"), ".env*\n").unwrap();
    fs::write(primary.join(".env"), "SECRET=1\n").unwrap();
    fs::write(primary.join("nested/.env.local"), "SECRET=2\n").unwrap();
    fs::write(primary.join("nested/.git/.env.nested"), "SECRET=3\n").unwrap();
    fs::write(primary.join("src/main.rs"), "fn main() {}\n").unwrap();

    // Verify the canonical walk owner itself yields gitignored and nested/.git files.
    let walked: Vec<_> =
        acdd_core::fs::walk::try_all_entries_unignored(&primary, true, |depth, name| {
            !(depth == 1 && name == ".git")
        })
        .collect::<Result<Vec<_>, _>>()
        .expect("unignored walk succeeds");
    assert!(
        walked.iter().any(|p| p.ends_with(".env")),
        "try_all_entries_unignored missed gitignored .env: {walked:?}"
    );
    assert!(
        walked.iter().any(|p| p.ends_with("nested/.env.local")),
        "try_all_entries_unignored missed nested/.env.local: {walked:?}"
    );
    assert!(
        walked
            .iter()
            .any(|p| p.ends_with("nested/.git/.env.nested")),
        "try_all_entries_unignored missed nested/.git/.env.nested: {walked:?}"
    );

    // Pass RUSTUP_HOME=$HOME — must NOT be exposed in ro_toolchain_prefixes.
    let out = run_probe(&primary, &home, Some(&home));
    assert!(
        out.status.success(),
        "primary probe failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: Value = serde_json::from_slice(&out.stdout).expect("valid json");
    let policy = &json["policy"];
    assert_eq!(policy["git_entry"], "directory");
    let denied = policy["denied_paths"].as_array().expect("denied_paths");
    let has_suffix = |arr: &[Value], suffix: &str| {
        arr.iter()
            .filter_map(Value::as_str)
            .any(|p| p.ends_with(suffix))
    };
    assert!(has_suffix(denied, "/.env"), "missing .env: {denied:?}");
    assert!(
        has_suffix(denied, "/nested/.env.local"),
        "missing nested/.env.local: {denied:?}"
    );
    assert!(
        has_suffix(denied, "/nested/.git/.env.nested"),
        "missing nested/.git/.env.nested: {denied:?}"
    );
    assert!(
        !has_suffix(denied, "/src/main.rs"),
        "non-secret src/main.rs flagged: {denied:?}"
    );
    assert!(
        has_suffix(denied, "/home/.acdd"),
        "missing ~/.acdd: {denied:?}"
    );
    assert!(
        has_suffix(denied, "/home/.ssh"),
        "missing ~/.ssh: {denied:?}"
    );
    assert!(
        has_suffix(denied, "/home/.cargo/credentials.custom"),
        "missing ~/.cargo/credentials*: {denied:?}"
    );
    assert!(
        policy["ro_toolchain_prefixes"]
            .as_array()
            .expect("toolchain")
            .is_empty(),
        "HOME must not be exposed as toolchain prefix: {policy:?}"
    );

    // 2. Separate existing RUSTUP_HOME directory IS allowed.
    let rustup = root.path().join("rustup");
    fs::create_dir_all(&rustup).unwrap();
    let out = run_probe(&primary, &home, Some(&rustup));
    assert!(out.status.success());
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let prefixes = json["policy"]["ro_toolchain_prefixes"].as_array().unwrap();
    assert_eq!(prefixes.len(), 1, "expected rustup prefix: {prefixes:?}");

    // 3. Linked worktree `.git` gitfile resolves to LinkedGitFile { gitdir }.
    let commit = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@e",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-m",
            "init",
        ])
        .current_dir(&primary)
        .output()
        .expect("git commit");
    assert!(commit.status.success());
    let linked = root.path().join("linked");
    let wt = Command::new("git")
        .args(["worktree", "add", "--detach"])
        .arg(&linked)
        .current_dir(&primary)
        .output()
        .expect("git worktree add");
    assert!(wt.status.success());
    let out = run_probe(&linked, &home, None);
    assert!(
        out.status.success(),
        "linked probe failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let gitdir = json["policy"]["git_entry"]["linked_git_file"]["gitdir"]
        .as_str()
        .expect("linked_git_file.gitdir");
    assert!(
        gitdir.contains(".git/worktrees/linked"),
        "unexpected gitdir: {gitdir}"
    );

    // 4. Symlinked `.git` entry fails closed.
    #[cfg(unix)]
    {
        let sym_git = root.path().join("sym_git");
        fs::create_dir_all(&sym_git).unwrap();
        std::os::unix::fs::symlink(primary.join(".git"), sym_git.join(".git")).unwrap();
        let out = run_probe(&sym_git, &home, None);
        assert!(!out.status.success());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("GUARD_ISOLATION_UNAVAILABLE"),
            "expected GUARD_ISOLATION_UNAVAILABLE, got: {stderr}"
        );
    }

    // 5. Symlinked `.env` secret fails closed.
    #[cfg(unix)]
    {
        let sym_env = root.path().join("sym_env");
        fs::create_dir_all(&sym_env).unwrap();
        std::os::unix::fs::symlink("/dev/null", sym_env.join(".env")).unwrap();
        let out = run_probe(&sym_env, &home, None);
        assert!(!out.status.success());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("symlinked sensitive path"),
            "expected symlinked sensitive path refusal, got: {stderr}"
        );
    }

    // 6. Gitignored 300 `.env.N` files still trigger MAX_OVERMOUNT_TARGETS cap.
    let many = root.path().join("many_env");
    fs::create_dir_all(&many).unwrap();
    fs::write(many.join(".gitignore"), ".env*\n").unwrap();
    for i in 0..300 {
        fs::write(many.join(format!(".env.{i}")), "x").unwrap();
    }
    let out = run_probe(&many, &home, None);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("MAX_OVERMOUNT_TARGETS"),
        "expected MAX_OVERMOUNT_TARGETS cap error, got: {stderr}"
    );

    // 7. Unreadable directory fails closed (when the OS enforces mode 000).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked_root = root.path().join("locked_root");
        let locked_dir = locked_root.join("sealed");
        fs::create_dir_all(&locked_dir).unwrap();
        fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(&locked_dir).is_err() {
            let out = run_probe(&locked_root, &home, None);
            fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(!out.status.success(), "mode-000 dir must fail closed");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                stderr.contains("incomplete workspace secret discovery"),
                "expected incomplete discovery error, got: {stderr}"
            );
        } else {
            fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}
