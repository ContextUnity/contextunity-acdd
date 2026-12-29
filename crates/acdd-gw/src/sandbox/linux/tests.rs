//! Pure in-memory unit tests for Linux sandbox plan builders (zero tempdirs/FS mutations).

use super::landlock::build_landlock_plan;
use super::namespaces::{
    build_overmount_plan, classify_overmount_kind, OvermountEntry, OvermountKind,
};
use super::rlimits::build_rlimit_plan;
use super::seccomp::{build_seccomp_filter, AUDIT_ARCH_AARCH64, AUDIT_ARCH_X86_64};
use crate::sandbox::policy::{
    SandboxEnforcement, SandboxExclusions, SandboxGitEntryKind, SandboxNetworkMode, SandboxPolicy,
    SandboxResourceLimits,
};
use crate::sandbox::probe::LandlockAbiVersion;
use acdd_core::contracts::guard::TaintClass;
use std::path::{Path, PathBuf};

fn sample_policy() -> SandboxPolicy {
    SandboxPolicy {
        worktree_root: PathBuf::from("/repo"),
        enforcement: SandboxEnforcement::Required,
        network: SandboxNetworkMode::None,
        taint: TaintClass::Trusted,
        resource_limits: SandboxResourceLimits::default(),
        ro_toolchain_prefixes: vec![PathBuf::from("/opt/rustup")],
        exclusions: SandboxExclusions {
            git_entry: SandboxGitEntryKind::Directory,
            denied_paths: Vec::new(),
            overmount_targets: Vec::new(),
        },
        env_allowlist: Vec::new(),
    }
}

#[test]
fn landlock_plan_abi_matrix() {
    let policy = sample_policy();
    let expected_ro: Vec<PathBuf> = [
        "/usr",
        "/bin",
        "/sbin",
        "/lib",
        "/lib64",
        "/etc",
        "/proc",
        "/dev",
        "/opt/rustup",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect();
    for (abi, deny_tcp) in [
        (LandlockAbiVersion::V1, false),
        (LandlockAbiVersion::V2, false),
        (LandlockAbiVersion::V3, false),
        (LandlockAbiVersion::V4, true),
    ] {
        let plan = build_landlock_plan(&policy, abi);
        assert_eq!(plan.abi, abi);
        assert_eq!(plan.deny_tcp, deny_tcp);
        assert_eq!(plan.ro_paths, expected_ro);
        assert_eq!(plan.rw_paths, vec![PathBuf::from("/repo")]);
    }
}

#[test]
fn overmount_kind_matrix() {
    let root = Path::new("/repo");
    let git_path = Path::new("/repo/.git");
    let linked = SandboxGitEntryKind::LinkedGitFile {
        gitdir: PathBuf::from("/main/.git/worktrees/wt"),
    };
    assert_eq!(
        classify_overmount_kind(git_path, root, &SandboxGitEntryKind::Directory, None),
        Some(OvermountKind::Directory)
    );
    assert_eq!(
        classify_overmount_kind(git_path, root, &linked, None),
        Some(OvermountKind::File)
    );
    assert_eq!(
        classify_overmount_kind(Path::new("/main/.git/worktrees/wt"), root, &linked, None),
        Some(OvermountKind::Directory)
    );
    assert_eq!(
        classify_overmount_kind(git_path, root, &SandboxGitEntryKind::Absent, None),
        None
    );
    assert_eq!(
        classify_overmount_kind(Path::new("/repo/.env"), root, &linked, Some(false)),
        Some(OvermountKind::File)
    );
    let mut policy = sample_policy();
    policy.exclusions.git_entry = linked;
    policy.exclusions.overmount_targets = vec![
        PathBuf::from("/repo/.git"),
        PathBuf::from("/main/.git/worktrees/wt"),
    ];
    assert_eq!(
        build_overmount_plan(&policy),
        vec![
            OvermountEntry {
                path: PathBuf::from("/repo/.git"),
                kind: OvermountKind::File
            },
            OvermountEntry {
                path: PathBuf::from("/main/.git/worktrees/wt"),
                kind: OvermountKind::Directory
            },
        ]
    );
    #[cfg(target_os = "linux")]
    assert_eq!(
        super::namespaces::SANDBOX_CLONE_FLAGS,
        libc::CLONE_NEWUSER | libc::CLONE_NEWNET | libc::CLONE_NEWNS | libc::CLONE_NEWPID
    );
}

#[test]
fn seccomp_filter_and_rlimits_matrix() {
    let x86 = build_seccomp_filter(AUDIT_ARCH_X86_64).unwrap();
    let arm = build_seccomp_filter(AUDIT_ARCH_AARCH64).unwrap();
    // x86_64 has 2 extra instructions rejecting x32 ABI syscalls (bit 30 set).
    assert_eq!(x86.len(), arm.len() + 2);
    assert!(x86.len() > 28);
    assert_eq!(x86[1].k, AUDIT_ARCH_X86_64);
    assert_eq!(arm[1].k, AUDIT_ARCH_AARCH64);
    assert_eq!(x86[4].k, 0x4000_0000);
    assert_eq!(x86[5].k, 0x8000_0000);
    // Verify every denied-syscall (incl. SYS_socket) and socketpair() deny jump lands on EPERM.
    for (label, prog, nr_start, sp_start) in [("x86", &x86, 6, 28), ("arm", &arm, 4, 26)] {
        let last_idx = prog.len() - 1;
        assert_eq!(prog[last_idx].k, 0x0005_0001, "{label} missing EPERM ret");
        for (pc, insn) in prog.iter().enumerate().skip(nr_start).take(22) {
            assert_eq!(
                pc + 1 + usize::from(insn.jt),
                last_idx,
                "{label} bad nr jt at pc={pc}"
            );
        }
        // socketpair(AF_UNIX, SOCK_STREAM | SOCK_SEQPACKET) check jumps on mismatch to EPERM.
        assert_eq!(
            sp_start + 3 + 1 + usize::from(prog[sp_start + 3].jf),
            last_idx
        );
        assert_eq!(
            sp_start + 7 + 1 + usize::from(prog[sp_start + 7].jf),
            last_idx
        );
        assert_eq!(prog[sp_start + 3].k, 1, "{label} socketpair AF_UNIX");
        assert_eq!(prog[sp_start + 5].k, 0xfff7_f7ff, "{label} type mask");
        assert_eq!(prog[sp_start + 6].k, 1, "{label} socketpair SOCK_STREAM");
        assert_eq!(prog[sp_start + 7].k, 5, "{label} socketpair SOCK_SEQPACKET");
    }
    let x86_denied: Vec<u32> = x86.iter().skip(6).take(22).map(|i| i.k).collect();
    let arm_denied: Vec<u32> = arm.iter().skip(4).take(22).map(|i| i.k).collect();
    for nr in [101, 165, 166, 155, 161, 308, 272, 321, 425, 41] {
        assert!(x86_denied.contains(&nr), "x86 missing deny nr={nr}");
    }
    for nr in [117, 40, 39, 41, 51, 268, 97, 280, 425, 198] {
        assert!(arm_denied.contains(&nr), "arm missing deny nr={nr}");
    }
    assert_eq!(x86[28].k, 53, "x86 socketpair nr");
    assert_eq!(arm[26].k, 199, "arm socketpair nr");
    assert!(build_seccomp_filter(0xdead_beef).is_err());

    let low = build_rlimit_plan(&SandboxResourceLimits {
        max_open_files: 1,
        max_memory_bytes: 1,
        max_processes: 1,
        ..SandboxResourceLimits::default()
    });
    assert_eq!(
        (low.core_bytes, low.nofile, low.fsize_bytes, low.nproc),
        (0, 64, 16 * 1024 * 1024, 16)
    );
    let high = build_rlimit_plan(&SandboxResourceLimits {
        max_open_files: u64::MAX,
        max_memory_bytes: u64::MAX,
        max_processes: u64::MAX,
        ..SandboxResourceLimits::default()
    });
    assert_eq!(
        (high.core_bytes, high.nofile, high.fsize_bytes, high.nproc),
        (0, 65_536, 16 * 1024 * 1024 * 1024, 4_096)
    );

    #[cfg(target_os = "linux")]
    {
        let (rd, wr) = super::make_cloexec_pipe().unwrap();
        super::write_stage_err(wr, super::PreExecStage::Namespaces, libc::EPERM);
        // SAFETY: rd and wr are valid pipe descriptors created above.
        unsafe { libc::close(wr) };
        let got = super::read_stage_err(rd);
        // SAFETY: rd is closed after reading the stage error packet.
        unsafe { libc::close(rd) };
        assert_eq!(got, Some(("namespaces", libc::EPERM)));
        assert!(super::landlock::prepare_landlock(
            &build_landlock_plan(&sample_policy(), LandlockAbiVersion::V4),
            true,
        )
        .is_err());
        let caps = super::SandboxProvider::probe(&super::LinuxSandboxBackend);
        let mut live = sample_policy();
        live.worktree_root = PathBuf::from("/usr");
        live.exclusions.git_entry = SandboxGitEntryKind::Absent;
        let sh = |script: &str, arg: &str| crate::sandbox::policy::SandboxCommand {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into(), "_".into(), arg.into()],
            env: Vec::new(),
        };
        if caps.landlock_abi == LandlockAbiVersion::Unsupported
            || caps.userns != crate::sandbox::probe::UserNsStatus::Available
            || caps.seccomp != crate::sandbox::probe::SeccompStatus::Available
        {
            let err =
                super::SandboxProvider::spawn(&super::LinuxSandboxBackend, &live, &sh("true", ""))
                    .unwrap_err();
            assert_eq!(
                err.code,
                acdd_core::errors::ErrorCode::GuardIsolationUnavailable
            );
        } else {
            let host_ns = std::fs::read_link("/proc/self/ns/net")
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let in_fork = |f: &dyn Fn() -> i32| {
                // SAFETY: fork produces a single-threaded child for unshare(CLONE_NEWUSER|CLONE_NEWPID).
                let pid = unsafe { libc::fork() };
                assert!(pid >= 0);
                if pid == 0 {
                    // SAFETY: _exit avoids flushing parent buffers.
                    unsafe { libc::_exit(f()) };
                }
                let mut st = 0;
                // SAFETY: waitpid collects our own forked child.
                assert_eq!(unsafe { libc::waitpid(pid, &mut st, 0) }, pid);
                assert!(libc::WIFEXITED(st));
                libc::WEXITSTATUS(st)
            };
            assert_eq!(
                in_fork(&|| {
                    super::SandboxProvider::spawn(
                        &super::LinuxSandboxBackend,
                        &live,
                        &sh("test \"$(readlink /proc/self/ns/net)\" != \"$1\"", &host_ns),
                    )
                    .unwrap()
                    .exit_code
                }),
                0
            );
            assert_ne!(
                in_fork(&|| {
                    super::SandboxProvider::spawn(
                        &super::LinuxSandboxBackend,
                        &live,
                        &sh(
                            "/usr/bin/python3 -c 'import socket; socket.socket(2,2)'",
                            "",
                        ),
                    )
                    .unwrap()
                    .exit_code
                }),
                0
            );
            live.exclusions.git_entry = SandboxGitEntryKind::Directory;
            live.exclusions.overmount_targets = vec![PathBuf::from("/usr/.git")];
            assert_eq!(
                in_fork(&|| i32::from(
                    !super::SandboxProvider::spawn(
                        &super::LinuxSandboxBackend,
                        &live,
                        &sh("true", "")
                    )
                    .is_err_and(|e| e.message.contains("namespaces"))
                )),
                0
            );
        }
    }
}
