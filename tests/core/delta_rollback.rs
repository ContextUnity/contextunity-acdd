//! Delta rollback receipt trust and cleanup matrix over a real code-map database and injected pipeline faults.

use acdd_index::pipeline::{
    build_with_cache_dir, delta_with_selection, delta_with_test_hooks, hooks::PipelineTestHooks,
};
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};

fn database_sidecars(database: &Path) -> Vec<(PathBuf, std::io::Result<fs::Metadata>)> {
    ["-wal", "-shm", "-journal"]
        .into_iter()
        .map(|suffix| {
            let path = PathBuf::from(format!("{}{suffix}", database.display()));
            let metadata = fs::symlink_metadata(&path);
            (path, metadata)
        })
        .collect()
}

#[test]
fn delta_rollback_receipt_verification_matrix() {
    use acdd_index::db;
    use serde_json::{json, Value};
    use std::time::SystemTime;

    #[derive(Clone, Copy)]
    enum Phase {
        Failure,
        Verification,
        Publication,
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Receipt {
        Trusted,
        Untrusted,
        Absent,
        Directory,
    }
    #[expect(
        clippy::struct_excessive_bools,
        reason = "table-driven fixture row; each bool toggles an independent rollback precondition"
    )]
    struct Case {
        name: &'static str,
        before: fn(&Path),
        after: fn(&Path),
        late: fn(&Path),
        phase: Phase,
        receipt: Receipt,
        drift: bool,
        wal: bool,
        tampered: bool,
        retry: bool,
    }
    fn noop(_: &Path) {}
    fn touch(db: &Path) {
        fs::File::options()
            .write(true)
            .open(db)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(SystemTime::now()))
            .unwrap();
    }
    fn epoch(db: &Path) {
        fs::File::options()
            .write(true)
            .open(db)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(SystemTime::UNIX_EPOCH))
            .unwrap();
    }
    let base = acdd_core::fs::temp::ScopedTempDir::create("acdd-delta-rollback-base").unwrap();
    fs::write(base.path().join("main.rs"), "pub fn before() {}\n").unwrap();
    let base_database = base.path().join(".acdd/code-map.sqlite");
    let first = build_with_cache_dir(
        base.path(),
        &base_database,
        None,
        &base.path().join(".acdd/extraction-cache"),
    )
    .unwrap();
    let conn = Connection::open(&base_database).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_file_delete BEFORE DELETE ON files BEGIN SELECT RAISE(ABORT, 'forced delta rollback'); END;").unwrap();
    drop(conn);
    let root = first["output_root"].as_str().unwrap();
    assert!(db::cache::publish_verified(&base_database, base.path(), root).unwrap());
    fs::write(base.path().join("main.rs"), "pub fn after_() {}\n").unwrap();
    let seed = fs::read(&base_database).unwrap();
    let copy = acdd_core::fs::temp::ScopedTempDir::create("acdd-delta-rollback-copy").unwrap();
    fs::create_dir_all(copy.path().join(".acdd")).unwrap();
    let database = copy.path().join(".acdd/code-map.sqlite");
    let receipt = PathBuf::from(format!("{}.verified.json", database.display()));
    let mut cases = Vec::new();
    for (name, before) in [
        (
            "missing",
            (|db: &Path| fs::remove_file(format!("{}.verified.json", db.display())).unwrap())
                as fn(&Path),
        ),
        ("corrupt", |db: &Path| {
            fs::write(format!("{}.verified.json", db.display()), b"invalid json").unwrap()
        }),
        ("root", |db: &Path| {
            let path = format!("{}.verified.json", db.display());
            let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            value["root"] = json!("/wrong-root");
            fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
        }),
        ("database", |db: &Path| {
            let path = format!("{}.verified.json", db.display());
            let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            value["database"] = json!("/wrong-database");
            fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
        }),
        ("identity", |db: &Path| {
            let path = format!("{}.verified.json", db.display());
            let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            value["identity"]["main"]["size"] = json!(0);
            fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
        }),
        #[cfg(unix)]
        ("permissions", |db: &Path| {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                format!("{}.verified.json", db.display()),
                fs::Permissions::from_mode(0o644),
            )
            .unwrap();
        }),
    ] {
        cases.push(Case {
            name,
            before,
            after: touch,
            late: noop,
            phase: Phase::Failure,
            receipt: Receipt::Untrusted,
            drift: false,
            wal: false,
            tampered: false,
            retry: false,
        });
    }
    cases.extend([
        Case {
            name: "tampered database",
            before: noop,
            after: |db| {
                Connection::open(db)
                    .unwrap()
                    .execute("UPDATE nodes SET name='tampered' WHERE kind='function'", [])
                    .unwrap();
            },
            late: noop,
            phase: Phase::Failure,
            receipt: Receipt::Untrusted,
            drift: false,
            wal: false,
            tampered: true,
            retry: false,
        },
        Case {
            name: "benign identity drift",
            before: noop,
            after: epoch,
            late: noop,
            phase: Phase::Failure,
            receipt: Receipt::Trusted,
            drift: true,
            wal: false,
            tampered: false,
            retry: false,
        },
        Case {
            name: "publication directory",
            before: noop,
            after: epoch,
            late: |db| {
                let path = format!("{}.verified.json", db.display());
                fs::remove_file(&path).unwrap();
                fs::create_dir(path).unwrap();
            },
            phase: Phase::Publication,
            receipt: Receipt::Directory,
            drift: false,
            wal: false,
            tampered: false,
            retry: false,
        },
        Case {
            name: "nonempty wal",
            before: noop,
            after: epoch,
            late: |db| {
                fs::write(format!("{}-wal", db.display()), b"nonempty wal").unwrap();
            },
            phase: Phase::Publication,
            receipt: Receipt::Absent,
            drift: false,
            wal: true,
            tampered: false,
            retry: false,
        },
        Case {
            name: "verification drift",
            before: noop,
            after: epoch,
            late: touch,
            phase: Phase::Verification,
            receipt: Receipt::Absent,
            drift: false,
            wal: false,
            tampered: false,
            retry: false,
        },
        Case {
            name: "publication drift",
            before: noop,
            after: epoch,
            late: touch,
            phase: Phase::Publication,
            receipt: Receipt::Absent,
            drift: false,
            wal: false,
            tampered: false,
            retry: false,
        },
        Case {
            name: "valid receipt and retry",
            before: noop,
            after: noop,
            late: noop,
            phase: Phase::Failure,
            receipt: Receipt::Trusted,
            drift: false,
            wal: false,
            tampered: false,
            retry: true,
        },
    ]);
    for case in cases {
        fs::write(&database, &seed).unwrap();
        assert!(db::cache::publish_verified(&database, base.path(), root).unwrap());
        let before = db::cache::identity(&database).unwrap();
        let hooks = match case.phase {
            Phase::Failure => PipelineTestHooks::delta_failure(case.before, case.after),
            Phase::Verification => {
                PipelineTestHooks::delta_failure_during_verification(case.after, case.late)
            }
            Phase::Publication => {
                PipelineTestHooks::delta_failure_before_publication(case.after, case.late)
            }
        };
        let error = delta_with_test_hooks(
            base.path(),
            &database,
            &[PathBuf::from("main.rs")],
            &copy.path().join(".acdd/extraction-cache"),
            &hooks,
        )
        .unwrap_err();
        assert!(
            format!("{error:#}").contains("forced delta rollback"),
            "{}: {error:#}",
            case.name
        );
        #[cfg(unix)]
        if case.name == "permissions" {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&receipt, fs::Permissions::from_mode(0o600)).unwrap();
        }
        let identity = db::cache::identity(&database).unwrap();
        assert_eq!(
            db::cache::matches_with_reason(&database, base.path(), root, &identity).is_ok(),
            case.receipt == Receipt::Trusted,
            "{}",
            case.name
        );
        if case.drift {
            assert_ne!(before, identity, "identity drift was not exercised");
        }
        if case.tampered {
            assert!(db::reader::open(&database, base.path()).is_err());
        }
        if case.receipt == Receipt::Directory {
            assert!(receipt.is_dir());
            assert_eq!(fs::read_dir(&receipt).unwrap().count(), 0);
            fs::remove_dir(&receipt).unwrap();
        }
        if case.receipt == Receipt::Absent {
            assert!(!receipt.exists());
        }
        if case.wal {
            let wal = format!("{}-wal", database.display());
            assert_eq!(fs::read(&wal).unwrap(), b"nonempty wal");
            fs::remove_file(wal).unwrap();
        }
        let conn = Connection::open(&database).unwrap();
        if !case.tampered {
            assert_eq!(
                conn.query_row("SELECT name FROM nodes WHERE name='before'", [], |row| {
                    row.get::<_, String>(0)
                })
                .unwrap(),
                "before"
            );
        }
        conn.execute_batch("DROP TRIGGER reject_file_delete;")
            .unwrap();
        drop(conn);
        if case.retry {
            assert!(
                receipt.exists(),
                "rollback must preserve the verified receipt"
            );
            let retried = delta_with_selection(
                base.path(),
                &database,
                &[PathBuf::from("main.rs")],
                None,
                Some(&copy.path().join(".acdd/extraction-cache")),
            )
            .unwrap();
            assert_ne!(retried["output_root"].as_str().unwrap(), root);
            let conn = Connection::open(&database).unwrap();
            let name: String = conn
                .query_row("SELECT name FROM nodes WHERE name='after_'", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(name, "after_");
        }
        for (sidecar, metadata) in database_sidecars(&database) {
            assert!(
                matches!(metadata, Err(error) if error.kind() == std::io::ErrorKind::NotFound),
                "{}: sidecar remains or cannot be inspected: {}",
                case.name,
                sidecar.display()
            );
        }
        if receipt.exists() {
            fs::remove_file(&receipt).unwrap();
        }
    }
}
