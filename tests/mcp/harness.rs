//! MCP-specific workspaces, shared snapshots, and indexed observations.

pub use crate::common::mcp_harness::{HarnessError, HarnessResult, McpTestHarness};
use crate::common::workspace::{ConcurrencyGate, Workspace};
use std::{
    fs,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

static MCP_BUILD_GATE: ConcurrencyGate = ConcurrencyGate::new(4);

pub fn with_build_permit<T>(run: impl FnOnce() -> T) -> T {
    MCP_BUILD_GATE.run(run)
}

pub fn build_workspace(workspace: &Workspace) -> serde_json::Value {
    with_build_permit(|| workspace.build())
}

/// Captures an immutable workspace tree (and optional `.git` / prebuilt index) in RAM so tests
/// materialize isolated local workspaces without repeating `seed_git()` or `Workspace::build()`.
pub struct WorkspaceSnapshot {
    dirs: Vec<PathBuf>,
    files: Vec<(PathBuf, Vec<u8>)>,
    has_indexed_db: bool,
}

impl WorkspaceSnapshot {
    pub fn capture(files: &[(&str, &str)], seed_git: bool) -> Self {
        Self::capture_inner(files, seed_git, false)
    }

    pub fn capture_indexed(files: &[(&str, &str)], seed_git: bool) -> Self {
        Self::capture_inner(files, seed_git, true)
    }

    fn capture_inner(files: &[(&str, &str)], seed_git: bool, build_index: bool) -> Self {
        let workspace = Workspace::with_files(files);
        if seed_git {
            workspace
                .seed_git()
                .expect("capture snapshot git seed should succeed");
        }
        if build_index {
            with_build_permit(|| workspace.build());
        }
        let root = workspace.root();
        let mut dirs = Vec::new();
        let mut captured_files = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let mut children = fs::read_dir(&dir)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect::<Vec<_>>();
            children.sort();
            for path in children {
                let rel = path.strip_prefix(root).unwrap().to_path_buf();
                if rel == Path::new(".git/hooks")
                    || matches!(
                        rel.to_str(),
                        Some(
                            ".acdd/code-map.sqlite.lock"
                                | ".acdd/code-map.sqlite.verified.json"
                                | ".acdd/code-map.sqlite-wal"
                                | ".acdd/code-map.sqlite-shm"
                        )
                    )
                {
                    continue;
                }
                let meta = match fs::symlink_metadata(&path) {
                    Ok(meta) => meta,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(err) => panic!("symlink_metadata {}: {err}", path.display()),
                };
                if meta.is_dir() {
                    dirs.push(rel);
                    stack.push(path);
                } else if meta.is_file() {
                    match fs::read(&path) {
                        Ok(bytes) => captured_files.push((rel, bytes)),
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(err) => panic!("read {}: {err}", path.display()),
                    }
                }
            }
        }
        Self {
            dirs,
            files: captured_files,
            has_indexed_db: build_index,
        }
    }

    pub fn materialize(&self) -> Workspace {
        let workspace = Workspace::new();
        for dir in &self.dirs {
            fs::create_dir_all(workspace.path(dir)).unwrap();
        }
        for (path, bytes) in &self.files {
            workspace.write_bytes(path, bytes);
        }
        if self.has_indexed_db {
            use acdd_code::{
                models::FileEntry,
                store::commitments::{
                    core::compute_merkle_root, read_metadata, write_metadata, MetadataKey as K,
                },
            };

            let conn = rusqlite::Connection::open(workspace.db()).unwrap();
            conn.execute_batch("PRAGMA synchronous = OFF;").unwrap();
            let canonical_root = workspace.canonical_root().to_string_lossy().into_owned();
            write_metadata(&conn, K::WorkspaceRoot, &canonical_root).unwrap();

            let raw_inventory = read_metadata(&conn, K::InventorySnapshot).unwrap();
            let mut entries: Vec<FileEntry> = serde_json::from_str(&raw_inventory).unwrap();
            for entry in &mut entries {
                let path = workspace.path(&entry.path);
                if let Ok(meta) = fs::symlink_metadata(&path) {
                    if !meta.file_type().is_symlink() && meta.is_file() {
                        entry.mtime_ns = meta
                            .modified()
                            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos();
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::MetadataExt;
                            entry.identity = [
                                meta.dev(),
                                meta.ino(),
                                meta.ctime()
                                    .cast_unsigned()
                                    .wrapping_mul(1_000_000_000)
                                    .wrapping_add(meta.ctime_nsec().cast_unsigned()),
                            ];
                        }
                    }
                }
            }
            write_metadata(
                &conn,
                K::InventorySnapshot,
                &serde_json::to_string(&entries).unwrap(),
            )
            .unwrap();
            write_metadata(
                &conn,
                K::CorpusHash,
                &acdd_core::format::hash::sha256_serde_json_hex(&entries).unwrap(),
            )
            .unwrap();

            let domains = conn
                .prepare("SELECT domain, CASE WHEN typeof(digest)='blob' THEN lower(hex(digest)) ELSE digest END FROM domain_commitments WHERE owner_id=0 ORDER BY domain")
                .unwrap()
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            let merkle_keys = [
                K::SchemaVersion.as_str(),
                K::IndexSemanticsVersion.as_str(),
                K::IndexerEngine.as_str(),
                K::WorkspaceRoot.as_str(),
                K::Adapter.as_str(),
                K::CorpusHash.as_str(),
                K::CommitmentAlgorithm.as_str(),
                K::InventorySnapshot.as_str(),
                K::ManifestDigest.as_str(),
            ];
            let metadata = conn
                .prepare("SELECT key, value FROM metadata WHERE key IN (?1,?2,?3,?4,?5,?6,?7,?8,?9) ORDER BY key")
                .unwrap()
                .query_map(merkle_keys, |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            let output_root = compute_merkle_root(&domains, &metadata);
            write_metadata(&conn, K::OutputRoot, &output_root).unwrap();
            drop(conn);
            acdd_code::store::cache::publish_verified(
                &workspace.db(),
                &workspace.canonical_root(),
                &output_root,
            )
            .unwrap();
        }
        workspace
    }
}

/// Shared read-only MCP harness backed by a process-wide [`WorkspaceSnapshot`] (`OnceLock`)
/// materialized into a per-test RAII [`Workspace`].
pub struct SharedReadonlyMcpHarness {
    // Drop the child MCP client before removing the temporary workspace directory.
    client: Option<McpTestHarness>,
    workspace: Workspace,
}

impl SharedReadonlyMcpHarness {
    pub fn shared(
        slot: &'static OnceLock<WorkspaceSnapshot>,
        files: &[(&str, &str)],
        seed_git: bool,
    ) -> Self {
        let snapshot = slot.get_or_init(|| WorkspaceSnapshot::capture_indexed(files, seed_git));
        let workspace = snapshot.materialize();
        let client = McpTestHarness::new(&workspace).expect("shared MCP initialize");
        Self {
            workspace,
            client: Some(client),
        }
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub fn finish(mut self) -> HarnessResult<()> {
        if let Some(client) = self.client.take() {
            client.finish()?;
        }
        Ok(())
    }
}

impl Deref for SharedReadonlyMcpHarness {
    type Target = McpTestHarness;

    fn deref(&self) -> &Self::Target {
        self.client.as_ref().expect("MCP harness active")
    }
}

impl DerefMut for SharedReadonlyMcpHarness {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.client.as_mut().expect("MCP harness active")
    }
}

impl McpTestHarness {
    /// Builds an indexed workspace directly for this harness instance.
    pub fn indexed(files: &[(&str, &str)]) -> HarnessResult<Self> {
        let workspace = Arc::new(Workspace::with_files(files));
        build_workspace(&workspace);
        Self::new(&workspace).map(|mut harness| {
            harness._workspace_owner = Some(workspace);
            harness
        })
    }

    pub fn indexed_workspace(files: &[(&str, &str)]) -> (Arc<Workspace>, HarnessResult<Self>) {
        let workspace = Arc::new(Workspace::with_files(files));
        build_workspace(&workspace);
        let harness = Self::new(&workspace).map(|mut harness| {
            harness._workspace_owner = Some(Arc::clone(&workspace));
            harness
        });
        (workspace, harness)
    }

    pub fn workspace(&self) -> &Workspace {
        self._workspace_owner
            .as_deref()
            .expect("workspace owner must be present on indexed harness")
    }
}

pub fn session_workspace() -> Workspace {
    static SESSION_SNAPSHOT: OnceLock<WorkspaceSnapshot> = OnceLock::new();
    let snapshot = SESSION_SNAPSHOT.get_or_init(|| {
        WorkspaceSnapshot::capture(
            &[
                ("AGENTS.md", "# Rules\n"),
                (".gitignore", ".acdd/\n"),
                (
                    "acdd.yaml",
                    "roots: [src/]\nspecs:\n  milestones:\n    path: docs/milestones\n",
                ),
                ("src/lib.rs", "pub fn entry() {}\n"),
                (
                    "docs/milestones/010-session.md",
                    "---\nid: m-session\ntitle: Sessions\ndoc_type: milestone\nstatus: active\n---\n# Sessions\n\n### task: first\n```yaml\ntask_ref: first\ntarget: Session independence\nscope: [src/]\n```\n",
                ),
                (
                    ".acdd/workflows/default.yaml",
                    "version: 2\ngit:\n  isolation: in_place\n  worktrees: manual\npaths:\n  instructions: [\"**/AGENTS.md\", \"TESTS.md\"]\nagents:\n  worker: {mode: subagent}\ncommands:\n  check:\n    command: \"printf 'test result: ok. 1 passed; 0 failed;\\\\n'\"\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: build\n          agent: worker\n          proof: none\n          context: [paths.instructions]\n          pass: review\n        - id: review\n          agent: worker\n          proof: command\n          command: check\n          independent_from: [build]\n          need: [build]\n          pass: deliver\n        - id: deliver\n          agent: worker\n          need: [build, review]\n          save: none\n",
                ),
            ],
            true,
        )
    });
    snapshot.materialize()
}

#[test]
fn indexed_workspace_is_removed_after_its_last_harness_owner_drops() {
    let (workspace, harness) = McpTestHarness::indexed_workspace(&[(
        "src/indexed-owner-regression.rs",
        "pub fn indexed_owner_regression() {}\n",
    )]);
    let root = workspace.root().to_path_buf();
    let harness = harness.expect("indexed harness initializes");

    drop(workspace);
    assert!(root.is_dir(), "the harness retains its indexed workspace");

    drop(harness);
    assert!(
        !root.exists(),
        "the workspace is removed after its final owner drops"
    );
}
