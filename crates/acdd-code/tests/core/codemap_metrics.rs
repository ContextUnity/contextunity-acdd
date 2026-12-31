use acdd_code::pipeline;
use acdd_core::config::epoch::ConfigEpoch;
use std::path::PathBuf;

#[test]
fn metrics_build_emits_snapshot_and_refuses_symlink() {
    let dir = acdd_core::fs::temp::ScopedTempDir::create("codemap-metrics-test").expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).expect("mkdir src");
    std::fs::write(root.join("src/lib.rs"), "pub fn alpha() -> u32 { 1 }\n").expect("write lib");
    let db = root.join(".acdd/code-map.sqlite");
    pipeline::build(root, &db, None).expect("cold build");

    let metrics_path = root.join(".acdd/codemap-metrics.json");
    let parsed: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&metrics_path).expect("read")).expect("json");
    let cold_root = parsed["output_root"]
        .as_str()
        .expect("output_root")
        .to_owned();
    assert_eq!(parsed["schema_version"], 1);
    assert_eq!(parsed["build_mode"], "Cold");
    assert!(parsed["elapsed_ms"].as_f64().is_some_and(|v| v > 0.0));
    assert!(parsed["config_epoch"]
        .as_str()
        .is_some_and(|s| !s.is_empty()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::symlink_metadata(&metrics_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    // M6: real delta updates output_root, build_mode, and elapsed_ms
    std::fs::write(root.join("src/lib.rs"), "pub fn alpha() -> u32 { 2 }\n").expect("edit lib");
    pipeline::delta_with_selection(root, &db, &[PathBuf::from("src/lib.rs")], None)
        .expect("delta build");
    let dp: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&metrics_path).expect("read")).expect("json");
    assert_eq!(dp["build_mode"], "IncrementalDelta");
    assert_ne!(dp["output_root"].as_str().unwrap(), cold_root);
    assert!(dp["elapsed_ms"].as_f64().is_some_and(|v| v > 0.0));

    // Symlink refusal retains symlink and leaves target untouched
    #[cfg(unix)]
    {
        let target = root.join("outside.txt");
        std::fs::write(&target, b"keep").expect("write target");
        std::fs::remove_file(&metrics_path).expect("remove regular");
        std::os::unix::fs::symlink(&target, &metrics_path).expect("symlink");
        pipeline::build(root, &db, None).expect("cold build with symlink metrics");
        assert!(std::fs::symlink_metadata(&metrics_path)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read(&target).expect("read target"), b"keep");
    }

    // M4 + #3: ConfigEpoch creation-order independence, edit sensitivity, and symlink skip
    let (d1, d2) = (
        acdd_core::fs::temp::ScopedTempDir::create("epoch-a").unwrap(),
        acdd_core::fs::temp::ScopedTempDir::create("epoch-b").unwrap(),
    );
    for (base, order) in [
        (d1.path(), ["a.yaml", "z.yaml"]),
        (d2.path(), ["z.yaml", "a.yaml"]),
    ] {
        std::fs::create_dir_all(base.join(".acdd/lint")).unwrap();
        for f in order {
            std::fs::write(base.join(".acdd/lint").join(f), format!("k: {f}\n")).unwrap();
        }
    }
    let e1 = ConfigEpoch::compute(d1.path()).unwrap();
    assert_eq!(e1, ConfigEpoch::compute(d2.path()).unwrap());
    std::fs::write(d2.path().join(".acdd/lint/a.yaml"), "k: changed\n").unwrap();
    assert_ne!(e1, ConfigEpoch::compute(d2.path()).unwrap());
    #[cfg(unix)]
    {
        let sym = acdd_core::fs::temp::ScopedTempDir::create("epoch-sym").unwrap();
        std::fs::create_dir_all(sym.path().join(".acdd")).unwrap();
        std::os::unix::fs::symlink(d1.path().join(".acdd/lint"), sym.path().join(".acdd/lint"))
            .unwrap();
        assert_ne!(e1, ConfigEpoch::compute(sym.path()).unwrap());
    }

    // #6: broken stdout pipe exits cleanly without panic; #4/#3: failed one-shot exits non-zero
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_acdd-code"))
        .args(["-C", root.to_str().unwrap(), "overview"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn acdd-code");
    drop(child.stdout.take());
    assert_ne!(child.wait().expect("wait").code(), Some(101));
    let bin = env!("CARGO_BIN_EXE_acdd-code");
    for args in [
        &[
            "-C",
            root.to_str().unwrap(),
            "analyze",
            "boundary",
            "/nonexist",
        ][..],
        &[
            "-C",
            root.to_str().unwrap(),
            "lint",
            "--categories",
            "bogus_cat",
        ][..],
    ] {
        let out = std::process::Command::new(bin).args(args).output().unwrap();
        assert!(!out.status.success(), "expected non-zero exit for {args:?}");
    }
    let hot = std::process::Command::new(bin)
        .args(["-C", root.to_str().unwrap(), "analyze", "hotspots"])
        .output()
        .unwrap();
    let hv: serde_json::Value = serde_json::from_slice(&hot.stdout).unwrap();
    assert!(hot.status.success() && hv["items"].as_u64().is_some_and(|n| n > 0));
}
