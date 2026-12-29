//! `acdd-cas` CLI subcommand and confinement matrix tests (Wave 4).

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use tempfile::tempdir;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_acdd-cas")
}

fn run_cli(args: &[&str], stdin_bytes: Option<&[u8]>) -> Output {
    run_cli_inner(args, stdin_bytes, None)
}

fn run_cli_inner(args: &[&str], stdin_bytes: Option<&[u8]>, tmpdir: Option<&Path>) -> Output {
    let mut cmd = Command::new(bin());
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(dir) = tmpdir {
        cmd.env("TMPDIR", dir);
    }
    if stdin_bytes.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().expect("spawn acdd-cas");
    if let Some(bytes) = stdin_bytes {
        child
            .stdin
            .as_mut()
            .expect("stdin pipe")
            .write_all(bytes)
            .expect("write stdin");
    }
    child.wait_with_output().expect("wait acdd-cas")
}

fn json_stdout(out: &Output) -> serde_json::Value {
    assert!(
        out.status.success(),
        "expected success, got {:?}; stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid stdout json")
}

fn assert_json_error(out: &Output, expected_code: i32) -> serde_json::Value {
    assert_eq!(
        out.status.code(),
        Some(expected_code),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stdout.is_empty(), "expected empty stdout on error");
    let v: serde_json::Value =
        serde_json::from_slice(&out.stderr).expect("single json error envelope");
    assert_eq!(v["exit_code"], expected_code);
    v
}

#[cfg(unix)]
fn contains_bytes(dir: &Path, needle: &[u8]) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(bytes) = fs::read(&p) {
                if bytes.windows(needle.len()).any(|w| w == needle) {
                    return true;
                }
            }
        }
    }
    false
}

#[test]
fn cli_version_and_usage_errors_emit_expected_envelopes() {
    let ver = run_cli(&["--version"], None);
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).contains(env!("CARGO_PKG_VERSION")));

    let dir = tempdir().unwrap();
    let root = dir.path().join("cas");
    let r = root.to_str().unwrap();

    let bad_cmd = run_cli(&["--root", r, "--format", "json", "nope"], None);
    assert_json_error(&bad_cmd, 2);

    let bad_digest = run_cli(
        &["--root", r, "--format", "json", "cat", "cas://b3:nothex"],
        None,
    );
    assert_json_error(&bad_digest, 2);

    let bad_ttl = run_cli(
        &[
            "--root",
            r,
            "--format",
            "json",
            "lease-dir",
            "acquire",
            "--ttl-ms",
            "nope",
        ],
        None,
    );
    assert_json_error(&bad_ttl, 2);

    let over_cap = run_cli(
        &["--root", r, "--format", "json", "put", "--max-bytes", "4"],
        Some(b"12345"),
    );
    let err = assert_json_error(&over_cap, 2);
    assert_eq!(err["error_code"], "CAS_SIZE_LIMIT_EXCEEDED");

    #[cfg(unix)]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let bad_utf8 = Command::new(bin())
            .args([
                OsStr::new("--root"),
                OsStr::new(r),
                OsStr::new("--format"),
                OsStr::new("json"),
                OsStr::new("put"),
                OsStr::new("--input"),
                OsStr::from_bytes(b"bad\xff"),
            ])
            .output()
            .expect("spawn acdd-cas with non-utf8 arg");
        assert_ne!(bad_utf8.status.code(), Some(101));
        assert!(bad_utf8.status.code().is_some());
        let env: serde_json::Value = serde_json::from_slice(&bad_utf8.stderr)
            .expect("non-utf8 path arg should emit JSON error envelope");
        assert_eq!(env["exit_code"], bad_utf8.status.code().unwrap());
    }

    // Default --root resolves to ~/.acdd/cas across different CWDs, never cwd-relative .acdd/cas.
    let home_dir = dir.path().join("home");
    let cwd_a = dir.path().join("cwd-a");
    let cwd_b = dir.path().join("cwd-b");
    fs::create_dir_all(&home_dir).unwrap();
    fs::create_dir_all(&cwd_a).unwrap();
    fs::create_dir_all(&cwd_b).unwrap();
    let mut put_a = Command::new(bin());
    put_a
        .current_dir(&cwd_a)
        .env("HOME", &home_dir)
        .args(["--format", "json", "put", "--class", "opaque"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child_a = put_a.spawn().unwrap();
    child_a
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"home-vault-payload")
        .unwrap();
    let out_a = child_a.wait_with_output().unwrap();
    let digest_a = json_stdout(&out_a)["digest"].as_str().unwrap().to_owned();
    assert!(!cwd_a.join(".acdd").exists());
    assert!(home_dir.join(".acdd").join("cas").is_dir());

    let cat_b = Command::new(bin())
        .current_dir(&cwd_b)
        .env("HOME", &home_dir)
        .args(["cat", &digest_a])
        .output()
        .unwrap();
    assert!(cat_b.status.success());
    assert_eq!(cat_b.stdout, b"home-vault-payload");
    assert!(!cwd_b.join(".acdd").exists());

    let unset_home = Command::new(bin())
        .current_dir(&cwd_a)
        .env_remove("HOME")
        .env_remove("USERPROFILE")
        .args(["--format", "json", "gc"])
        .output()
        .unwrap();
    assert_json_error(&unset_home, 2);
}

#[test]
fn cli_blob_stream_receipt_lease_pin_gc_shred_matrix() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("cas");
    let r = root.to_str().unwrap();

    // put (stdin) + dedup + cat + materialize
    let put = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "put", "--class", "opaque"],
        Some(b"hello-cas"),
    ));
    let digest = put["digest"].as_str().unwrap().to_owned();
    assert_eq!(put["outcome"], "stored");
    assert!(put.get("scrubber_version").is_none());
    let put2 = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "put", "--class", "opaque"],
        Some(b"hello-cas"),
    ));
    assert_eq!(put2["outcome"], "deduplicated");

    let cat = run_cli(&["--root", r, "cat", &digest], None);
    assert!(cat.status.success());
    assert_eq!(cat.stdout, b"hello-cas");

    let dst = dir.path().join("out.bin");
    let mat = json_stdout(&run_cli(
        &[
            "--root",
            r,
            "--format",
            "json",
            "materialize",
            &digest,
            "--dst",
            dst.to_str().unwrap(),
            "--mode",
            "isolated",
        ],
        None,
    ));
    assert_eq!(mat["digest"], digest);
    assert_eq!(fs::read(&dst).unwrap(), b"hello-cas");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let hl = dir.path().join("out.hl");
        json_stdout(&run_cli(
            &[
                "--root",
                r,
                "--format",
                "json",
                "materialize",
                &digest,
                "--dst",
                hl.to_str().unwrap(),
                "--mode",
                "readonly-hardlink",
            ],
            None,
        ));
        let m = fs::metadata(&hl).unwrap();
        assert!(m.permissions().readonly() && m.nlink() >= 2);
    }

    // put --class stream scrubs secrets before storing
    let stream_put = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "put", "--class", "stream"],
        Some(b"API_KEY=supersecretvalue123456\n"),
    ));
    assert_eq!(stream_put["scrubber_version"], "1");
    let stream_digest = stream_put["digest"].as_str().unwrap().to_owned();
    let stream_cat = run_cli(&["--root", r, "cat", &stream_digest], None);
    assert!(stream_cat.status.success());
    assert!(!String::from_utf8_lossy(&stream_cat.stdout).contains("supersecretvalue123456"));

    // seal-stream with secret split across exact 64 KiB boundary
    let mut payload = vec![b'a'; 65_536 - 10];
    payload.extend_from_slice(b"API_KEY=supersecretvalue123456\n");
    payload.extend(std::iter::repeat_n(b'z', 1024));
    let sealed = json_stdout(&run_cli(
        &[
            "--root",
            r,
            "--format",
            "json",
            "seal-stream",
            "--mode",
            "raw",
            "--live-log",
            "tmp/live.log",
            "--tail-chunks",
            "1",
        ],
        Some(&payload),
    ));
    assert_eq!(sealed["mode"], "raw");
    assert_eq!(sealed["scrubber_version"], "1");
    assert!(sealed["chunks"].as_array().unwrap().len() >= 2);
    let tail = sealed["tail_utf8"].as_str().unwrap();
    assert!(!tail.contains("aaaa"));
    assert!(!tail.contains("supersecretvalue123456"));
    assert!(!tail.contains("persecretvalue123456"));
    let base = ["--root", r, "--format", "json"];
    let jcli =
        |extra: &[&str], s: Option<&[u8]>| json_stdout(&run_cli(&[&base[..], extra].concat(), s));
    let compact = jcli(&["seal-stream", "--mode", "compact"], Some(b"compact-mode"));
    assert_eq!(compact["mode"], "compact");
    let over = run_cli(
        &[&base[..], &["seal-stream", "--max-bytes", "4"]].concat(),
        Some(b"0123456789"),
    );
    assert!(!over.status.success());
    #[cfg(unix)]
    assert!(!contains_bytes(
        &root.join("blobs"),
        b"supersecretvalue123456"
    ));

    // tail-live: raw text read, --max-bytes cap, and typed JSON envelope
    let live_raw = run_cli(&["--root", r, "tail-live", "tmp/live.log"], None);
    assert!(live_raw.status.success());
    assert!(!live_raw.stdout.is_empty());
    let live_cap = run_cli(
        &[
            "--root",
            r,
            "tail-live",
            "tmp/live.log",
            "--max-bytes",
            "16",
        ],
        None,
    );
    assert!(live_cap.status.success());
    assert_eq!(live_cap.stdout.len(), 16);
    assert_eq!(&live_cap.stdout[..], &live_raw.stdout[..16]);
    let live_json = json_stdout(&run_cli(
        &[
            "--root",
            r,
            "--format",
            "json",
            "tail-live",
            "tmp/live.log",
            "--max-bytes",
            "16",
        ],
        None,
    ));
    assert_eq!(live_json["path"], "tmp/live.log");
    assert_eq!(live_json["offset"], 16);
    assert_eq!(live_json["bytes_read"], 16);
    assert_eq!(
        live_json["content_utf8"].as_str().unwrap().len(),
        live_cap.stdout.len()
    );

    // receipt store + load + tail (distinct raw vs compact tracks)
    let chunk_uri = sealed["chunks"][0].as_str().unwrap();
    let chunk_uri2 = sealed["chunks"][1].as_str().unwrap();
    let raw_put = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "put"],
        Some(b"raw-track-marker\n"),
    ));
    let raw_uri = raw_put["digest"].as_str().unwrap();
    let compact_put = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "put"],
        Some(b"compact-track-marker\n"),
    ));
    let compact_uri = compact_put["digest"].as_str().unwrap();
    let receipt_json = serde_json::json!({
        "schema_version": "acdd.gate_receipt.v1",
        "scrubber_version": "1",
        "task_diff": digest,
        "verify_output": [chunk_uri, chunk_uri2],
        "session_transcript_chunks": { "raw": [chunk_uri, raw_uri], "compact": [chunk_uri, compact_uri] },
        "sandbox_egress_audit": []
    });
    let r_store = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "receipt", "store"],
        Some(receipt_json.to_string().as_bytes()),
    ));
    let r_digest = r_store["digest"].as_str().unwrap();
    let r_load = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "receipt", "load", r_digest],
        None,
    ));
    assert_eq!(r_load["schema_version"], "acdd.gate_receipt.v1");
    let r_tail = run_cli(
        &[
            "--root",
            r,
            "receipt",
            "tail",
            r_digest,
            "--track",
            "verify",
            "--max-chunks",
            "1",
        ],
        None,
    );
    assert!(r_tail.status.success());
    let r_tail_s = String::from_utf8_lossy(&r_tail.stdout);
    assert!(!r_tail_s.contains("aaaa"));
    assert!(!r_tail_s.contains("supersecretvalue123456"));
    let r_tail_raw = run_cli(
        &[
            "--root",
            r,
            "receipt",
            "tail",
            r_digest,
            "--track",
            "raw",
            "--max-chunks",
            "1",
        ],
        None,
    );
    assert!(r_tail_raw.status.success());
    assert_eq!(r_tail_raw.stdout, b"raw-track-marker\n");
    let r_tail_compact = run_cli(
        &[
            "--root",
            r,
            "receipt",
            "tail",
            r_digest,
            "--track",
            "compact",
            "--max-chunks",
            "1",
        ],
        None,
    );
    assert!(r_tail_compact.status.success());
    assert_eq!(r_tail_compact.stdout, b"compact-track-marker\n");

    // lease-dir acquire + reap
    let lease = json_stdout(&run_cli(
        &[
            "--root",
            r,
            "--format",
            "json",
            "lease-dir",
            "acquire",
            "--ttl-ms",
            "0",
            "--ref",
            &digest,
        ],
        None,
    ));
    assert!(!lease["lease_id"].as_str().unwrap().is_empty());
    let reap = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "lease-dir", "reap"],
        None,
    ));
    assert_eq!(reap["reclaimed"], 1);

    // pin add / list / shred refusal (exit 3) / shred force (exit 0) / unpin
    json_stdout(&run_cli(
        &[
            "--root", r, "--format", "json", "pin", "add", &digest, "--kind", "blob", "--label",
            "k",
        ],
        None,
    ));
    let list = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "pin", "list"],
        None,
    ));
    assert_eq!(list["pins"].as_array().unwrap().len(), 1);
    assert_eq!(list["pins"][0]["label"], "k");

    let refused = run_cli(&["--root", r, "--format", "json", "shred", &digest], None);
    let ref_err = assert_json_error(&refused, 3);
    assert_eq!(ref_err["error_code"], "CAS_BLOB_PINNED");
    assert!(run_cli(&["--root", r, "cat", &digest], None)
        .status
        .success());

    let forced = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "shred", &digest, "--force"],
        None,
    ));
    assert_eq!(forced["changed"], true);

    // default grace protects fresh blobs on `gc --max-size 0`
    let gc_grace = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "gc", "--max-size", "0"],
        None,
    ));
    assert!(gc_grace["evicted"].as_array().unwrap().is_empty());
    assert!(run_cli(&["--root", r, "cat", raw_uri], None)
        .status
        .success());

    // receipt-manifest pin protects transitive chunks; --protect protects explicit digest; others evicted
    json_stdout(&run_cli(
        &[
            "--root",
            r,
            "--format",
            "json",
            "pin",
            "add",
            r_digest,
            "--kind",
            "receipt-manifest",
            "--label",
            "rm",
        ],
        None,
    ));
    let gc = json_stdout(&run_cli(
        &[
            "--root",
            r,
            "--format",
            "json",
            "gc",
            "--max-size",
            "0",
            "--grace-ttl-ms",
            "0",
            "--protect",
            &stream_digest,
        ],
        None,
    ));
    assert!(gc["scanned"].as_u64().unwrap() >= 1);
    assert!(run_cli(&["--root", r, "cat", raw_uri], None)
        .status
        .success());
    assert!(run_cli(&["--root", r, "cat", compact_uri], None)
        .status
        .success());
    assert!(run_cli(&["--root", r, "cat", &stream_digest], None)
        .status
        .success());
    json_stdout(&run_cli(
        &["--root", r, "--format", "json", "pin", "unpin", r_digest],
        None,
    ));
    // live lease protects referenced blob even when unpinned and grace is 0
    jcli(
        &[
            "lease-dir",
            "acquire",
            "--ttl-ms",
            "60000",
            "--ref",
            &stream_digest,
        ],
        None,
    );
    let gc_evict = jcli(&["gc", "--max-size", "0", "--grace-ttl-ms", "0"], None);
    assert!(gc_evict["protected_leased"].as_u64().unwrap() >= 1);
    assert!(!gc_evict["evicted"].as_array().unwrap().is_empty());
    assert!(run_cli(&["--root", r, "cat", &stream_digest], None)
        .status
        .success());
    assert!(!run_cli(&["--root", r, "cat", raw_uri], None)
        .status
        .success());

    let unpin = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "pin", "unpin", chunk_uri],
        None,
    ));
    assert_eq!(unpin["changed"], false);
}

#[cfg(unix)]
#[test]
fn cli_rejects_symlinks_for_root_input_and_materialize_dst() {
    use std::os::unix::fs::symlink;

    let dir = tempdir().unwrap();
    let real_root = dir.path().join("real");
    fs::create_dir_all(&real_root).unwrap();
    let root_link = dir.path().join("root-link");
    symlink(&real_root, &root_link).unwrap();

    let bad_root = run_cli(
        &[
            "--root",
            root_link.to_str().unwrap(),
            "--format",
            "json",
            "pin",
            "list",
        ],
        None,
    );
    assert_json_error(&bad_root, 3);

    let secret = dir.path().join("secret.txt");
    fs::write(&secret, b"external").unwrap();
    let input_link = dir.path().join("in-link.txt");
    symlink(&secret, &input_link).unwrap();
    let r = real_root.to_str().unwrap();
    let bad_in = run_cli(
        &[
            "--root",
            r,
            "--format",
            "json",
            "put",
            "--input",
            input_link.to_str().unwrap(),
        ],
        None,
    );
    assert_json_error(&bad_in, 3);

    let put = json_stdout(&run_cli(
        &["--root", r, "--format", "json", "put"],
        Some(b"safe"),
    ));
    let digest = put["digest"].as_str().unwrap();
    let dst_link = dir.path().join("dst-link.bin");
    symlink(&secret, &dst_link).unwrap();
    let bad_dst = run_cli(
        &[
            "--root",
            r,
            "--format",
            "json",
            "materialize",
            digest,
            "--dst",
            dst_link.to_str().unwrap(),
            "--mode",
            "readonly-hardlink",
        ],
        None,
    );
    assert_json_error(&bad_dst, 3);
    assert_eq!(fs::read(&secret).unwrap(), b"external");

    let live_dir = real_root.join("tmp");
    fs::create_dir_all(&live_dir).unwrap();
    let live_link = live_dir.join("live-link.log");
    symlink(&secret, &live_link).unwrap();
    let bad_live = run_cli(
        &[
            "--root",
            r,
            "--format",
            "json",
            "tail-live",
            "tmp/live-link.log",
        ],
        None,
    );
    assert_json_error(&bad_live, 3);
}

fn read_dir_names(dir: &Path) -> std::collections::BTreeSet<String> {
    fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read_dir {} failed: {e}", dir.display()))
        .map(|entry| {
            entry
                .unwrap_or_else(|e| panic!("dir entry {} failed: {e}", dir.display()))
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn run_cli_in_tmpdir(args: &[&str], stdin_bytes: Option<&[u8]>, tmpdir: &Path) -> Output {
    run_cli_inner(args, stdin_bytes, Some(tmpdir))
}

#[test]
fn concurrent_put_pin_gc_and_lease_heartbeat_stress_zero_tmp_leak() {
    use crate::TestClock;
    use acdd_cas::blob::{BlobStore, PutOutcome};
    use acdd_cas::digest::CasContentClass;
    use acdd_cas::gc::{GcEngine, GcPolicy};
    use acdd_cas::layout::CasLayout;
    use acdd_cas::lease::{LeaseDir, LeaseMetadata, LeaseReaper};
    use acdd_cas::pin::{PinKind, PinRegistry};
    use acdd_cas::receipt::ReceiptStore;
    use std::sync::{Arc, Barrier};
    use std::thread;

    let scratch = tempdir().unwrap();
    let scratch_before = read_dir_names(scratch.path());
    let dir = tempdir().unwrap();
    let root = dir.path().join("cas");
    let layout = CasLayout::open(&root).unwrap();
    let clock = Arc::new(TestClock::new(1_000_000));
    let blobs = BlobStore::open(layout.clone(), clock.clone());
    let pins = PinRegistry::new(layout.clone(), clock.clone());
    let receipts = ReceiptStore::new(blobs.clone());
    let reaper = LeaseReaper::new(layout.clone(), clock.clone());
    let gc = GcEngine::new(blobs.clone(), receipts, reaper, pins.clone(), clock.clone());

    // Grace-TTL window: overlap a real dedup `put` with a nonzero-grace GC sweep after snapshot.
    let set_mtime = |d: &acdd_cas::CasDigest, ms: u64| {
        let f = fs::File::open(layout.blob_path(d)).unwrap();
        let d_ms = std::time::Duration::from_millis(ms);
        f.set_modified(std::time::UNIX_EPOCH + d_ms).unwrap();
    };
    let mut hit_mid_sweep = false;
    for attempt in 0..32u64 {
        let base_ms = 1_000_000 + attempt * 10_000;
        let _ = (attempt > 0).then(|| clock.advance_ms(9_000));
        let mut pads: Vec<_> = (0..128u8)
            .map(|i| {
                let p = format!("cli-grace-pad-{i:03}");
                let (d, _) = blobs.put(CasContentClass::Opaque, p.as_bytes()).unwrap();
                set_mtime(&d, base_ms);
                d
            })
            .collect();
        pads.sort();
        let first_pad = layout.blob_path(&pads[0]);
        let (stale_d, _) = blobs.put(CasContentClass::Opaque, b"stale-blob").unwrap();
        let (grace_d, _) = blobs.put(CasContentClass::Opaque, b"grace-blob").unwrap();
        set_mtime(&stale_d, base_ms + 100);
        set_mtime(&grace_d, base_ms + 200);
        clock.advance_ms(1_000);
        let gc_c = gc.clone();
        let pol = GcPolicy {
            max_size_bytes: 0,
            grace_ttl_ms: 500,
            extra_protected: Default::default(),
        };
        let gh = thread::spawn(move || gc_c.collect_garbage(&pol).unwrap());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while first_pad.exists() {
            assert!(std::time::Instant::now() < deadline, "pad eviction timeout");
            thread::yield_now();
        }
        let (_, dedup_out) = blobs.put(CasContentClass::Opaque, b"grace-blob").unwrap();
        let grace_gc = gh.join().expect("grace gc thread clean");
        if dedup_out == PutOutcome::Deduplicated {
            let g_len = blobs.blob_metadata(&grace_d).unwrap().unwrap();
            assert!(grace_gc.evicted.contains(&stale_d) && !grace_gc.evicted.contains(&grace_d));
            assert_eq!(
                (grace_gc.protected_grace, grace_gc.bytes_after),
                (1, g_len.compressed_len)
            );
            assert_eq!(blobs.cat(&grace_d).unwrap(), b"grace-blob");
            assert!(blobs.cat(&stale_d).is_err());
            hit_mid_sweep = true;
            break;
        }
    }
    assert!(hit_mid_sweep, "dedup put missed active grace-TTL sweep");

    // Protected anchors + observable lease heartbeat renewal.
    let (pinned_d, _) = blobs
        .put(CasContentClass::Opaque, b"pinned-anchor")
        .unwrap();
    pins.pin(&pinned_d, PinKind::Blob, Some("anchor".into()))
        .unwrap();
    let (leased_d, _) = blobs
        .put(CasContentClass::Opaque, b"leased-anchor")
        .unwrap();
    let mut live_lease = LeaseDir::acquire(layout.clone(), clock.clone(), 500, vec![]).unwrap();
    live_lease
        .set_referenced_digests(vec![leased_d.clone()])
        .unwrap();
    let live_path = live_lease.path().to_path_buf();
    let hb0 = live_lease.metadata().heartbeat_at_ms;
    let expired_id = LeaseDir::acquire(layout.clone(), clock.clone(), 100, vec![])
        .unwrap()
        .lease_id()
        .clone();

    let barrier = Arc::new(Barrier::new(5));
    let mut handles = Vec::new();
    for worker in 0..3 {
        let b = blobs.clone();
        let bar = barrier.clone();
        handles.push(thread::spawn(move || {
            bar.wait();
            for i in 0..16 {
                let data = format!("worker-{worker}-blob-{i}");
                let (d, _) = b.put(CasContentClass::Opaque, data.as_bytes()).unwrap();
                match b.cat(&d) {
                    Ok(bytes) => assert_eq!(bytes, data.as_bytes()),
                    Err(acdd_cas::CasError::NotFound(_)) => {}
                    Err(e) => panic!("unexpected concurrent cat error: {e}"),
                }
            }
        }));
    }
    {
        let bar = barrier.clone();
        let gc_c = gc.clone();
        handles.push(thread::spawn(move || {
            bar.wait();
            for _ in 0..4 {
                let _ = gc_c
                    .collect_garbage(&GcPolicy {
                        max_size_bytes: 0,
                        grace_ttl_ms: 0,
                        extra_protected: Default::default(),
                    })
                    .unwrap();
            }
        }));
    }
    barrier.wait();
    clock.advance_ms(300);
    live_lease.renew_heartbeat().unwrap();
    let raw_meta = fs::read(live_path.join(".lease.json")).unwrap();
    let persisted: LeaseMetadata = serde_json::from_slice(&raw_meta).unwrap();
    assert!(persisted.heartbeat_at_ms > hb0);
    let _ = LeaseReaper::new(layout.clone(), clock.clone())
        .reap_expired()
        .unwrap();
    for h in handles {
        h.join().expect("worker thread clean");
    }

    // Final quota GC preserves exact protected anchors.
    let expected_bytes = blobs
        .blob_metadata(&pinned_d)
        .unwrap()
        .unwrap()
        .compressed_len
        + blobs
            .blob_metadata(&leased_d)
            .unwrap()
            .unwrap()
            .compressed_len;
    let final_gc = gc
        .collect_garbage(&GcPolicy {
            max_size_bytes: 0,
            grace_ttl_ms: 0,
            extra_protected: Default::default(),
        })
        .unwrap();
    assert_eq!(final_gc.bytes_after, expected_bytes);
    assert!(final_gc.protected_pinned >= 1 && final_gc.protected_leased >= 1);
    assert_eq!(blobs.cat(&pinned_d).unwrap(), b"pinned-anchor");
    assert_eq!(blobs.cat(&leased_d).unwrap(), b"leased-anchor");

    // Expired dropped lease reclaims; renewed dropped lease survives until past renewed TTL.
    let reap_locked = LeaseReaper::new(layout.clone(), clock.clone())
        .reap_expired()
        .unwrap();
    assert!(reap_locked.active_lock_skipped >= 1);
    assert!(!layout
        .root()
        .join("leases")
        .join(expired_id.as_str())
        .exists());
    drop(live_lease);
    clock.advance_ms(250);
    let reap_inside = LeaseReaper::new(layout.clone(), clock.clone())
        .reap_expired()
        .unwrap();
    assert!(reap_inside.unexpired_skipped >= 1);
    assert!(live_path.exists());
    clock.advance_ms(300);
    let reap_after = LeaseReaper::new(layout.clone(), clock)
        .reap_expired()
        .unwrap();
    assert!(reap_after.reclaimed >= 1);
    assert!(!live_path.exists());

    // Multi-process CLI concurrency: pre-pin anchor + TTL-only CLI lease protect before parallel GC.
    let r = root.to_str().unwrap().to_owned();
    let scratch_p = scratch.path().to_path_buf();
    let anchor_put = json_stdout(&run_cli_in_tmpdir(
        &["--root", &r, "--format", "json", "put"],
        Some(b"cli-anchor-payload"),
        &scratch_p,
    ));
    let anchor_d = anchor_put["digest"].as_str().unwrap().to_owned();
    json_stdout(&run_cli_in_tmpdir(
        &["--root", &r, "--format", "json", "pin", "add", &anchor_d],
        None,
        &scratch_p,
    ));
    let cli_leased_put = json_stdout(&run_cli_in_tmpdir(
        &["--root", &r, "--format", "json", "put"],
        Some(b"cli-leased-payload"),
        &scratch_p,
    ));
    let cli_leased_d = cli_leased_put["digest"].as_str().unwrap().to_owned();
    let overlap_put = json_stdout(&run_cli_in_tmpdir(
        &["--root", &r, "--format", "json", "put"],
        Some(b"cli-overlap-pin-payload"),
        &scratch_p,
    ));
    let overlap_d = overlap_put["digest"].as_str().unwrap().to_owned();
    let cli_lease = json_stdout(&run_cli_in_tmpdir(
        &[
            "--root",
            &r,
            "--format",
            "json",
            "lease-dir",
            "acquire",
            "--ttl-ms",
            "60000",
            "--ref",
            &cli_leased_d,
            "--ref",
            &overlap_d,
        ],
        None,
        &scratch_p,
    ));
    let cli_lease_path = cli_lease["path"].as_str().unwrap().to_owned();

    let cli_bar = Arc::new(Barrier::new(5));
    let mut procs: Vec<_> = (0..4)
        .map(|i| {
            let (r_c, sp, bar) = (r.clone(), scratch_p.clone(), cli_bar.clone());
            thread::spawn(move || {
                bar.wait();
                let data = format!("cli-proc-{i}-payload");
                json_stdout(&run_cli_in_tmpdir(
                    &["--root", &r_c, "--format", "json", "put"],
                    Some(data.as_bytes()),
                    &sp,
                ));
                let gc_out = json_stdout(&run_cli_in_tmpdir(
                    &[
                        "--root",
                        &r_c,
                        "--format",
                        "json",
                        "gc",
                        "--max-size",
                        "0",
                        "--grace-ttl-ms",
                        "0",
                    ],
                    None,
                    &sp,
                ));
                assert!(gc_out["protected_leased"].as_u64().unwrap() >= 1);
                let reap_out = json_stdout(&run_cli_in_tmpdir(
                    &["--root", &r_c, "--format", "json", "lease-dir", "reap"],
                    None,
                    &sp,
                ));
                assert!(reap_out["unexpired_skipped"].as_u64().unwrap() >= 1);
            })
        })
        .collect();
    let (r_p, sp_p, ov_p) = (r.clone(), scratch_p.clone(), overlap_d.clone());
    procs.push(thread::spawn(move || {
        cli_bar.wait();
        let args = ["--root", &r_p, "--format", "json", "pin", "add", &ov_p];
        json_stdout(&run_cli_in_tmpdir(&args, None, &sp_p));
    }));
    for p in procs {
        p.join().expect("cli thread clean");
    }
    assert!(Path::new(&cli_lease_path).exists());
    let pin_list = json_stdout(&run_cli_in_tmpdir(
        &["--root", &r, "--format", "json", "pin", "list"],
        None,
        &scratch_p,
    ));
    let pins_json = pin_list["pins"].to_string();
    assert!(pins_json.contains(&anchor_d) && pins_json.contains(&overlap_d));
    assert_eq!(
        run_cli_in_tmpdir(&["--root", &r, "cat", &anchor_d], None, &scratch_p).stdout,
        b"cli-anchor-payload"
    );
    assert_eq!(
        run_cli_in_tmpdir(&["--root", &r, "cat", &cli_leased_d], None, &scratch_p).stdout,
        b"cli-leased-payload"
    );
    assert_eq!(
        run_cli_in_tmpdir(&["--root", &r, "cat", &overlap_d], None, &scratch_p).stdout,
        b"cli-overlap-pin-payload"
    );

    // Zero residual vault staging and zero scratch leakage in controlled TMPDIR.
    assert!(read_dir_names(&root.join("tmp")).is_empty());
    let vault_path = dir.path().to_path_buf();
    drop(dir);
    assert!(!vault_path.exists());
    assert_eq!(read_dir_names(scratch.path()), scratch_before);
}
