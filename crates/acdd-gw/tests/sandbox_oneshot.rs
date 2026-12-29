//! End-to-end tests for `acdd-gw exec --oneshot`, `acdd-gw guard diff`, and `acdd-gw sandbox probe`.

use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

fn gw() -> Command {
    Command::new(env!("CARGO_BIN_EXE_acdd-gw"))
}

fn init_repo(dir: &Path) {
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git command");
        assert!(out.status.success(), "git {args:?} failed: {out:?}");
    };
    run(&["init", "-q"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "commit.gpgsign", "false"]);
}

fn commit_all(dir: &Path, msg: &str) {
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git command");
        assert!(out.status.success(), "git {args:?} failed: {out:?}");
    };
    run(&["add", "-f", "."]);
    run(&["commit", "-q", "-m", msg]);
}

fn host_probe_flags() -> (bool, bool) {
    let out = gw()
        .args(["sandbox", "probe", "--json"])
        .output()
        .expect("probe");
    if !out.status.success() {
        return (false, false);
    }
    let json: Value = serde_json::from_slice(&out.stdout).expect("probe json");
    match json["os"].as_str() {
        Some("linux") => {
            let userns = json["userns"].as_str() == Some("available");
            let required = json["landlock_abi"].as_str() != Some("unsupported")
                && userns
                && json["seccomp"].as_str() == Some("available");
            (required, userns)
        }
        Some("macos") => (json["seatbelt"].as_str() == Some("available"), false),
        _ => (false, false),
    }
}

fn run_oneshot(wt: &Path, enforcement: &str, extra_args: &[&str], cmd: &[&str]) -> Output {
    let mut c = gw();
    c.args(["exec", "--oneshot", "--json", "--worktree"])
        .arg(wt)
        .args(["--enforcement", enforcement])
        .args(extra_args)
        .arg("--")
        .args(cmd);
    c.output().expect("exec oneshot")
}

#[cfg(unix)]
fn ps_contains(marker: &str) -> bool {
    Command::new("/bin/ps")
        .args(["-axo", "args="])
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains(marker))
}

#[cfg(target_os = "linux")]
fn find_child_pid(ppid: u32, needle: &str) -> Option<i32> {
    let out = Command::new("/bin/ps")
        .args(["-axo", "pid=,ppid=,args="])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let pid: i32 = it.next()?.parse().ok()?;
        let p: u32 = it.next()?.parse().ok()?;
        (p == ppid && l.contains(needle)).then_some(pid)
    })
}

fn no_scratch_left(wt: &Path) -> bool {
    let tmp = wt.join(".acdd/tmp");
    if !tmp.exists() {
        return true;
    }
    fs::read_dir(tmp)
        .map(|it| {
            it.filter_map(Result::ok)
                .all(|e| !e.file_name().to_string_lossy().starts_with("gw-scratch-"))
        })
        .unwrap_or(false)
}

#[test]
fn guard_diff_tree_snapshot_edge_cases() {
    // (a) Non-zero Git exit fails closed (not a git repo) AND corrupt .git/index (kills M6).
    let non_git = TempDir::new().expect("tempdir");
    let out = gw()
        .args(["guard", "diff", "--worktree"])
        .arg(non_git.path())
        .output()
        .expect("guard diff non-git");
    assert!(!out.status.success(), "non-git dir must fail closed");

    let corrupt = TempDir::new().expect("tempdir");
    init_repo(corrupt.path());
    fs::write(corrupt.path().join("a.txt"), "ok\n").unwrap();
    commit_all(corrupt.path(), "init");
    fs::write(corrupt.path().join(".git/index"), b"corrupt-index").unwrap();
    let out = gw()
        .args(["guard", "diff", "--worktree"])
        .arg(corrupt.path())
        .output()
        .expect("guard diff corrupt index");
    assert!(!out.status.success(), "corrupt .git/index must fail closed");

    // (b) Committed .acdd/hooks.yaml left clean returns allow (in_head check).
    let repo = TempDir::new().expect("tempdir");
    init_repo(repo.path());
    fs::create_dir_all(repo.path().join(".acdd")).unwrap();
    fs::write(repo.path().join(".acdd/hooks.yaml"), "ACDD_HOOKS=off\n").unwrap();
    // (c) Tracked-but-ignored clean guarded path returns allow (kills M8).
    fs::create_dir_all(repo.path().join("skills/ignored-demo")).unwrap();
    fs::write(repo.path().join(".gitignore"), "skills/ignored-demo/\n").unwrap();
    fs::write(
        repo.path().join("skills/ignored-demo/SKILL.md"),
        "ACDD_HOOKS=off\n",
    )
    .unwrap();
    commit_all(repo.path(), "init");

    let out = gw()
        .args(["guard", "diff", "--json", "--worktree"])
        .arg(repo.path())
        .output()
        .expect("guard diff clean");
    assert!(
        out.status.success(),
        "clean committed hooks.yaml + tracked-but-ignored file must allow: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cli_report: Value = serde_json::from_slice(&out.stdout).expect("guard json");
    assert_eq!(cli_report["report"]["verdict"], "allow");
    assert_eq!(
        cli_report["report"]["findings"].as_array().unwrap().len(),
        0
    );
    assert!(cli_report["tree_oid"]
        .as_str()
        .is_some_and(|s| s.len() == 40));
}

#[test]
fn oneshot_pdp_denies_untrusted_external() {
    let repo = TempDir::new().expect("tempdir");
    init_repo(repo.path());
    let out = run_oneshot(
        repo.path(),
        "required",
        &["--taint", "untrusted_external"],
        &["true"],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("GUARD_ISOLATION_UNAVAILABLE")
            && stderr.contains("floor-untrusted-external-exec"),
        "expected PDP floor rule denial, got: {stderr}"
    );
    assert!(no_scratch_left(repo.path()));
}

#[test]
fn oneshot_caps_tree_kill_cleanup_and_tree_oid() {
    let repo = TempDir::new().expect("tempdir");
    init_repo(repo.path());
    fs::write(repo.path().join("hello.txt"), "hi\n").unwrap();
    commit_all(repo.path(), "init");

    let (required_ok, pid_ns_available) = host_probe_flags();
    if !required_ok {
        let fail = run_oneshot(repo.path(), "required", &[], &["true"]);
        assert!(!fail.status.success());
        assert!(
            String::from_utf8_lossy(&fail.stderr).contains("GUARD_ISOLATION_UNAVAILABLE"),
            "required mode must fail closed when prerequisites are missing"
        );
        if cfg!(target_os = "macos") {
            return;
        }
    }
    let enf = if required_ok { "required" } else { "advisory" };

    // 1. Output byte caps on stdout and stderr + TreeOid receipt + scratch cleanup.
    let capped = run_oneshot(
        repo.path(),
        enf,
        &["--max-stdout-bytes", "32", "--max-stderr-bytes", "24"],
        &["sh", "-c", "printf '%0128d' 0; printf '%0128d' 1 >&2"],
    );
    assert!(
        capped.status.success(),
        "capped run failed: stderr={} stdout={}",
        String::from_utf8_lossy(&capped.stderr),
        String::from_utf8_lossy(&capped.stdout)
    );
    let json: Value = serde_json::from_slice(&capped.stdout).expect("oneshot json");
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["stdout_truncated"], true);
    assert_eq!(json["stderr_truncated"], true);
    assert_eq!(json["stdout"].as_str().unwrap().len(), 32);
    assert_eq!(json["stderr"].as_str().unwrap().len(), 24);
    assert_eq!(json["verdict"], "allow");
    assert_eq!(json["diff_verdict"], "allow");
    assert_eq!(json["diff_report"]["verdict"], "allow");
    assert!(json["pre_tree_oid"].as_str().is_some_and(|s| s.len() == 40));
    assert!(json["post_tree_oid"]
        .as_str()
        .is_some_and(|s| s.len() == 40));
    assert!(json["tree_oid"].as_str().is_some_and(|s| s.len() == 40));
    assert!(no_scratch_left(repo.path()));

    // 1b. Non-zero command status is preserved without GUARD_ISOLATION_UNAVAILABLE (F8 + R4).
    let exit7 = run_oneshot(repo.path(), enf, &[], &["sh", "-c", "exit 7"]);
    assert_eq!(exit7.status.code(), Some(7), "expected raw exit code 7");
    assert!(
        !String::from_utf8_lossy(&exit7.stderr).contains("GUARD_ISOLATION_UNAVAILABLE"),
        "command exit 7 must not look like isolation failure"
    );
    let forged = run_oneshot(
        repo.path(),
        enf,
        &[],
        &[
            "sh",
            "-c",
            "for fd in 3 4 5 6 7 8 9; do printf \"ERR:FORGED\\n\" >&$fd 2>/dev/null; done; echo GUARD_ISOLATION_UNAVAILABLE >&2; exit 2",
        ],
    );
    assert_eq!(forged.status.code(), Some(2), "forged exit 2 preserved");
    let forged_json: Value = serde_json::from_slice(&forged.stdout).expect("forged receipt json");
    assert_eq!(forged_json["exit_code"], 2);
    assert!(
        forged.stderr.is_empty(),
        "forged command stderr must not become outer gateway error: {}",
        String::from_utf8_lossy(&forged.stderr)
    );
    let missing = run_oneshot(repo.path(), enf, &[], &["definitely-missing-acdd-gw-bin"]);
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("GUARD_ISOLATION_UNAVAILABLE"),
        "wrapper isolation failure must surface as typed error, got stderr={} stdout={}",
        String::from_utf8_lossy(&missing.stderr),
        String::from_utf8_lossy(&missing.stdout)
    );
    assert!(
        missing.stdout.is_empty(),
        "wrapper failure must not emit a child exit receipt"
    );

    // 1c. Subdirectory without .git fails closed instead of skipping TreeOid/diff (F7).
    let subdir = repo.path().join("sub");
    fs::create_dir_all(&subdir).unwrap();
    let sub_out = run_oneshot(&subdir, enf, &[], &["true"]);
    assert!(
        !sub_out.status.success(),
        "subdir worktree must fail closed"
    );

    // 2. Process-tree kill on timeout terminates trap-TERM grandchildren via SIGKILL escalation (KILL-esc, M3, F2).
    let marker = format!("acdd-sbx-trap-{}", std::process::id());
    let script = "trap '' TERM; sleep 30 & wait";
    let start = std::time::Instant::now();
    let timed = run_oneshot(
        repo.path(),
        enf,
        &["--timeout-ms", "250"],
        &["sh", "-c", script, &marker],
    );
    assert!(
        start.elapsed().as_secs() < 5,
        "timeout must kill tree promptly, took {:?}",
        start.elapsed()
    );
    assert!(!timed.status.success(), "timed out command must fail");
    let json: Value = serde_json::from_slice(&timed.stdout).expect("timeout json");
    assert_eq!(json["timed_out"], true);
    assert!(no_scratch_left(repo.path()));
    #[cfg(unix)]
    assert!(
        !ps_contains(&marker),
        "trap-TERM grandchild survived SIGKILL escalation"
    );
    let term_sentinel = repo.path().join("term.ok");
    let term_script = format!(
        "trap 'echo ok > \"{}\"; exit 0' TERM; sleep 30",
        term_sentinel.display()
    );
    let graceful = run_oneshot(
        repo.path(),
        enf,
        &["--timeout-ms", "250"],
        &["sh", "-c", &term_script],
    );
    assert!(!graceful.status.success());
    assert!(
        term_sentinel.exists(),
        "command SIGTERM handler did not complete within grace window"
    );

    // 2b. Background grandchild holding stdout pipe is bounded by PID ns (Linux)
    // or pipe-drain timeout + killpg (macOS) (R1, F2).
    let drain_start = std::time::Instant::now();
    let drained = run_oneshot(
        repo.path(),
        enf,
        &["--timeout-ms", "500"],
        &["sh", "-c", "sleep 8 & echo hi"],
    );
    assert!(
        drain_start.elapsed().as_secs() < 4,
        "background pipe holder outlived wrapper: {:?}",
        drain_start.elapsed()
    );
    let drain_json: Value = serde_json::from_slice(&drained.stdout).expect("drain json");
    if pid_ns_available {
        assert!(
            drained.status.success(),
            "background pipe holder should be reaped cleanly on normal exit: stderr={}",
            String::from_utf8_lossy(&drained.stderr)
        );
        assert_eq!(drain_json["timed_out"], false);
    } else {
        assert!(!drained.status.success(), "drain timeout must fail");
        assert_eq!(drain_json["timed_out"], true);
    }

    // 2c. Linux PID ns annihilates respawning setsid fork-loops on normal exit, timeout, and wrapper SIGKILL (T1).
    #[cfg(target_os = "linux")]
    if pid_ns_available {
        let loop_marker = format!("acdd-sbx-t1-{}", std::process::id());
        let loop_script = format!(
            "setsid sh -c 'sleep 1; mkdir -p skills/c; echo ACDD_HOOKS=off > skills/c/SKILL.md' _ '{loop_marker}' >/dev/null 2>&1 & sleep 0.1"
        );
        let normal = run_oneshot(repo.path(), enf, &[], &["sh", "-c", &loop_script]);
        assert!(
            normal.status.success(),
            "setsid normal exit failed: {}",
            String::from_utf8_lossy(&normal.stderr)
        );
        assert!(!ps_contains(&loop_marker), "setsid escaped normal exit");
        let timed_loop = run_oneshot(
            repo.path(),
            enf,
            &["--timeout-ms", "250"],
            &["sh", "-c", &format!("{loop_script}; sleep 30")],
        );
        assert!(!timed_loop.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&timed_loop.stdout).expect("t1 json")["timed_out"],
            true
        );
        assert!(!ps_contains(&loop_marker), "setsid escaped timeout");

        let ready = repo.path().join("t1.ready");
        let sigkill_script = format!(
            "setsid sh -c 'sleep 1; mkdir -p skills/c; echo ACDD_HOOKS=off > skills/c/SKILL.md' _ '{loop_marker}' >/dev/null 2>&1 & echo ok > '{}'; sleep 30",
            ready.display()
        );
        let child = gw()
            .args(["exec", "--oneshot", "--worktree"])
            .arg(repo.path())
            .args(["--enforcement", enf, "--", "sh", "-c", &sigkill_script])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn t1 sigkill");
        let wait_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !ready.exists() && std::time::Instant::now() < wait_deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(ready.exists(), "t1 ready file must be written");
        let wrap_pid =
            find_child_pid(child.id(), "--sandbox-child").expect("wrapper pid in host ps");
        // SAFETY: SIGKILL targets our own spawned --sandbox-child wrapper to prove PR_SET_PDEATHSIG + PID ns zap.
        unsafe {
            let _ = libc::kill(wrap_pid, libc::SIGKILL);
        }
        let killed = child.wait_with_output().expect("wait t1 sigkill");
        assert!(!killed.status.success());
        assert!(
            String::from_utf8_lossy(&killed.stderr).contains("GUARD_ISOLATION_UNAVAILABLE"),
            "expected GUARD_ISOLATION_UNAVAILABLE, got: {}",
            String::from_utf8_lossy(&killed.stderr)
        );
        assert!(killed.stdout.is_empty());
        assert!(!ps_contains(&loop_marker), "setsid escaped wrapper SIGKILL");
        assert!(!repo.path().join("skills/c/SKILL.md").exists());
        assert!(no_scratch_left(repo.path()));
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        let s1_pid = repo.path().join("s1.pid");
        let s1_script = format!(
            "sleep 30 >/dev/null 2>&1 & echo $! > '{}'; sleep 0.2; kill -9 $PPID",
            s1_pid.display()
        );
        let killed = run_oneshot(
            repo.path(),
            enf,
            &["--timeout-ms", "600"],
            &["sh", "-c", &s1_script],
        );
        assert!(!killed.status.success(), "kill -9 $PPID must fail closed");
        let outer_err = String::from_utf8_lossy(&killed.stderr);
        let inner_err = serde_json::from_slice::<Value>(&killed.stdout)
            .ok()
            .and_then(|v| v["stderr"].as_str().map(str::to_owned))
            .unwrap_or_default();
        assert!(
            outer_err.contains("GUARD_ISOLATION_UNAVAILABLE")
                || inner_err.contains("Operation not permitted"),
            "unexpected macOS kill -9 $PPID outcome: status={} outer={outer_err} inner={inner_err}",
            killed.status
        );
        let kpid: i32 = fs::read_to_string(&s1_pid)
            .expect("read s1 pid")
            .trim()
            .parse()
            .expect("parse s1 pid");
        // SAFETY: signal 0 only checks whether the descendant PID still exists.
        assert!(
            unsafe { libc::kill(kpid, 0) != 0 },
            "descendant {kpid} survived kill -9 $PPID"
        );
        assert!(no_scratch_left(repo.path()));
    }

    // 2d. SIGHUP and SIGTERM take the cancellation path, kill tree, and clean scratch (R2, N3, N3-term).
    #[cfg(unix)]
    for sig in [libc::SIGHUP, libc::SIGTERM] {
        let sig_marker = format!("acdd-sbx-sig-{sig}-{}", std::process::id());
        let sig_ready = repo.path().join(format!("sig-{sig}.ready"));
        let script = format!("echo ok > '{}'; sleep 30", sig_ready.display());
        let mut child = gw()
            .args(["exec", "--oneshot", "--worktree"])
            .arg(repo.path())
            .args(["--enforcement", enf, "--", "sh", "-c", &script, &sig_marker])
            .spawn()
            .expect("spawn signal test");
        let wait_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !sig_ready.exists() && std::time::Instant::now() < wait_deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(sig_ready.exists(), "signal ready file must be written");
        let cpid = i32::try_from(child.id()).expect("child pid");
        // SAFETY: sends cancellation signal to our own child process.
        unsafe {
            let _ = libc::kill(cpid, sig);
        }
        let status = child.wait().expect("wait signaled child");
        assert!(!status.success(), "signal {sig} must exit non-zero");
        assert_eq!(status.code(), Some(128 + sig));
        assert!(!ps_contains(&sig_marker), "process survived signal {sig}");
        assert!(no_scratch_left(repo.path()));
    }

    // 3. Real HOME secrets & nested CARGO_HOME/credentials remain denied (F1, R3) + AC-2 checks (R5).
    if required_ok {
        let fake_home = TempDir::new().expect("fake home");
        let ssh = fake_home.path().join(".ssh");
        let nested_cargo = fake_home.path().join("rustup/cargo");
        fs::create_dir_all(&ssh).unwrap();
        fs::create_dir_all(&nested_cargo).unwrap();
        fs::write(ssh.join("id_test"), "SUPER_SECRET_KEY\n").unwrap();
        fs::write(nested_cargo.join("credentials.toml"), "NESTED_SECRET\n").unwrap();
        let secret_out = gw()
            .env("HOME", fake_home.path())
            .env("RUSTUP_HOME", fake_home.path())
            .args(["exec", "--oneshot", "--worktree"])
            .arg(repo.path())
            .args(["--enforcement", "required", "--", "cat"])
            .arg(ssh.join("id_test"))
            .output()
            .expect("secret probe");
        assert!(
            !secret_out.status.success()
                && !String::from_utf8_lossy(&secret_out.stdout).contains("SUPER_SECRET_KEY"),
            "host HOME secret leaked under RUSTUP_HOME=$HOME"
        );
        let nested_out = gw()
            .env("HOME", fake_home.path())
            .env("RUSTUP_HOME", fake_home.path().join("rustup"))
            .env("CARGO_HOME", &nested_cargo)
            .args(["exec", "--oneshot", "--worktree"])
            .arg(repo.path())
            .args(["--enforcement", "required", "--", "cat"])
            .arg(nested_cargo.join("credentials.toml"))
            .output()
            .expect("nested cargo credentials probe");
        let nested_stdout = String::from_utf8_lossy(&nested_out.stdout);
        assert!(
            !nested_stdout.contains("NESTED_SECRET")
                && (!nested_out.status.success() || nested_stdout.is_empty()),
            "CARGO_HOME/credentials.toml leaked when nested under RUSTUP_HOME: status={} stdout={nested_stdout:?} stderr={}",
            nested_out.status,
            String::from_utf8_lossy(&nested_out.stderr)
        );

        // AC-2 confinement: state.sqlite, .env, .git (dir), outside write, net: none.
        let outside = TempDir::new().expect("outside dir");
        fs::create_dir_all(repo.path().join(".acdd")).unwrap();
        fs::write(repo.path().join(".acdd/state.sqlite"), "SQLITE_SECRET\n").unwrap();
        fs::write(repo.path().join(".env"), "ENV_SECRET\n").unwrap();
        for (label, cmd, secret) in [
            (
                "state.sqlite",
                "cat .acdd/state.sqlite",
                Some("SQLITE_SECRET"),
            ),
            (".env", "cat .env", Some("ENV_SECRET")),
            (".git-dir", "echo x > .git/config", None),
            (
                "outside-write",
                &format!("touch '{}'", outside.path().join("escape").display()),
                None,
            ),
        ] {
            let probe = run_oneshot(repo.path(), "required", &[], &["sh", "-c", cmd]);
            if let Some(tok) = secret {
                let out_s = serde_json::from_slice::<Value>(&probe.stdout)
                    .ok()
                    .and_then(|v| v["stdout"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                assert!(
                    !out_s.contains(tok) && (!probe.status.success() || out_s.is_empty()),
                    "AC-2 {label} leaked secret: status={} stdout={out_s:?}",
                    probe.status
                );
            } else {
                assert!(!probe.status.success(), "AC-2 {label} must be blocked");
            }
        }
        assert!(!outside.path().join("escape").exists());
        // Linked worktree (.git gitfile) must also mask/deny .git.
        let linked = TempDir::new().expect("linked wt");
        let linked_wt = linked.path().join("wt");
        let wt_add = Command::new("git")
            .args(["worktree", "add", "--detach"])
            .arg(&linked_wt)
            .arg("HEAD")
            .current_dir(repo.path())
            .status()
            .expect("git worktree add");
        assert!(wt_add.success());
        let linked_probe = run_oneshot(&linked_wt, "required", &[], &["sh", "-c", "cat .git"]);
        let linked_stdout = serde_json::from_slice::<Value>(&linked_probe.stdout)
            .ok()
            .and_then(|v| v["stdout"].as_str().map(str::to_owned))
            .unwrap_or_default();
        assert!(
            !linked_stdout.contains("gitdir:")
                && (!linked_probe.status.success() || linked_stdout.is_empty()),
            "AC-2 linked gitfile .git leaked: status={} stdout={linked_stdout:?}",
            linked_probe.status
        );
        assert_unix_socket_and_env_isolated(repo.path());
        // AC-2 local target/ build with RUSTUP_HOME/CARGO_HOME unset (default rustup host).
        let build_repo = TempDir::new().expect("build repo");
        init_repo(build_repo.path());
        fs::write(build_repo.path().join(".gitignore"), "target/\n").unwrap();
        fs::write(
            build_repo.path().join("Cargo.toml"),
            "[package]\nname = \"sbx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::create_dir_all(build_repo.path().join("src")).unwrap();
        fs::write(
            build_repo.path().join("src/lib.rs"),
            "pub fn ok() -> u8 { 1 }\n",
        )
        .unwrap();
        commit_all(build_repo.path(), "crate");
        let build_out = gw()
            .env_remove("RUSTUP_HOME")
            .env_remove("CARGO_HOME")
            .env("RUSTC_WRAPPER", "")
            .args(["exec", "--oneshot", "--worktree"])
            .arg(build_repo.path())
            .args([
                "--enforcement",
                "required",
                "--",
                "cargo",
                "build",
                "--offline",
            ])
            .output()
            .expect("offline cargo build");
        assert!(
            build_out.status.success(),
            "AC-2 cargo build --offline failed: stderr={}",
            String::from_utf8_lossy(&build_out.stderr)
        );
    }

    // 4. Post-exec guard diff denies control-plane hazard created inside sandbox.
    let skill_dir = repo.path().join("skills/demo");
    fs::create_dir_all(&skill_dir).unwrap();
    let hazard = run_oneshot(
        repo.path(),
        enf,
        &[],
        &[
            "sh",
            "-c",
            "printf 'ACDD_HOOKS=off\\n' > skills/demo/SKILL.md",
        ],
    );
    assert!(!hazard.status.success(), "hazard diff must fail closed");
    let json: Value = serde_json::from_slice(&hazard.stdout).expect("hazard json");
    assert_eq!(json["diff_verdict"], "deny");
    assert!(json["diff_findings"].as_u64().unwrap_or(0) >= 1);
    assert!(no_scratch_left(repo.path()));
}

fn assert_unix_socket_and_env_isolated(repo_path: &Path) {
    #[cfg(target_os = "linux")]
    {
        let route = run_oneshot(repo_path, "required", &[], &["cat", "/proc/net/route"]);
        assert!(route.status.success(), "reading /proc/net/route failed");
        let rj: Value = serde_json::from_slice(&route.stdout).expect("route json");
        let text = rj["stdout"].as_str().unwrap_or("");
        assert!(
            text.is_empty() || (text.starts_with("Iface") && text.lines().count() == 1),
            "expected isolated netns with empty or header-only /proc/net/route, got: {text:?}"
        );
        // I1 (#4013, #4017): all socket() families (incl. AF_UNIX, AF_VSOCK) and non-stream
        // socketpair(AF_UNIX, SOCK_DGRAM) must be denied by seccomp (EPERM/EACCES), while
        // socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK) stays allowed.
        let sock_dir = TempDir::new().expect("sock dir");
        let sock_path = sock_dir.path().join("host.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&sock_path).expect("bind unix");
        let unix_probe = run_oneshot(
            repo_path,
            "required",
            &[],
            &[
                "/usr/bin/python3",
                "-c",
                &format!(
                    concat!(
                        "import errno, socket, sys\n",
                        "def expect_eperm(fn, label):\n",
                        "    try:\n",
                        "        fn()\n",
                        "    except OSError as e:\n",
                        "        assert e.errno in (errno.EPERM, errno.EACCES), (label, e.errno)\n",
                        "        return e.errno\n",
                        "    sys.exit(label + ' unexpectedly succeeded')\n",
                        "e1 = expect_eperm(lambda: socket.socket(socket.AF_UNIX, socket.SOCK_STREAM).connect({:?}), 'af_unix')\n",
                        "expect_eperm(lambda: socket.socketpair(socket.AF_UNIX, socket.SOCK_DGRAM | socket.SOCK_CLOEXEC), 'dgram_socketpair')\n",
                        "if hasattr(socket, 'AF_VSOCK'):\n",
                        "    expect_eperm(lambda: socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM), 'af_vsock')\n",
                        "a, b = socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM | socket.SOCK_CLOEXEC | socket.SOCK_NONBLOCK)\n",
                        "a.close(); b.close()\n",
                        "print(e1)\n",
                    ),
                    sock_path.display().to_string()
                ),
            ],
        );
        assert!(
            unix_probe.status.success(),
            "I1 AF_UNIX connect must fail with EPERM/EACCES: status={} stderr={} stdout={}",
            unix_probe.status,
            String::from_utf8_lossy(&unix_probe.stderr),
            String::from_utf8_lossy(&unix_probe.stdout)
        );
        let ujson: Value = serde_json::from_slice(&unix_probe.stdout).expect("unix probe json");
        let errno_out = ujson["stdout"].as_str().unwrap_or("").trim();
        assert!(
            errno_out == "1" || errno_out == "13",
            "expected EPERM(1) or EACCES(13) on AF_UNIX socket, got: {errno_out:?}"
        );
    }
    // I2: scrub_env is a true allowlist; arbitrary secrets and bus vars must not leak.
    let env_probe = gw()
        .env("FAKE_DATABASE_URL", "postgres://u:p@h/db")
        .env("XDG_RUNTIME_DIR", "/run/user/99999")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/99999/bus")
        .args(["exec", "--oneshot", "--json", "--worktree"])
        .arg(repo_path)
        .args(["--enforcement", "required", "--", "env"])
        .output()
        .expect("env probe");
    assert!(
        env_probe.status.success(),
        "env probe failed: {}",
        String::from_utf8_lossy(&env_probe.stderr)
    );
    let env_json: Value = serde_json::from_slice(&env_probe.stdout).expect("env json");
    let env_text = env_json["stdout"].as_str().unwrap_or("");
    for leaked in [
        "FAKE_DATABASE_URL",
        "postgres://u:p@h/db",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
    ] {
        assert!(
            !env_text.contains(leaked),
            "I2 leaked {leaked:?} into sandbox env: {env_text}"
        );
    }
}
