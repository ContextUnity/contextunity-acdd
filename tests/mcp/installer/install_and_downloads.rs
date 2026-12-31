use super::{
    assert_installation_preserved_and_cleaned, fixture_stopped, kill_group, release_fixture,
    request_archive, wait_for_fixture_pid, ChildGuard, InstallerHarness, ReleaseIntegrity, TARGETS,
};
use crate::common::Workspace;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    net::TcpListener,
    os::{
        fd::AsRawFd,
        unix::{
            fs::{symlink, PermissionsExt},
            process::CommandExt,
        },
    },
    path::Path,
    process::Command,
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

#[test]
fn http_harness_preserves_bytes_and_reports_disconnect() {
    let mut installer = InstallerHarness::new(ReleaseIntegrity::Large);
    assert!(installer.archive.len() >= 4 * 1024 * 1024);
    let mut response = Vec::new();
    request_archive(&installer)
        .read_to_end(&mut response)
        .unwrap();
    let header_end = response
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .unwrap()
        + 4;
    let header = String::from_utf8_lossy(&response[..header_end]);
    assert!(header.starts_with("HTTP/1.1 200 OK"), "{header}");
    let body = &response[header_end..];
    assert!(
        header.contains(&format!("Content-Length: {}\r\n", installer.archive.len())),
        "{header}"
    );
    assert_eq!(
        body.len(),
        installer.archive.len(),
        "archive delivery length"
    );
    assert_eq!(
        Sha256::digest(body),
        Sha256::digest(&*installer.archive),
        "archive delivery digest"
    );
    assert_eq!(body, installer.archive.as_slice());
    let teardown = installer.try_teardown();
    assert!(
        teardown.is_ok(),
        "release HTTP origin thread failed: {teardown:?}"
    );
    let mut installer = InstallerHarness::new(ReleaseIntegrity::Large);
    let mut stream = request_archive(&installer);
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        header.push(byte[0]);
        assert!(header.len() <= 4096, "oversized HTTP header");
    }
    assert!(header.starts_with(b"HTTP/1.1 200 OK"));
    let mut first_body_byte = [0];
    stream.read_exact(&mut first_body_byte).unwrap();
    // SAFETY: linger is initialized and the descriptor is owned by stream.
    unsafe {
        let linger = libc::linger {
            l_onoff: 1,
            l_linger: 0,
        };
        assert_eq!(
            libc::setsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_LINGER,
                (&linger as *const libc::linger).cast(),
                libc::socklen_t::try_from(std::mem::size_of_val(&linger)).unwrap()
            ),
            0
        );
    }
    drop(stream);
    let failure = installer
        .try_teardown()
        .expect_err("200 transfer disconnect must fail server teardown");
    assert!(
        failure.contains("200 OK")
            && failure.contains("/contextunity-acdd-")
            && failure.contains("declared=")
            && failure.contains("attempted="),
        "missing transfer context: {failure}"
    );
}

#[test]
fn http_harness_releases_unused_listener_port() {
    let mut installer = InstallerHarness::new(ReleaseIntegrity::Verified);
    let address: std::net::SocketAddrV4 = installer
        .origin
        .strip_prefix("http://")
        .unwrap()
        .parse()
        .unwrap();
    assert!(installer.requests.lock().unwrap().is_empty());
    installer.try_teardown().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match TcpListener::bind(address) {
            Ok(listener) => {
                drop(listener);
                break;
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::AddrInUse && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("listener {address} did not become rebindable: {error}"),
        }
    }
}

#[test]
fn installer_early_exit_kills_process_group_descendant() {
    let workspace = Workspace::new();
    let pid_file = workspace.path("installer-descendant.pid");
    let child = Command::new("/bin/sh")
        .arg("-c")
        .arg("sleep 30 & echo $! > \"$1.tmp\" && mv \"$1.tmp\" \"$1\"; exit 0")
        .arg("fixture")
        .arg(&pid_file)
        .process_group(0)
        .spawn()
        .unwrap();
    let parent = crate::common::child_pid(&child);
    let mut child = ChildGuard(Some(child));
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.0.as_mut().unwrap().try_wait().unwrap() {
            kill_group(child.0.as_ref().unwrap()).unwrap();
            child.0.take();
            break status;
        }
        assert!(Instant::now() < deadline, "fixture did not exit");
        thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success());
    let descendant = wait_for_fixture_pid(&pid_file);
    assert!(
        fixture_stopped(parent),
        "fixture process {parent} survived teardown"
    );
    assert!(
        fixture_stopped(descendant),
        "fixture process {descendant} survived teardown"
    );
}

#[test]
fn installer_deadline_kills_descendants_holding_output() {
    let mut installer = InstallerHarness::new(ReleaseIntegrity::Verified);
    let curl = installer.tools.join("curl");
    fs::remove_file(&curl).unwrap();
    fs::write(
        &curl,
        "#!/bin/sh\n(/bin/sleep 1; printf 'survived\\n' >> \"$ACDD_FORBIDDEN_LOG\") &\nprintf '%s\\n' \"$!\" > \"$ACDD_FORBIDDEN_LOG\"\nwait\n",
    )
    .unwrap();
    fs::set_permissions(curl, fs::Permissions::from_mode(0o755)).unwrap();
    let mut child = ChildGuard(Some(installer.spawn()));
    let ready = installer.workspace.path("forbidden.log");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(ready.exists(), "download descendant did not start");
    let descendant = wait_for_fixture_pid(&ready);
    let start = Instant::now();
    let output = installer
        .wait_for(child.0.take().unwrap(), Duration::from_millis(200))
        .expect_err("stalled child should time out");
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "deadline did not bound collection: {output:?}"
    );
    assert!(!output.status.success());
    assert!(
        fixture_stopped(descendant),
        "download descendant survived process-group cleanup"
    );
    assert!(
        !fs::read_to_string(ready).unwrap().contains("survived"),
        "download descendant survived process-group cleanup"
    );
    let teardown = installer.try_teardown();
    assert!(
        teardown.is_ok(),
        "release HTTP origin thread failed: {teardown:?}"
    );
}

#[test]
fn termination_during_download_cleans_up_and_preserves_installation() {
    let mut installer = InstallerHarness::new(ReleaseIntegrity::Stall);
    installer.seed_binary(b"existing binary");
    let skill = installer.home.join(".agents/skills/acdd/SKILL.md");
    fs::create_dir_all(skill.parent().unwrap()).unwrap();
    fs::write(&skill, b"existing skill").unwrap();
    let config = installer.project.join(".mcp.json");
    let before = b"{\"user\":true}\n";
    fs::write(&config, before).unwrap();
    let mut child = ChildGuard(Some(installer.spawn()));
    let deadline = Instant::now() + Duration::from_secs(10);
    while installer.requests.lock().unwrap().is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !installer.requests.lock().unwrap().is_empty(),
        "installer did not request archive"
    );
    // SAFETY: the PID belongs to our live child, which ChildGuard reaps on failure.
    assert_eq!(
        unsafe {
            libc::kill(
                crate::common::child_pid(child.0.as_ref().unwrap()),
                libc::SIGTERM,
            )
        },
        0
    );
    installer.release_stall.store(true, Ordering::Release);
    let output = installer.wait(child.0.take().unwrap());
    let context = format!(
        "requests={:?}; status={}; stdout={}; stderr={}",
        installer.requests.lock().unwrap(),
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "expected TERM trap exit: {context}"
    );
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("curl:"),
        "download failed rather than being interrupted: {context}"
    );
    assert_eq!(
        installer.requests.lock().unwrap().len(),
        1,
        "installer continued after TERM: {context}"
    );
    assert_installation_preserved_and_cleaned(&installer, &skill, &config, before, &context);
    let teardown = installer.try_teardown();
    assert!(
        teardown.is_ok(),
        "release HTTP origin thread failed: {teardown:?}"
    );
}

#[test]
fn verified_release_installs_real_binary_and_companion_skills_without_runtimes() {
    run_verified_release_install(false, false);
}

#[test]
fn verified_release_installs_with_shasum_fallback_without_runtimes() {
    run_verified_release_install(true, false);
}

#[test]
fn verified_release_preserves_aliased_skills_without_runtimes() {
    run_verified_release_install(false, true);
}

fn run_verified_release_install(fallback: bool, aliased: bool) {
    let installer = InstallerHarness::new(ReleaseIntegrity::Verified);
    let sha256sum = installer.tools.join("sha256sum");
    let shasum = installer.tools.join("shasum");
    let original_sha256sum = fs::read_link(&sha256sum).ok();
    for directory in [&installer.home, &installer.project] {
        fs::remove_dir_all(directory).unwrap();
        fs::create_dir(directory).unwrap();
    }
    if fallback {
        if let Some(target) = &original_sha256sum {
            fs::remove_file(&sha256sum).unwrap();
            if shasum.exists() {
                fs::remove_file(&shasum).unwrap();
            }
            fs::write(
                &shasum,
                format!("#!/bin/sh\nshift 2\nexec '{}' \"$@\"\n", target.display()),
            )
            .unwrap();
            fs::set_permissions(&shasum, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(!sha256sum.exists());
        assert!(shasum.exists());
    }
    let hub = installer.home.join(".agents/skills");
    if aliased {
        assert!(!installer.tools.join("rsync").exists());
        fs::create_dir_all(hub.join("user-skill")).unwrap();
        fs::write(hub.join("user-skill/SKILL.md"), b"user skill").unwrap();
    }
    for agent in [".claude", ".codex", ".gemini", ".cursor"] {
        fs::create_dir(installer.home.join(agent)).unwrap();
    }
    if aliased {
        symlink(&hub, installer.home.join(".codex/skills")).unwrap();
    }
    let output = installer.run(None);
    assert!(
        output.status.success(),
        "assertion failed: verified release installation failed: {output:?}"
    );
    let binary = installer.installed_binary();
    assert!(
        fs::read(&binary).unwrap() == release_fixture().binary,
        "installed binary differs from the verified release executable"
    );
    assert_ne!(
        fs::metadata(&binary).unwrap().permissions().mode() & 0o111,
        0
    );
    let sibling_code = installer.home.join(".local/bin/acdd-code");
    assert!(
        fs::read(&sibling_code).unwrap() == release_fixture().sibling_code,
        "installed acdd-code differs from the verified release sibling executable"
    );
    assert_ne!(
        fs::metadata(&sibling_code).unwrap().permissions().mode() & 0o111,
        0
    );
    let version = Command::new(&binary).arg("--version").output().unwrap();
    assert!(version.status.success());
    let mut version_ref_cmd = Command::new(env!("CARGO_BIN_EXE_acdd"));
    assert_eq!(
        version.stdout,
        crate::common::isolate_acdd_env(&mut version_ref_cmd)
            .arg("--version")
            .output()
            .unwrap()
            .stdout
    );
    let expected =
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/acdd/SKILL.md")).unwrap();
    for directory in [
        ".agents/skills",
        ".claude/skills",
        ".codex/skills",
        ".gemini/config/skills",
        ".cursor/skills",
    ] {
        assert_eq!(
            fs::read(installer.home.join(directory).join("acdd/SKILL.md")).unwrap(),
            expected,
            "real companion sync to {directory}"
        );
    }
    assert!(
        !installer.workspace.path("forbidden.log").exists(),
        "installer invoked a forbidden runtime/compiler"
    );
    assert_eq!(installer.config()["mcpServers"]["acdd"]["type"], "stdio");
    assert_eq!(
        installer.config()["mcpServers"]["acdd"]["command"],
        binary.to_str().unwrap()
    );
    let messages = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        messages.contains("PATH"),
        "missing bin-directory PATH warning: {messages}"
    );
    if aliased {
        assert_eq!(
            fs::read(hub.join("user-skill/SKILL.md")).unwrap(),
            b"user skill"
        );
        assert!(installer.home.join(".codex/skills").is_symlink());
        assert!(!hub.join("acdd/acdd").exists());
    }
}

#[test]
fn platform_detection_selects_linux_targets_and_rejects_freebsd() {
    run_platform_detection_cases(&[
        (TARGETS[0].0, TARGETS[0].1, Some(TARGETS[0].2)),
        (TARGETS[1].0, TARGETS[1].1, Some(TARGETS[1].2)),
        ("FreeBSD", "x86_64", None),
    ]);
}

#[test]
fn platform_detection_selects_darwin_targets_and_rejects_ppc64le() {
    run_platform_detection_cases(&[
        (TARGETS[2].0, TARGETS[2].1, Some(TARGETS[2].2)),
        (TARGETS[3].0, TARGETS[3].1, Some(TARGETS[3].2)),
        ("Linux", "ppc64le", None),
    ]);
}

fn run_platform_detection_cases(cases: &[(&str, &str, Option<&str>)]) {
    assert!(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("install.sh")
            .is_file(),
        "installer entrypoint is absent"
    );
    let installer = InstallerHarness::new(ReleaseIntegrity::Verified);
    for &(os, arch, target) in cases {
        installer.requests.lock().unwrap().clear();
        installer.seed_binary(b"existing binary");
        let output = installer.run(Some((os, arch)));
        assert_eq!(
            output.status.success(),
            target.is_some(),
            "{os}/{arch}: {output:?}"
        );
        if let Some(target) = target {
            let expected = format!("/contextunity-acdd-{target}.tar.gz");
            assert!(
                installer
                    .requests
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|path| path == &expected),
                "wrong archive for {os}/{arch}"
            );
            assert_eq!(
                Sha256::digest(fs::read(installer.installed_binary()).unwrap()).to_vec(),
                release_fixture().binary_digest
            );
        } else {
            assert!(installer.requests.lock().unwrap().is_empty());
            assert_eq!(
                fs::read(installer.installed_binary()).unwrap(),
                b"existing binary"
            );
        }
    }
}

#[test]
fn incomplete_and_failed_http_downloads_preserve_installation_and_cleanup() {
    let mut installer = InstallerHarness::new(ReleaseIntegrity::Mismatch);
    installer.seed_binary(b"existing binary");
    let skill = installer.home.join(".agents/skills/acdd/SKILL.md");
    fs::create_dir_all(skill.parent().unwrap()).unwrap();
    fs::write(&skill, b"existing skill").unwrap();
    let custom = installer.home.join(".agents/skills/custom/SKILL.md");
    fs::create_dir_all(custom.parent().unwrap()).unwrap();
    fs::write(&custom, b"user skill").unwrap();
    let config = installer.project.join(".mcp.json");
    for integrity in [
        ReleaseIntegrity::Mismatch,
        ReleaseIntegrity::MissingAssetEntry,
        ReleaseIntegrity::Truncated,
        ReleaseIntegrity::HttpFailure,
    ] {
        *installer.integrity.lock().unwrap() = integrity;
        installer.requests.lock().unwrap().clear();
        let checksum_case = matches!(
            integrity,
            ReleaseIntegrity::Mismatch | ReleaseIntegrity::MissingAssetEntry
        );
        let before: &[u8] = if checksum_case {
            b"{\"mcpServers\":{\"user\":{\"command\":\"keep\"}}}\n"
        } else {
            b"{\"user\":true}\n"
        };
        fs::write(&config, before).unwrap();
        let output = installer.run(None);
        let context = format!(
            "{integrity:?}; requests={:?}; status={}; stdout={}; stderr={}",
            installer.requests.lock().unwrap(),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !output.status.success(),
            "download unexpectedly succeeded: {context}"
        );
        if checksum_case {
            assert!(!output.status.success(), "corrupt release was accepted");
            assert!(
                installer
                    .requests
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|path| path.ends_with(".tar.gz")),
                "rejection must follow a real release download: {output:?}"
            );
            assert_eq!(fs::read(&custom).unwrap(), b"user skill");
        }
        assert_installation_preserved_and_cleaned(&installer, &skill, &config, before, &context);
    }
    let teardown = installer.try_teardown();
    assert!(
        teardown.is_ok(),
        "release HTTP origin thread failed: {teardown:?}"
    );
    // An archive omitting required sibling `acdd-code` fails closed without writing binaries or config.
    let mut missing_sib = InstallerHarness::new(ReleaseIntegrity::MissingSiblingCode);
    let out = missing_sib.run(None);
    assert!(
        !out.status.success(),
        "missing acdd-code archive unexpectedly succeeded"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("Archive has no regular acdd-code executable"),
        "expected fail-closed acdd-code error, got: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!missing_sib.installed_binary().exists());
    assert!(!missing_sib.home.join(".local/bin/acdd-code").exists());
    assert!(!missing_sib.project.join(".mcp.json").exists());
    assert!(missing_sib.try_teardown().is_ok());
}

#[test]
fn nonfile_binary_destinations_preserve_configuration_and_skills() {
    let installer = InstallerHarness::new(ReleaseIntegrity::Verified);
    for aliased in [false, true] {
        let binary = installer.installed_binary();
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        let target = if aliased {
            let target = installer.workspace.path("outside-bin");
            fs::create_dir(&target).unwrap();
            symlink(&target, &binary).unwrap();
            target
        } else {
            fs::create_dir(&binary).unwrap();
            binary.clone()
        };
        fs::write(target.join("keep"), b"destination data").unwrap();
        let skill = installer.home.join(".agents/skills/acdd/SKILL.md");
        fs::create_dir_all(skill.parent().unwrap()).unwrap();
        fs::write(&skill, b"old skill").unwrap();
        let config = installer.project.join(".mcp.json");
        let before = b"{\"user\":\"preserve\"}\n";
        fs::write(&config, before).unwrap();

        let output = installer.run(None);

        assert!(
            !output.status.success(),
            "nonfile destination accepted: {output:?}"
        );
        assert_eq!(fs::read(&config).unwrap(), before);
        assert_eq!(fs::read(&skill).unwrap(), b"old skill");
        assert_eq!(fs::read(target.join("keep")).unwrap(), b"destination data");
        assert_eq!(
            fs::read_dir(&target).unwrap().count(),
            1,
            "published into destination directory"
        );
        assert_eq!(
            fs::read_dir(binary.parent().unwrap()).unwrap().count(),
            1,
            "leaked binary stage"
        );
        assert_eq!(
            fs::symlink_metadata(&binary)
                .unwrap()
                .file_type()
                .is_symlink(),
            aliased
        );
        if aliased {
            fs::remove_file(&binary).unwrap();
            fs::remove_dir_all(&target).unwrap();
        } else {
            fs::remove_dir_all(&binary).unwrap();
        }
    }
}

#[test]
fn client_setup_preserves_nested_existing_json_and_user_fields() {
    let valid = [
        json!({"inputs":[{"id":"token", "default":"braces { } and \\\"quoted\\\" values"}], "mcpSe\rvers":"unrelated user field", "unicode":"Привіт 🦀"}).to_string(),
        json!({"inputs":{"mcpServers":{"nested":"keep"}}, "mcpServers":{
            "other":{"command":"user-server", "env":{"TOKEN":"a}b\\c\"d"}, "args":["{x}",null,42,true]},
            "acdd":{"command":"/obsolete/forge", "type":"stdio", "cwd":"/user/project", "env":{"ACDD_CUSTOM":"keep"}, "args":["--root","/user/project"]}
        }}).to_string(),
        r#"{"mcp\u0053ervers":{"oth\u0065r":{"command":"keep","env":{"GREETING":"\u041f\u0440\u0438\u0432\u0456\u0442"}}}}"#.to_owned(),
    ];
    let cases: Vec<_> = valid
        .into_iter()
        .map(|source| {
            let expected: Value = serde_json::from_str(&source).unwrap();
            (source.into_bytes(), Some(expected))
        })
        .collect();
    run_client_setup_cases(cases);
}

#[test]
fn client_setup_rejects_malformed_json_preserving_existing_install() {
    let cases = [
        "{\"mcpServers\":",
        "[]",
        "{\"mcpServers\":[]}",
        "{\"mcpServers\":null}",
        "{} trailing",
    ]
    .into_iter()
    .map(|source| (source.as_bytes().to_vec(), None))
    .collect();
    run_client_setup_cases(cases);
}

#[test]
fn client_setup_rejects_invalid_utf8_overlong_and_surrogates() {
    run_invalid_utf8_client_setup_cases(&[
        &[0xff][..],
        &[0xc0, 0xaf],
        &[0xed, 0xa0, 0x80],
        &[0xf4, 0x90, 0x80, 0x80],
    ]);
}

#[test]
fn client_setup_rejects_invalid_utf8_continuations_and_out_of_range() {
    run_invalid_utf8_client_setup_cases(&[
        &[0x80][..],
        &[0xe2, 0x82],
        &[0xe2, 0x28, 0xa1],
        &[0xf5, 0x80, 0x80, 0x80],
        &[0xf0, 0x80, 0x80, 0x80],
    ]);
}

fn run_invalid_utf8_client_setup_cases(sequences: &[&[u8]]) {
    let cases = sequences
        .iter()
        .map(|invalid| {
            let mut source = b"{\"user\":\"".to_vec();
            source.extend_from_slice(invalid);
            source.extend_from_slice(b"\"}\n");
            (source, None)
        })
        .collect();
    run_client_setup_cases(cases);
}

fn run_client_setup_cases(cases: Vec<(Vec<u8>, Option<Value>)>) {
    let installer = InstallerHarness::new(ReleaseIntegrity::Verified);
    let config = installer.project.join(".mcp.json");
    let skill = installer.home.join(".agents/skills/acdd/SKILL.md");
    fs::create_dir_all(skill.parent().unwrap()).unwrap();
    for (source, expected) in cases {
        installer.seed_binary(b"existing binary");
        fs::write(&skill, b"old skill").unwrap();
        fs::write(&config, &source).unwrap();
        let output = installer.run(None);
        assert_eq!(
            output.status.success(),
            expected.is_some(),
            "client setup {source:x?}: {output:?}"
        );
        if let Some(existing) = expected {
            let mut actual = installer.config();
            let server_entry = &mut actual["mcpServers"]["acdd"];
            assert_eq!(
                server_entry["command"],
                installer.installed_binary().to_str().unwrap()
            );
            assert_eq!(server_entry["type"], "stdio");
            if let Some(prior) = existing["mcpServers"].get("acdd") {
                server_entry["command"] = prior["command"].clone();
            } else {
                actual["mcpServers"].as_object_mut().unwrap().remove("acdd");
                if existing.get("mcpServers").is_none() {
                    actual.as_object_mut().unwrap().remove("mcpServers");
                }
            }
            assert_eq!(
                actual, existing,
                "installer changed user-authored JSON fields"
            );
        } else {
            assert_eq!(fs::read(&config).unwrap(), source);
            assert_eq!(
                fs::read(installer.installed_binary()).unwrap(),
                b"existing binary"
            );
            assert_eq!(fs::read(&skill).unwrap(), b"old skill");
        }
        assert!(!installer.workspace.path("forbidden.log").exists());
    }
}

#[test]
fn installer_flags_support_nightly_latest_and_help_options() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("install.sh");

    let help = Command::new("/bin/sh")
        .arg(&script)
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let help_stdout = String::from_utf8_lossy(&help.stdout);
    assert!(help_stdout.contains("Usage:"));
    assert!(help_stdout.contains("--latest"));
    assert!(help_stdout.contains("--nightly"));

    let unknown = Command::new("/bin/sh")
        .arg(&script)
        .arg("--unknown-flag")
        .output()
        .unwrap();
    assert_eq!(unknown.status.code(), Some(1));
    let unknown_stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(unknown_stderr.contains("Unknown option: --unknown-flag"));

    let installer = InstallerHarness::new(ReleaseIntegrity::Verified);
    let nightly_run = Command::new("/bin/sh")
        .arg(&script)
        .arg("--nightly")
        .current_dir(&installer.project)
        .env_clear()
        .env("HOME", &installer.home)
        .env("TMPDIR", installer.workspace.path("tmp"))
        .env("PATH", &installer.tools)
        .env("ACDD_RELEASE_BASE_URL", &installer.origin)
        .output()
        .unwrap();
    assert!(
        nightly_run.status.success(),
        "install.sh --nightly failed: {}",
        String::from_utf8_lossy(&nightly_run.stderr)
    );
}
