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
    let mut cmd = Command::new(bin());
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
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
