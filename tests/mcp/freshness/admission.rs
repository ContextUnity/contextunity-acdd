use super::*;

#[test]
fn worktree_churn_keeps_one_registration_for_the_shared_slot() {
    let owner = Workspace::with_files(&[("main.rs", "pub fn first() {}\n")]);
    let server = in_process_server(&owner);
    snapshot(&server).unwrap();
    let roots: [PathBuf; 5] = std::array::from_fn(|i| {
        let root = owner.path(format!(".acdd/churn-{i}"));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("main.rs"), "pub fn other() {}\n").unwrap();
        root
    });
    for root in roots {
        let mut rebound = server.clone();
        rebound.db = root.join(".acdd/code-map.sqlite");
        rebound.root = root;
        snapshot(&rebound).unwrap();
        assert_eq!(server.reader_registration_count().unwrap(), 1);
    }
}

#[derive(Clone, Copy, Debug)]
enum ReceiptFault {
    Corrupt,
    Directory,
    Missing,
}

#[test]
fn receipt_failures_report_diagnostics_and_recover() {
    let ws = Workspace::with_files(&[("main.rs", "pub fn before() {}\n")]);
    let server = in_process_server(&ws);
    let first = snapshot(&server).unwrap();
    let database = server.db.clone();
    drop(server);
    let receipt = PathBuf::from(format!("{}.verified.json", database.display()));
    assert!(receipt.exists());

    for (fault, expected_diagnostic) in [
        (
            ReceiptFault::Corrupt,
            Some(("verified receipt unavailable", "expected value")),
        ),
        (ReceiptFault::Missing, None),
        (
            ReceiptFault::Directory,
            Some((
                "verified receipt publication failed",
                "output must not be a directory",
            )),
        ),
    ] {
        match fault {
            ReceiptFault::Corrupt => fs::write(&receipt, b"invalid json").unwrap(),
            ReceiptFault::Directory => {
                fs::remove_file(&receipt).unwrap();
                fs::create_dir(&receipt).unwrap();
            }
            ReceiptFault::Missing => fs::remove_file(&receipt).unwrap(),
        }
        let response = snapshot(&in_process_server(&ws)).unwrap();
        if let Some((message, reason)) = expected_diagnostic {
            let diagnostics = response["diagnostics"].to_string();
            assert!(diagnostics.contains(message), "{diagnostics}");
            assert!(
                diagnostics.contains(&database.display().to_string()),
                "{diagnostics}"
            );
            assert!(diagnostics.contains(reason), "{diagnostics}");
        }
        assert_eq!(response["nodes"][0]["name"], "before");
        assert_eq!(response["corpus_hash"], first["corpus_hash"]);
        assert_eq!(response["freshness"]["refresh"], "none");
        if receipt.is_dir() {
            assert_eq!(fs::read_dir(&receipt).unwrap().count(), 0);
            fs::remove_dir(&receipt).unwrap();
        } else {
            assert!(
                receipt.exists(),
                "verified database should regain its receipt"
            );
        }
    }
}

#[test]
fn query_failure_preserves_error_when_rollback_also_fails() {
    let ws = Workspace::with_files(&[("main.rs", "pub fn before() {}\n")]);
    let server = in_process_server(&ws);
    let error = server
        .read(|reader| {
            reader.rollback()?;
            anyhow::bail!("intentional query failure")
        })
        .unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("intentional query failure"), "{message}");
    assert!(message.contains("query rollback failed"), "{message}");
    assert_eq!(snapshot(&server).unwrap()["nodes"][0]["name"], "before");
    snapshot(&server).unwrap();
    assert!(server
        .read(|_| anyhow::bail!("intentional query failure"))
        .is_err());
    snapshot(&server).unwrap();
    let err = server
        .read(|_| {
            IndexFixture::open(&server.db).tamper_function_names("tampered")?;
            Ok(json!({"should_not_escape": true}))
        })
        .unwrap_err();
    assert!(err.to_string().contains("generation changed"));
    assert!(snapshot(&server).is_err());
}

#[derive(Debug)]
enum AdmissionFault {
    Foreign {
        cached: bool,
    },
    Corruption {
        mismatch: &'static str,
        corruption: IndexCorruption,
    },
    Bytes(&'static [u8]),
    TamperedRoots,
    #[cfg(unix)]
    Symlink,
    Legacy,
}

type AdmissionCase = (AdmissionFault, bool, bool);

fn run_admission_cases(cases: &[AdmissionCase]) {
    use crate::harness::WorkspaceSnapshot;
    use std::sync::OnceLock;

    static ADMISSION_SEED: OnceLock<WorkspaceSnapshot> = OnceLock::new();
    let ws = ADMISSION_SEED
        .get_or_init(|| {
            WorkspaceSnapshot::capture_indexed(
                &[
                    ("main.rs", "pub fn current() {}\n"),
                    ("src/main.rs", "pub fn original() {}\n"),
                    ("README.md", "# Current\nIndexed documentation.\n"),
                ],
                false,
            )
        })
        .materialize();
    let other = cases
        .iter()
        .any(|(fault, _, _)| matches!(fault, AdmissionFault::Foreign { .. }))
        .then(|| Workspace::with_files(&[("src/main.rs", "pub fn original() {}\n")]));
    let database = ws.db();
    let seed = fs::read(&database).unwrap();
    let server = Server::new(ws.root().to_path_buf(), database.clone())
        .with_cache_dir(ws.path(".acdd/extraction-cache"));
    let mut client: Option<McpTestHarness> = None;
    for &(ref fault, accepted, mcp) in cases {
        let fault_label = format!("{fault:?}");
        {
            let _readers = acdd_code::store::reader::idle::release_idle_readers(&database).unwrap();
            let _lock = acdd_code::store::cache::exclusive_lock(&database).unwrap();
            if ws.path("acdd.yaml").exists() {
                fs::remove_file(ws.path("acdd.yaml")).unwrap();
            }
            for suffix in ["-wal", "-shm", "-journal", ".verified.json"] {
                let path = PathBuf::from(format!("{}{suffix}", database.display()));
                if path.exists() {
                    fs::remove_file(path).unwrap();
                }
            }
            fs::write(&database, &seed).unwrap();
        }
        let mut direct = server.clone();
        match fault {
            AdmissionFault::Foreign { cached } => {
                let other = other.as_ref().unwrap();
                snapshot(&server).unwrap();
                direct = if *cached {
                    let mut foreign = server.clone();
                    foreign.root = other.root().to_path_buf();
                    foreign
                } else {
                    Server::new(other.root().to_path_buf(), database.clone())
                        .with_cache_dir(other.path(".acdd/extraction-cache"))
                };
            }
            AdmissionFault::Corruption {
                mismatch,
                corruption,
            } => {
                if *mismatch == "adapter" {
                    ws.write("acdd.yaml", "adapter_version: 2\n");
                } else {
                    let version = if *mismatch == "schema" {
                        MetadataVersion::Schema
                    } else {
                        MetadataVersion::Semantics
                    };
                    let index = IndexFixture::open(&database);
                    index.outdated(version);
                    index.checkpoint();
                }
                IndexFixture::corrupt_file(&database, *corruption);
            }
            AdmissionFault::Bytes(bytes) => fs::write(&database, bytes).unwrap(),
            AdmissionFault::TamperedRoots => {
                let index = IndexFixture::open(&database);
                index.tamper_function_names("tampered").unwrap();
                index.checkpoint();
                drop(index);
                ws.write("acdd.yaml", "roots:\n  - src\n");
            }
            #[cfg(unix)]
            AdmissionFault::Symlink => {
                let alias = ws.path("alias.sqlite");
                std::os::unix::fs::symlink(&database, &alias).unwrap();
                direct = Server::new(ws.root().to_path_buf(), alias)
                    .with_cache_dir(ws.path(".acdd/extraction-cache"));
            }
            AdmissionFault::Legacy => {
                rusqlite::Connection::open(&database)
                    .unwrap()
                    .execute_batch("DROP TABLE metadata")
                    .unwrap();
            }
        }
        let before = fs::read(&database).unwrap();
        let identity = acdd_code::store::cache::identity(&database).unwrap();
        if mcp {
            let client = client.get_or_insert_with(|| McpTestHarness::from_server(server.clone()));
            let response = client
                .request_value(
                    "tools/call",
                    json!({"name":"code_map_overview","arguments":{"detail":"compact","format":"json"}}),
                )
                .expect("MCP transport");
            assert_eq!(
                response["result"]["isError"] == true,
                !accepted,
                "{response}"
            );
            if accepted {
                let overview: Value = serde_json::from_str(
                    response["result"]["content"][0]["text"].as_str().unwrap(),
                )
                .unwrap();
                assert_eq!(overview["freshness"]["refresh"], "rebuild");
                assert!(acdd_code::store::reader::open(&database, ws.root()).is_ok());
            }
        }
        let result = snapshot(&direct);
        assert_eq!(result.is_ok(), accepted, "{fault_label}: {result:?}");
        if !accepted {
            assert_eq!(fs::read(&database).unwrap(), before);
            assert_eq!(
                acdd_code::store::cache::identity(&database).unwrap(),
                identity
            );
        }
        drop(direct);
        if ws.path("alias.sqlite").exists() {
            fs::remove_file(ws.path("alias.sqlite")).unwrap();
        }
    }
    if let Some(client) = client {
        client.finish().expect("server must finish successfully");
    }
}

#[test]
fn mcp_rebuild_admission_preserves_corrupt_indexes() {
    use AdmissionFault::{Bytes, Corruption};
    use IndexCorruption::{DocumentSearchData, Freelist};
    run_admission_cases(&[
        (
            Corruption {
                mismatch: "schema",
                corruption: Freelist,
            },
            false,
            true,
        ),
        (
            Corruption {
                mismatch: "schema",
                corruption: DocumentSearchData,
            },
            false,
            true,
        ),
        (
            Corruption {
                mismatch: "semantics",
                corruption: DocumentSearchData,
            },
            false,
            true,
        ),
        (
            Corruption {
                mismatch: "adapter",
                corruption: Freelist,
            },
            false,
            true,
        ),
        (Bytes(b"corrupt database"), false, true),
        (Bytes(b""), false, true),
    ]);
}

#[test]
fn mcp_rebuild_admission_rejects_tampered_roots_and_symlinks() {
    run_admission_cases(&[
        (AdmissionFault::TamperedRoots, false, true),
        #[cfg(unix)]
        (AdmissionFault::Symlink, false, false),
    ]);
}

#[test]
fn mcp_rebuild_admission_rebuilds_foreign_indexes() {
    run_admission_cases(&[
        (AdmissionFault::Foreign { cached: false }, true, false),
        (AdmissionFault::Foreign { cached: true }, true, false),
    ]);
}

#[test]
fn mcp_rebuild_admission_rebuilds_valid_legacy_index() {
    run_admission_cases(&[(AdmissionFault::Legacy, true, true)]);
}

fn assert_configured_root_admission(
    initial: &[(&str, &str)],
    mutation_path: &str,
    mutation_source: &str,
    expected_before: &[&str],
    expected_after: &[&str],
) {
    let ws = Workspace::with_gitdir(&[("acdd.yaml", "roots:\n  - src\n")])
        .expect("workspace with .git directory");
    let server = in_process_server(&ws);
    assert!(snapshot(&server).unwrap()["nodes"]
        .as_array()
        .unwrap()
        .is_empty());
    for (path, source) in initial {
        ws.write(path, source);
    }
    let read_names = |snap: &Value| -> Vec<String> {
        snap["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| node["name"].as_str().unwrap().to_owned())
            .collect()
    };
    invalidate_mcp_connection_cache(&server.db).unwrap();
    let before = snapshot(&server).unwrap();
    assert_eq!(read_names(&before), expected_before);
    ws.write(mutation_path, mutation_source);
    invalidate_mcp_connection_cache(&server.db).unwrap();
    let after = snapshot(&server).unwrap();
    assert_eq!(read_names(&after), expected_after);
    assert_eq!(after["freshness"]["refresh"], "rebuild");
}

#[test]
fn newly_created_configured_root_is_admitted() {
    assert_configured_root_admission(
        &[],
        "src/created.rs",
        "pub fn created() {}\n",
        &[],
        &["created"],
    );
}

#[test]
fn gitignored_source_under_configured_root_is_excluded_on_rebuild() {
    assert_configured_root_admission(
        &[
            ("src/visible.rs", "pub fn visible() {}\n"),
            ("src/ignored.rs", "pub fn ignored() {}\n"),
        ],
        ".gitignore",
        "src/ignored.rs\n",
        &["ignored", "visible"],
        &["visible"],
    );
}
