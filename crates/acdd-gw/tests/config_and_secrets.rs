//! Contract matrix and isolation tests for `gw.yaml` schema validation, `SecretRef`
//! confinement, and `acdd-gw run` / `secret check` child-only env injection.

use acdd_gw::config::GwConfig;
use acdd_gw::secrets::{read_bounded_secret, SecretBroker, SecretRef, MAX_SECRET_BYTES};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[cfg(unix)]
use std::os::unix::fs::{symlink, PermissionsExt};

#[test]
fn config_and_secrets_gw_yaml_schema_and_validation_matrix() {
    let valid_yaml = r#"
gopass_allowed_prefix: acdd/gw
channels:
  telegram:
    command: /usr/bin/env
    args: ["tg-adapter"]
    secrets:
      TG_TOKEN: "keyring://acdd/tg-bot"
      TG_BACKUP: "gopass://acdd/gw/tg-backup"
    allowed_senders: ["alice"]
    allowed_chats: ["1001"]
mcp_upstreams:
  github:
    command: /usr/bin/env
    args: ["gh-mcp"]
    secrets:
      GH_TOKEN: "systemd-cred://gh_token"
tool_packs:
  gh_read:
    upstream: github
    tools: ["list_issues", "get_pr"]
runners:
  triage:
    command: /bin/sh
    args: ["-c", "true"]
    secrets:
      API_KEY: "file:///var/run/acdd/api.key"
    tool_packs: ["gh_read"]
schedules:
  keepalive:
    runner: triage
    every_secs: 300
    timeout_secs: 30
    on_failure:
      channel: telegram
      chat_id: "1001"
routes:
  - channel: telegram
    match_prefix: "/triage"
    runner: triage
    tool_packs: ["gh_read"]
"#;

    let cfg = GwConfig::parse_yaml(valid_yaml).expect("valid gw.yaml must parse");
    assert_eq!(cfg.gopass_allowed_prefix.as_deref(), Some("acdd/gw"));
    assert_eq!(cfg.channels.len(), 1);
    assert_eq!(cfg.runners.len(), 1);
    assert_eq!(cfg.schedules.len(), 1);
    assert_eq!(cfg.mcp_upstreams.len(), 1);
    assert_eq!(cfg.tool_packs.len(), 1);
    assert_eq!(cfg.routes.len(), 1);
    assert_eq!(cfg.all_secret_refs().len(), 4);

    let plaintext_secret = "ghp_SuperSecretPlaintextToken987654";
    let plaintext_yaml = format!(
        "runners:\n  r:\n    command: /bin/true\n    secrets:\n      TOK: \"{plaintext_secret}\"\n"
    );
    let err = GwConfig::parse_yaml(&plaintext_yaml).expect_err("plaintext secret must fail");
    assert!(
        !err.message.contains(plaintext_secret),
        "error message must never echo plaintext secret: {}",
        err.message
    );

    let invalid_cases: &[(&str, &str)] = &[
        ("unknown_top_level", "bogus_key: 1\n"),
        (
            "unknown_runner_field",
            "runners:\n  r:\n    command: /bin/true\n    extra: 1\n",
        ),
        (
            "unknown_schedule_field",
            "runners:\n  r:\n    command: /bin/true\nschedules:\n  s:\n    runner: r\n    every_secs: 10\n    timeout_secs: 5\n    extra: true\n",
        ),
        (
            "unknown_scheme",
            "runners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"env://HOME\"\n",
        ),
        (
            "malformed_keyring",
            "runners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"keyring://only-service\"\n",
        ),
        (
            "relative_file_ref",
            "runners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"file://relative/secret\"\n",
        ),
        (
            "traversal_file_ref",
            "runners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"file:///tmp/../etc/passwd\"\n",
        ),
        (
            "traversal_systemd_cred",
            "runners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"systemd-cred://../escape\"\n",
        ),
        (
            "slash_systemd_cred",
            "runners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"systemd-cred://sub/cred\"\n",
        ),
        (
            "gopass_unset_prefix",
            "runners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"gopass://acdd/gw/tok\"\n",
        ),
        (
            "gopass_prefix_mismatch",
            "gopass_allowed_prefix: acdd/gw\nrunners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"gopass://other/tok\"\n",
        ),
        (
            "gopass_sibling_prefix_bypass",
            "gopass_allowed_prefix: acdd/gw\nrunners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"gopass://acdd/gw-evil/tok\"\n",
        ),
        (
            "gopass_empty_key",
            "gopass_allowed_prefix: acdd/gw\nrunners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"gopass://acdd/gw/\"\n",
        ),
        (
            "gopass_double_slash",
            "gopass_allowed_prefix: acdd/gw\nrunners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"gopass://acdd/gw//\"\n",
        ),
        (
            "gopass_dot_segment",
            "gopass_allowed_prefix: acdd/gw\nrunners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"gopass://acdd/gw/.\"\n",
        ),
        (
            "gopass_traversal",
            "gopass_allowed_prefix: acdd/gw\nrunners:\n  r:\n    command: /bin/true\n    secrets:\n      K: \"gopass://acdd/gw/../other\"\n",
        ),
        (
            "schedule_zero_every",
            "runners:\n  r:\n    command: /bin/true\nschedules:\n  s:\n    runner: r\n    every_secs: 0\n    timeout_secs: 5\n",
        ),
        (
            "schedule_zero_timeout",
            "runners:\n  r:\n    command: /bin/true\nschedules:\n  s:\n    runner: r\n    every_secs: 10\n    timeout_secs: 0\n",
        ),
        (
            "schedule_unknown_runner",
            "schedules:\n  s:\n    runner: missing\n    every_secs: 10\n    timeout_secs: 5\n",
        ),
        (
            "schedule_unknown_on_failure_channel",
            "runners:\n  r:\n    command: /bin/true\nschedules:\n  s:\n    runner: r\n    every_secs: 10\n    timeout_secs: 5\n    on_failure:\n      channel: missing\n      chat_id: \"1\"\n",
        ),
        (
            "schedule_empty_chat_id",
            "channels:\n  tg:\n    command: /bin/true\nrunners:\n  r:\n    command: /bin/true\nschedules:\n  s:\n    runner: r\n    every_secs: 10\n    timeout_secs: 5\n    on_failure:\n      channel: tg\n      chat_id: \"   \"\n",
        ),
        (
            "runner_unknown_tool_pack",
            "runners:\n  r:\n    command: /bin/true\n    tool_packs: [\"missing\"]\n",
        ),
        (
            "route_unknown_channel",
            "runners:\n  r:\n    command: /bin/true\nroutes:\n  - channel: missing\n    runner: r\n",
        ),
        (
            "route_unknown_runner",
            "channels:\n  tg:\n    command: /bin/true\nroutes:\n  - channel: tg\n    runner: missing\n",
        ),
        (
            "tool_pack_unknown_upstream",
            "tool_packs:\n  p:\n    upstream: missing\n    tools: [\"a\"]\n",
        ),
        (
            "tool_pack_empty_tools",
            "mcp_upstreams:\n  u:\n    command: /bin/true\ntool_packs:\n  p:\n    upstream: u\n    tools: []\n",
        ),
    ];

    for (name, yaml) in invalid_cases {
        assert!(
            GwConfig::parse_yaml(yaml).is_err(),
            "case '{name}' must fail closed"
        );
    }
}

#[test]
fn config_and_secrets_broker_file_systemd_and_bounded_read_matrix() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // 1. Valid 0600 file:// secret trims trailing newline.
    let ok_file = tmp.path().join("ok.secret");
    fs::write(&ok_file, "s3cr3t-value\r\n").expect("write ok secret");
    #[cfg(unix)]
    fs::set_permissions(&ok_file, fs::Permissions::from_mode(0o600)).expect("chmod 0600");

    let broker = SecretBroker::new(Some("acdd/gw".to_owned()), Some(tmp.path().to_path_buf()));
    let resolved = broker
        .resolve(&SecretRef::File {
            path: ok_file.clone(),
        })
        .expect("0600 file:// must resolve");
    assert_eq!(resolved.as_str(), "s3cr3t-value");

    // 2. Reject broad permissions (0644, 0640, 0604), symlink, directory, missing file.
    #[cfg(unix)]
    for mode in [0o644u32, 0o640, 0o604] {
        let bad_perm = tmp.path().join(format!("perm_{mode:o}.secret"));
        fs::write(&bad_perm, "x").expect("write bad perm");
        fs::set_permissions(&bad_perm, fs::Permissions::from_mode(mode)).expect("chmod");
        assert!(
            broker.resolve(&SecretRef::File { path: bad_perm }).is_err(),
            "mode {mode:o} must fail closed"
        );
    }

    #[cfg(unix)]
    {
        let link = tmp.path().join("link.secret");
        symlink(&ok_file, &link).expect("symlink");
        assert!(
            broker.resolve(&SecretRef::File { path: link }).is_err(),
            "symlink file:// must fail closed"
        );
    }

    assert!(
        broker
            .resolve(&SecretRef::File {
                path: tmp.path().to_path_buf()
            })
            .is_err(),
        "directory file:// must fail closed"
    );
    assert!(
        broker
            .resolve(&SecretRef::File {
                path: tmp.path().join("does-not-exist")
            })
            .is_err(),
        "missing file:// must fail closed"
    );

    // 3. systemd-cred:// confinement.
    let cred_file = tmp.path().join("api_token");
    fs::write(&cred_file, "cred-val\n").expect("write cred");
    #[cfg(unix)]
    fs::set_permissions(&cred_file, fs::Permissions::from_mode(0o400)).expect("chmod 0400");

    let cred_val = broker
        .resolve(&SecretRef::SystemdCred {
            name: "api_token".to_owned(),
        })
        .expect("valid systemd-cred:// must resolve");
    assert_eq!(cred_val.as_str(), "cred-val");

    let unset_broker = SecretBroker::new(None, None);
    assert!(unset_broker
        .resolve(&SecretRef::SystemdCred {
            name: "api_token".to_owned(),
        })
        .is_err());

    let rel_broker = SecretBroker::new(None, Some(PathBuf::from("relative/dir")));
    assert!(rel_broker
        .resolve(&SecretRef::SystemdCred {
            name: "api_token".to_owned(),
        })
        .is_err());

    // Direct struct-constructed traversal attempts must fail closed in SecretBroker::resolve.
    for bad in [
        SecretRef::SystemdCred {
            name: "../escape".into(),
        },
        SecretRef::SystemdCred {
            name: "/etc/passwd".into(),
        },
        SecretRef::Gopass {
            path: "acdd/gw/../other".into(),
        },
        SecretRef::Gopass {
            path: "acdd/gw//".into(),
        },
        SecretRef::Gopass {
            path: "acdd/gw/.".into(),
        },
        SecretRef::File {
            path: PathBuf::from("relative/file"),
        },
        SecretRef::File {
            path: PathBuf::from("/tmp/../etc/passwd"),
        },
    ] {
        assert!(
            broker.resolve(&bad).is_err(),
            "direct SecretRef {bad:?} must fail closed"
        );
    }

    // 4. Bounded secret reader cap and UTF-8 enforcement.
    let exact = read_bounded_secret("hello\n".as_bytes(), 16).expect("bounded ok");
    assert_eq!(exact.as_str(), "hello");
    let oversized = vec![b'a'; MAX_SECRET_BYTES + 1];
    assert!(read_bounded_secret(oversized.as_slice(), MAX_SECRET_BYTES).is_err());
    assert!(read_bounded_secret([0xffu8, 0xfe].as_slice(), 16).is_err());

    // 5. resolve_map fails closed if any entry fails.
    let mut map = BTreeMap::new();
    map.insert("OK".to_owned(), SecretRef::File { path: ok_file });
    map.insert(
        "BAD".to_owned(),
        SecretRef::File {
            path: tmp.path().join("missing"),
        },
    );
    assert!(broker.resolve_map(&map).is_err());
}

#[cfg(unix)]
#[test]
fn config_and_secrets_cli_secret_check_and_run_child_only_env_injection() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let secret_val = "child-only-token-xyz-9911";
    let secret_file = tmp.path().join("runner.key");
    fs::write(&secret_file, format!("{secret_val}\n")).expect("write secret");
    fs::set_permissions(&secret_file, fs::Permissions::from_mode(0o600)).expect("chmod 0600");

    let marker_file = tmp.path().join("should-not-exist.marker");
    let gw_yaml = tmp.path().join("gw.yaml");
    let yaml = format!(
        r#"
runners:
  echo_env:
    command: /bin/sh
    args: ["-c", "printf '%s|%s' \"$INJECTED_SECRET\" \"$1\"", "_"]
    secrets:
      INJECTED_SECRET: "file://{}"
  broken_ref:
    command: /bin/sh
    args: ["-c", "touch \"{}\""]
    secrets:
      MISSING: "file://{}"
"#,
        secret_file.display(),
        marker_file.display(),
        tmp.path().join("nonexistent.key").display(),
    );
    fs::write(&gw_yaml, yaml).expect("write gw.yaml");
    let loaded = GwConfig::load(&gw_yaml).expect("fixture gw.yaml must load");
    assert_eq!(loaded.runners.len(), 2);

    let bin = env!("CARGO_BIN_EXE_acdd-gw");

    // 1. `acdd-gw run` injects secret into child only and propagates extra args.
    let run_out = Command::new(bin)
        .args([
            "run",
            "--config",
            gw_yaml.to_str().unwrap(),
            "echo_env",
            "--",
            "arg42",
        ])
        .output()
        .expect("run acdd-gw run");
    assert!(
        run_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&run_out.stdout),
        format!("{secret_val}|arg42")
    );
    assert!(
        std::env::var_os("INJECTED_SECRET").is_none(),
        "parent env must never be mutated"
    );

    // 2. Missing runner fails closed with non-zero exit.
    let missing_out = Command::new(bin)
        .args([
            "run",
            "--config",
            gw_yaml.to_str().unwrap(),
            "no_such_runner",
        ])
        .output()
        .expect("run missing runner");
    assert!(!missing_out.status.success());

    // 3. Failing SecretRef fails closed with zero partial child spawn.
    let broken_out = Command::new(bin)
        .args(["run", "--config", gw_yaml.to_str().unwrap(), "broken_ref"])
        .output()
        .expect("run broken_ref");
    assert!(!broken_out.status.success());
    assert!(
        !marker_file.exists(),
        "child must never spawn when SecretRef resolution fails"
    );

    // 4. `acdd-gw secret check` validates valid config without echoing secrets.
    let check_yaml = tmp.path().join("check.yaml");
    fs::write(
        &check_yaml,
        format!(
            "runners:\n  ok:\n    command: /bin/true\n    secrets:\n      INJECTED_SECRET: \"file://{}\"\n",
            secret_file.display()
        ),
    )
    .expect("write check.yaml");
    let check_out = Command::new(bin)
        .args(["secret", "check", "--config", check_yaml.to_str().unwrap()])
        .output()
        .expect("run secret check");
    assert!(
        check_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&check_out.stdout);
    let stderr = String::from_utf8_lossy(&check_out.stderr);
    assert!(stdout.contains("verified 1 secret refs"));
    assert!(!stdout.contains(secret_val));
    assert!(!stderr.contains(secret_val));
}
