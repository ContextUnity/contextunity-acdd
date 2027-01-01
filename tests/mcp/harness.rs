//! MCP-specific workspaces, shared snapshots, and indexed observations.

pub use crate::common::mcp_harness::{HarnessError, HarnessResult, McpTestHarness};
use crate::common::Workspace;
use acdd_core::ports::code_client::{CodeRequest, CodeResponse};
use std::{
    fs,
    io::Write,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex, OnceLock},
};

struct ConcurrencyGate {
    limit: usize,
    active: Mutex<usize>,
    available: Condvar,
}

impl ConcurrencyGate {
    const fn new(limit: usize) -> Self {
        Self {
            limit,
            active: Mutex::new(0),
            available: Condvar::new(),
        }
    }

    fn run<T>(&self, action: impl FnOnce() -> T) -> T {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        while *guard >= self.limit {
            guard = self
                .available
                .wait(guard)
                .unwrap_or_else(|e| e.into_inner());
        }
        *guard += 1;
        drop(guard);
        struct Release<'a>(&'a ConcurrencyGate);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                let mut guard = self.0.active.lock().unwrap_or_else(|e| e.into_inner());
                *guard = guard.saturating_sub(1);
                self.0.available.notify_one();
            }
        }
        let _release = Release(self);
        action()
    }
}

static MCP_BUILD_GATE: ConcurrencyGate = ConcurrencyGate::new(4);

pub fn with_build_permit<T>(run: impl FnOnce() -> T) -> T {
    MCP_BUILD_GATE.run(run)
}

pub fn build_workspace(workspace: &Workspace) {
    with_build_permit(|| workspace.build())
}

/// Sends a single typed [`CodeRequest`] to `acdd-code stdio-oneshot` and returns its [`CodeResponse`].
pub fn run_code_rpc(root: &Path, db: &Path, request: &CodeRequest) -> anyhow::Result<CodeResponse> {
    let mut cmd = Command::new(crate::common::acdd_code_bin());
    cmd.arg("--root")
        .arg(root)
        .arg("--db")
        .arg(db)
        .arg("stdio-oneshot")
        .env(
            "ACDD_EXTRACTION_CACHE_DIR",
            root.join(".acdd/extraction-cache"),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::common::isolate_acdd_env(&mut cmd);
    let mut child = cmd.spawn()?;
    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("acdd-code stdin not piped"))?;
        let line = serde_json::to_string(request)?;
        writeln!(stdin, "{line}")?;
        stdin.flush()?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        anyhow::bail!(
            "acdd-code stdio-oneshot failed ({}): stdout={} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_line = stdout
        .lines()
        .find(|line| !line.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("empty stdout from acdd-code stdio-oneshot"))?;
    Ok(serde_json::from_str(first_line)?)
}

/// Runs `CodeRequest::Build` via `acdd-code stdio-oneshot` and returns the JSON payload.
pub fn build_workspace_json(workspace: &Workspace, db: &Path) -> anyhow::Result<serde_json::Value> {
    match with_build_permit(|| {
        run_code_rpc(
            workspace.root(),
            db,
            &CodeRequest::Build {
                output: None,
                adapter_path: None,
                full: false,
            },
        )
    })? {
        resp @ CodeResponse::Build(_) => Ok(serde_json::to_value(&resp)?),
        CodeResponse::Error { code, message } => anyhow::bail!("{code}: {message}"),
        other => anyhow::bail!("unexpected Build response: {other:?}"),
    }
}

/// Runs `CodeRequest::Delta` via `acdd-code stdio-oneshot` and returns the JSON payload.
pub fn delta_workspace_json(
    workspace: &Workspace,
    db: &Path,
    modified: &[&str],
) -> anyhow::Result<serde_json::Value> {
    let req = CodeRequest::Delta {
        modified: modified.iter().map(|s| (*s).to_owned()).collect(),
        adapter: None,
    };
    match with_build_permit(|| run_code_rpc(workspace.root(), db, &req))? {
        CodeResponse::Delta { report } => {
            let mut val = serde_json::to_value(&report)?;
            if let Some(mode) = val.get("build_mode").and_then(|v| v.as_str()) {
                let camel = match mode {
                    "incremental_delta" => Some("IncrementalDelta"),
                    "cold" => Some("Cold"),
                    "overlay" => Some("Overlay"),
                    _ => None,
                };
                if let Some(c) = camel {
                    val["build_mode"] = serde_json::json!(c);
                }
            }
            Ok(val)
        }
        CodeResponse::Error { code, message } => anyhow::bail!("{code}: {message}"),
        other => anyhow::bail!("unexpected Delta response: {other:?}"),
    }
}

/// Computes the primary-anchored overlay SQLite path `<primary>/.acdd/overlays/<slug>-<hash>.sqlite`.
pub fn overlay_path_for_worktree(
    primary_root: &Path,
    worktree_root: &Path,
) -> anyhow::Result<PathBuf> {
    let primary_canon = acdd_core::fs::workspace_paths::canonical_root(primary_root)?;
    let wt_canon = acdd_core::fs::workspace_paths::canonical_root(worktree_root)?;
    let raw_name = wt_canon
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    let mut slug: String = raw_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    if slug.is_empty() {
        slug.push_str("wt");
    }
    let digest = acdd_core::format::hash::sha256_bytes(wt_canon.to_string_lossy().as_bytes());
    let short: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    let rel = Path::new(".acdd/overlays").join(format!("{slug}-{short}.sqlite"));
    acdd_core::config::checked_child(&primary_canon, &rel)
        .map_err(|err| anyhow::anyhow!("confine overlay path '{}': {err}", rel.display()))
}

/// Captures an immutable workspace tree (and optional `.git` / prebuilt index flag) in RAM so tests
/// materialize isolated local workspaces without repeating `seed_git()`.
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
            workspace.seed_git();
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
                            ".acdd/code-map.sqlite"
                                | ".acdd/code-map.sqlite.lock"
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
            build_workspace(&workspace);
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
