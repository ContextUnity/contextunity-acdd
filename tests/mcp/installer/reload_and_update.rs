#[cfg(target_os = "linux")]
use super::{assert_no_pending_sighup_and_resume, release_fixture, stop_and_wait_proc};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use super::{wait_nonserver_command_exit, CommandCleanup, InstallerHarness, ReleaseIntegrity};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::common::mcp_client::StdioClient;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use serde_json::json;
#[cfg(target_os = "macos")]
use std::os::fd::FromRawFd;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::{
    fs,
    io::Read,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{fs::MetadataExt, net::UnixStream},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
#[cfg(target_os = "linux")]
use std::{thread, time::Instant};

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn spawn_serve_client(installer: &InstallerHarness, executable: &Path) -> StdioClient {
    let mut command = Command::new(executable);
    command
        .arg("serve")
        .current_dir(&installer.project)
        .env_clear()
        .env("HOME", &installer.home);
    StdioClient::with_command(&mut command).unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn update_reexecutes_default_configured_server_without_signaling_other_commands() {
    let installer = InstallerHarness::new(ReleaseIntegrity::Verified);
    let installed = installer.run(None);
    assert!(
        installed.status.success(),
        "initial installation: {installed:?}"
    );
    for skill in ["acdd", "user-skill"] {
        fs::create_dir_all(installer.home.join(".agents/skills").join(skill)).unwrap();
        fs::write(
            installer
                .home
                .join(".agents/skills")
                .join(skill)
                .join("SKILL.md"),
            "old skill content",
        )
        .unwrap();
    }
    fs::create_dir_all(installer.project.join("src")).unwrap();
    fs::write(
        installer.project.join("acdd.yaml"),
        "roots: [src]\nignore: [.acdd]\nresponse:\n  page_size: 7\n",
    )
    .unwrap();
    let config_before = fs::read(installer.project.join("acdd.yaml")).unwrap();
    let config = installer.config();
    let entry = &config["mcpServers"]["acdd"];
    let args: Vec<&str> = entry
        .get("args")
        .map(|args| {
            args.as_array()
                .unwrap()
                .iter()
                .map(|arg| arg.as_str().unwrap())
                .collect()
        })
        .unwrap_or_default();
    assert!(
        args.is_empty(),
        "this seam proves the supported no-subcommand MCP invocation"
    );
    let binary = PathBuf::from(entry["command"].as_str().unwrap());
    for (explicit, retained_image, foreign_name) in [
        (false, false, "foreign-binary"),
        (true, false, "foreign-binary"),
        (false, true, "acdd (deleted)"),
    ] {
        let retained = installer.workspace.path("retained-installed-image");
        let original_inode = fs::metadata(&binary).unwrap().ino();
        if retained_image {
            fs::hard_link(&binary, &retained).unwrap();
            assert_eq!(fs::metadata(&binary).unwrap().nlink(), 2);
        }
        let mut default_command = Command::new(&binary);
        if explicit {
            default_command
                .arg("--root")
                .arg(&installer.project)
                .arg("serve");
        }
        default_command
            .args(&args)
            .current_dir(&installer.project)
            .env_clear()
            .env("HOME", &installer.home);
        let mut default_server = StdioClient::with_command(&mut default_command).unwrap();
        let (_, initialized) = default_server.request("tools/list", json!({})).unwrap();
        assert!(initialized.get("result").is_some());
        let server_pid = default_server.child().id();
        let old_inode = fs::metadata(&binary).unwrap().ino();

        fs::write(
            installer.project.join("serve"),
            "bounded reader payload ".repeat(1800),
        )
        .unwrap();
        let (mut command_output, child_output) = UnixStream::pair().unwrap();
        command_output
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let capacity: libc::c_int = 4096;
        // SAFETY: child_output is a live socket; capacity is a valid integer socket option.
        let configured = unsafe {
            libc::setsockopt(
                child_output.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_SNDBUF,
                (&capacity as *const libc::c_int).cast(),
                libc::socklen_t::try_from(std::mem::size_of_val(&capacity)).unwrap(),
            )
        };
        assert_eq!(configured, 0, "configure bounded CLI stdout socket");
        let child_output: OwnedFd = child_output.into();
        let mut nonserver = CommandCleanup(
            Command::new(&binary)
                .args([
                    "--format", "json", "read", "serve", "--mode", "raw", "--detail", "full",
                ])
                .current_dir(&installer.project)
                .env_clear()
                .env("HOME", &installer.home)
                .stdout(Stdio::from(child_output))
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let mut first_byte = [0];
        command_output.read_exact(&mut first_byte).unwrap();
        assert_eq!(
            first_byte,
            [b'{'],
            "real read command started serializing its result"
        );
        assert!(
            nonserver.0.try_wait().unwrap().is_none(),
            "read command must remain blocked on stdout"
        );

        let foreign_binary = if retained_image {
            binary.with_file_name(foreign_name)
        } else {
            installer.workspace.path(foreign_name)
        };
        fs::copy(&binary, &foreign_binary).unwrap();
        assert_ne!(fs::metadata(&foreign_binary).unwrap().ino(), old_inode);
        let mut foreign_server = spawn_serve_client(&installer, &foreign_binary);
        let excluded_pids = [nonserver.0.id(), foreign_server.child().id()];
        for pid in excluded_pids {
            stop_and_wait_proc(pid);
        }

        let updated = installer.run(None);
        assert!(updated.status.success(), "update failed: {updated:?}");
        let replacement_inode = fs::metadata(&binary).unwrap().ino();
        if retained_image {
            assert_eq!(fs::metadata(&retained).unwrap().ino(), original_inode);
            assert_eq!(fs::metadata(&retained).unwrap().nlink(), 1);
        }
        assert_ne!(
            replacement_inode, old_inode,
            "installer must replace the running executable atomically"
        );
        let running_executable = PathBuf::from(format!("/proc/{server_pid}/exe"));
        let deadline = Instant::now() + Duration::from_secs(10);
        while fs::metadata(&running_executable).unwrap().ino() != replacement_inode
            && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            fs::metadata(&running_executable).unwrap().ino(),
            replacement_inode,
            "assertion failed: default configured MCP server did not exec the installed replacement"
        );
        let (_, listed) = default_server.request("tools/list", json!({})).unwrap();
        assert!(
            listed.get("result").is_some(),
            "default MCP stream did not survive update: {listed}"
        );
        assert_eq!(default_server.child().id(), server_pid);

        for pid in excluded_pids {
            assert_no_pending_sighup_and_resume(
                pid,
                &format!("assertion failed: reload signaled excluded child {pid}"),
            );
        }
        wait_nonserver_command_exit(&mut nonserver, command_output);
        let (_, foreign_list) = foreign_server.request("tools/list", json!({})).unwrap();
        assert!(
            foreign_list.get("result").is_some(),
            "foreign MCP session was disturbed"
        );
        assert_eq!(
            fs::read(installer.project.join("acdd.yaml")).unwrap(),
            config_before
        );
        assert_eq!(
            fs::read(installer.home.join(".agents/skills/acdd/SKILL.md")).unwrap(),
            fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/acdd/SKILL.md")).unwrap()
        );
        assert_eq!(
            fs::read_to_string(installer.home.join(".agents/skills/user-skill/SKILL.md")).unwrap(),
            "old skill content"
        );
        assert_eq!(
            fs::read_link(format!("/proc/{}/exe", foreign_server.child().id())).unwrap(),
            foreign_binary
        );
        drop(default_server);
        drop(foreign_server);
        fs::remove_file(&foreign_binary).unwrap();
        if retained_image {
            fs::remove_file(&retained).unwrap();
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn reload_excludes_foreign_executable_with_literal_deleted_suffix() {
    #[derive(Debug)]
    enum Topology {
        Linked,
        Hardlinked,
        Unlinked,
    }

    let installer = InstallerHarness::new(ReleaseIntegrity::Verified);
    for topology in [Topology::Linked, Topology::Hardlinked, Topology::Unlinked] {
        installer.seed_binary(&release_fixture().binary);
        let binary = installer.installed_binary();
        let foreign = binary.with_file_name("acdd (deleted)");
        fs::copy(&binary, &foreign).unwrap();
        let mut server = spawn_serve_client(&installer, &foreign);
        let (_, before) = server.request("tools/list", json!({})).unwrap();
        assert!(before.get("result").is_some());
        let pid = server.child().id();
        let executable = PathBuf::from(format!("/proc/{pid}/exe"));
        let links = match topology {
            Topology::Linked => 1,
            Topology::Hardlinked => {
                fs::hard_link(&foreign, installer.workspace.path("retained-foreign-image"))
                    .unwrap();
                2
            }
            Topology::Unlinked => {
                fs::remove_file(&foreign).unwrap();
                0
            }
        };
        assert_eq!(fs::metadata(&executable).unwrap().nlink(), links);
        let expected_path = if matches!(topology, Topology::Unlinked) {
            binary.with_file_name("acdd (deleted) (deleted)")
        } else {
            foreign.clone()
        };
        assert_eq!(fs::read_link(&executable).unwrap(), expected_path);
        stop_and_wait_proc(pid);

        let output = Command::new(&binary)
            .args(["--format", "json", "reload"])
            .current_dir(&installer.project)
            .env_clear()
            .env("HOME", &installer.home)
            .output()
            .unwrap();

        assert_no_pending_sighup_and_resume(
            pid,
            &format!(
                "reload signaled a foreign {topology:?} literal-suffix executable: {output:?}"
            ),
        );
        assert!(
            !output.status.success(),
            "only foreign servers exist: {output:?}"
        );
        assert_eq!(fs::read_link(&executable).unwrap(), expected_path);
        let (_, after) = server.request("tools/list", json!({})).unwrap();
        assert!(after.get("result").is_some());
        assert_eq!(server.child().id(), pid);
        drop(server);
        if foreign.exists() {
            fs::remove_file(&foreign).unwrap();
        }
        let retained = installer.workspace.path("retained-foreign-image");
        if retained.exists() {
            fs::remove_file(retained).unwrap();
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_update_executes_default_and_explicit_servers_with_confined_discovery() {
    use std::ptr;

    let installer = InstallerHarness::new(ReleaseIntegrity::Verified);
    let initial = installer.run(None);
    assert!(
        initial.status.success(),
        "initial installation: {initial:?}"
    );
    let config = installer.config();
    let entry = &config["mcpServers"]["acdd"];
    let binary = PathBuf::from(entry["command"].as_str().unwrap());
    let retained = installer.workspace.path("retained-installed-image");
    let args = entry
        .get("args")
        .map(|args| {
            args.as_array()
                .unwrap()
                .iter()
                .map(|arg| arg.as_str().unwrap())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    assert!(
        args.is_empty(),
        "exercise the actual generated default invocation"
    );
    let mut default_command = Command::new(&binary);
    default_command
        .args(&args)
        .current_dir(&installer.project)
        .env_clear()
        .env("HOME", &installer.home);
    let mut default_server = StdioClient::with_command(&mut default_command).unwrap();
    let mut explicit_command = Command::new(&binary);
    explicit_command
        .arg("--root")
        .arg(&installer.project)
        .arg("serve")
        .current_dir(&installer.project)
        .env_clear()
        .env("HOME", &installer.home);
    let mut explicit_server = StdioClient::with_command(&mut explicit_command).unwrap();
    let foreign_binary = binary.with_file_name("acdd (deleted)");
    fs::copy(&binary, &foreign_binary).unwrap();
    let mut foreign_server = spawn_serve_client(&installer, &foreign_binary);

    fs::write(
        installer.project.join("serve"),
        "bounded reader payload ".repeat(1800),
    )
    .unwrap();
    let (mut command_output, child_output) = UnixStream::pair().unwrap();
    command_output
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let capacity: libc::c_int = 4096;
    // SAFETY: child_output is a live socket and capacity is a correctly sized option.
    assert_eq!(
        unsafe {
            libc::setsockopt(
                child_output.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_SNDBUF,
                (&capacity as *const libc::c_int).cast(),
                libc::socklen_t::try_from(std::mem::size_of_val(&capacity)).unwrap(),
            )
        },
        0
    );
    let child_output: OwnedFd = child_output.into();
    let mut nonserver = CommandCleanup(
        Command::new(&binary)
            .args([
                "--format", "json", "read", "serve", "--mode", "raw", "--detail", "full",
            ])
            .current_dir(&installer.project)
            .env_clear()
            .env("HOME", &installer.home)
            .stdout(Stdio::from(child_output))
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut first = [0];
    command_output.read_exact(&mut first).unwrap();
    assert_eq!(first, [b'{']);
    assert!(nonserver.0.try_wait().unwrap().is_none());

    let pids = [
        default_server.child().id(),
        explicit_server.child().id(),
        foreign_server.child().id(),
    ];
    for retain_old_image in [false, true] {
        if retain_old_image {
            fs::hard_link(&binary, &retained).unwrap();
        }
        let mut observers = Vec::new();
        for pid in pids {
            // SAFETY: kqueue takes no pointers and returns a new descriptor on success.
            let fd = unsafe { libc::kqueue() };
            assert!(
                fd >= 0,
                "create native process observer: {}",
                std::io::Error::last_os_error()
            );
            // SAFETY: fd is newly owned by this test and transferred to OwnedFd once.
            let fd = unsafe { OwnedFd::from_raw_fd(fd) };
            let change = libc::kevent {
                ident: pid as libc::uintptr_t,
                filter: libc::EVFILT_PROC,
                flags: libc::EV_ADD | libc::EV_CLEAR,
                fflags: libc::NOTE_EXEC | libc::NOTE_EXIT,
                data: 0,
                udata: ptr::null_mut(),
            };
            // SAFETY: change is a live event; no output array is requested.
            assert_eq!(
                unsafe {
                    libc::kevent(fd.as_raw_fd(), &change, 1, ptr::null_mut(), 0, ptr::null())
                },
                0
            );
            observers.push(fd);
        }
        let original_inode = fs::metadata(&binary).unwrap().ino();
        let updated = installer.run(None);
        assert!(updated.status.success(), "macOS update: {updated:?}");
        assert_ne!(fs::metadata(&binary).unwrap().ino(), original_inode);
        if retain_old_image {
            assert_eq!(fs::metadata(&retained).unwrap().ino(), original_inode);
        }
        for (index, observer) in observers.iter().take(2).enumerate() {
            let mut event = std::mem::MaybeUninit::<libc::kevent>::uninit();
            let timeout = libc::timespec {
                tv_sec: 10,
                tv_nsec: 0,
            };
            // SAFETY: event is writable storage for one event and timeout is initialized.
            assert_eq!(
                unsafe {
                    libc::kevent(
                        observer.as_raw_fd(),
                        ptr::null(),
                        0,
                        event.as_mut_ptr(),
                        1,
                        &timeout,
                    )
                },
                1,
                "native server did not exec replacement"
            );
            // SAFETY: kevent reported one initialized event.
            let event = unsafe { event.assume_init() };
            let ident = event.ident;
            let flags = event.fflags;
            assert_eq!(ident, pids[index] as libc::uintptr_t);
            assert_ne!(flags & libc::NOTE_EXEC, 0);
            assert_eq!(
                flags & libc::NOTE_EXIT,
                0,
                "MCP process exited instead of reexec"
            );
        }
        for server in [
            &mut default_server,
            &mut explicit_server,
            &mut foreign_server,
        ] {
            let (_, listed) = server.request("tools/list", json!({})).unwrap();
            assert!(
                listed.get("result").is_some(),
                "MCP stream did not survive: {listed}"
            );
        }
        assert_eq!(default_server.child().id(), pids[0]);
        assert_eq!(explicit_server.child().id(), pids[1]);
        let mut event = std::mem::MaybeUninit::<libc::kevent>::uninit();
        let timeout = libc::timespec {
            tv_sec: 0,
            tv_nsec: 250_000_000,
        };
        // SAFETY: event has space for one event and all passed pointers are live.
        assert_eq!(
            unsafe {
                libc::kevent(
                    observers[2].as_raw_fd(),
                    ptr::null(),
                    0,
                    event.as_mut_ptr(),
                    1,
                    &timeout,
                )
            },
            0,
            "reload disturbed foreign executable"
        );
    }
    wait_nonserver_command_exit(&mut nonserver, command_output);
}
