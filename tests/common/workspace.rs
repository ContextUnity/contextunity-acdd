use serde_json::Value;
use std::{
    env, fs,
    path::{Component, Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// Owns one isolated source workspace and its default ACDD index (zero `acdd_code`/`rusqlite` coupling).
pub struct Workspace {
    root: PathBuf,
}

/// Builds a production-encoded URI for a relative coordinate under a canonical root.
pub fn canonical_file_uri(root: &Path, relative: impl AsRef<Path>, line: Option<usize>) -> String {
    let rel = relative.as_ref();
    assert_relative(rel);
    let abs = acdd_core::fs::path_identity::canonicalize_path(root)
        .unwrap_or_else(|err| panic!("canonicalize fixture root {}: {err}", root.display()))
        .join(rel);
    let slash_path = abs
        .to_str()
        .unwrap_or_else(|| panic!("non-UTF8 fixture path: {}", abs.display()))
        .replace('\\', "/");
    assert!(
        slash_path.starts_with('/'),
        "fixture URI requires absolute path: {}",
        abs.display()
    );
    let mut uri = String::with_capacity(slash_path.len() + 16);
    uri.push_str("file://");
    for byte in slash_path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(&mut uri, "%{byte:02X}").expect("String write is infallible");
        }
    }
    if let Some(l) = line {
        use std::fmt::Write;
        write!(&mut uri, "#L{l}").expect("String write is infallible");
    }
    uri
}

fn assert_relative(relative: &Path) {
    assert!(
        !relative.is_absolute()
            && !relative.components().any(|part| matches!(
                part,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )),
        "test workspace paths must stay relative to the workspace root: {}",
        relative.display()
    );
}

impl Workspace {
    /// Creates a unique temporary directory that is removed when this value drops.
    pub fn new() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock predates unix epoch")
            .as_nanos();
        let pid = std::process::id();
        let base = env::temp_dir();
        loop {
            let idx = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("contextunity-test-{pid}-{stamp}-{idx}"));
            match fs::create_dir(&dir) {
                Ok(()) => return Self { root: dir },
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("mkdir {}: {e}", dir.display()),
            }
        }
    }

    /// Creates a workspace pre-populated with UTF-8 files.
    pub fn with_files(files: &[(&str, &str)]) -> Self {
        let ws = Self::new();
        for (path, content) in files {
            ws.write(path, content);
        }
        ws
    }

    /// Returns the root of this isolated source workspace.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the canonical root of this workspace (resolving OS temp symlinks such as macOS `/var`).
    pub fn canonical_root(&self) -> PathBuf {
        self.root
            .canonicalize()
            .expect("workspace root should canonicalize")
    }

    /// Resolves a workspace-relative path and rejects paths that escape its root.
    pub fn path(&self, relative: impl AsRef<Path>) -> PathBuf {
        let relative = relative.as_ref();
        assert_relative(relative);
        self.root.join(relative)
    }

    /// Resolves a workspace-relative path under [`Workspace::canonical_root`].
    pub fn canonical_path(&self, relative: impl AsRef<Path>) -> PathBuf {
        let relative = relative.as_ref();
        let _ = self.path(relative);
        self.canonical_root().join(relative)
    }

    /// Returns a production-encoded URI for a workspace-relative coordinate.
    pub fn file_uri(&self, relative: impl AsRef<Path>, line: Option<usize>) -> String {
        canonical_file_uri(self.root(), relative, line)
    }

    /// Returns the default code-map SQLite path for this workspace.
    pub fn db(&self) -> PathBuf {
        acdd_core::config::resolve_code_db_path(&self.root, None)
    }

    /// Writes UTF-8 source or fixture data, creating parent directories as needed.
    pub fn write(&self, relative: impl AsRef<Path>, content: &str) {
        self.write_bytes(relative, content.as_bytes());
    }

    /// Writes binary fixture data, creating parent directories as needed.
    pub fn write_bytes(&self, relative: impl AsRef<Path>, content: &[u8]) {
        let dest = self.path(relative);
        if let Some(dir) = dest.parent() {
            fs::create_dir_all(dir).expect("create fixture parent dir");
        }
        fs::write(&dest, content).expect("write fixture file");
    }

    /// Removes a workspace-relative file.
    pub fn remove(&self, relative: impl AsRef<Path>) {
        let target = self.path(relative);
        fs::remove_file(&target)
            .unwrap_or_else(|error| panic!("could not remove {}: {error}", target.display()));
    }

    /// Runs a git command inside this workspace and returns stdout on success.
    pub fn run_git(&self, args: &[&str]) -> anyhow::Result<String> {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&self.root).args(args);
        super::isolate_acdd_env(&mut cmd);
        let out = cmd.output()?;
        if !out.status.success() {
            anyhow::bail!(
                "git {:?} failed in {}:\nstdout:\n{}\nstderr:\n{}",
                args,
                self.root.display(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Initializes a git repository with signing disabled and commits all current files.
    pub fn seed_git(&self) {
        self.run_git(&["init", "-b", "main"]).unwrap();
        self.run_git(&["config", "user.name", "ACDD Test"]).unwrap();
        self.run_git(&["config", "user.email", "test@acdd.local"])
            .unwrap();
        self.run_git(&["config", "commit.gpgsign", "false"])
            .unwrap();
        self.run_git(&["add", "-A"]).unwrap();
        self.run_git(&["commit", "--allow-empty", "-m", "seed"])
            .unwrap();
    }

    /// Stages the given workspace-relative paths in git.
    pub fn stage_git_files(&self, paths: &[&str]) {
        let mut args = vec!["add", "--"];
        args.extend_from_slice(paths);
        self.run_git(&args).unwrap();
    }

    /// Commits currently staged changes in git with deterministic author/committer identity.
    pub fn commit_git(&self, message: &str, timestamp: Option<&str>) -> anyhow::Result<()> {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&self.root).args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            message,
        ]);
        if let Some(ts) = timestamp {
            cmd.env("GIT_AUTHOR_DATE", ts).env("GIT_COMMITTER_DATE", ts);
        }
        let out = cmd.output()?;
        anyhow::ensure!(
            out.status.success(),
            "git commit failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(())
    }

    /// Runs the compiled `acdd` binary against this workspace with isolated env and extraction cache.
    pub fn run_acdd_bin(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_acdd"));
        cmd.arg("--root")
            .arg(&self.root)
            .env(
                "ACDD_EXTRACTION_CACHE_DIR",
                self.path(".acdd/extraction-cache"),
            )
            .args(args);
        super::isolate_acdd_env(&mut cmd);
        cmd.output().expect("acdd should spawn")
    }

    /// Runs `acdd-code` against this workspace with isolated env and extraction cache.
    pub fn run_code_bin(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(super::acdd_code_bin());
        cmd.arg("--root")
            .arg(&self.root)
            .env(
                "ACDD_EXTRACTION_CACHE_DIR",
                self.path(".acdd/extraction-cache"),
            )
            .args(args);
        super::isolate_acdd_env(&mut cmd);
        cmd.output().expect("acdd-code should spawn")
    }

    /// Builds the default code-map via `acdd-code build`.
    pub fn build(&self) {
        self.build_to(&self.db());
    }

    /// Builds the code-map at `db_path` via `acdd-code --db <db_path> build`.
    pub fn build_to(&self, db_path: &Path) {
        let db_str = db_path.to_string_lossy().into_owned();
        let out = self.run_code_bin(&["--db", &db_str, "build"]);
        super::assertions::assert_command_succeeded(&out);
    }

    /// Builds the default code-map with an explicit adapter config path via `acdd --config ... build`.
    pub fn build_with_adapter(&self, config: &Path) {
        let cfg_str = config.to_string_lossy().into_owned();
        let db_str = self.db().to_string_lossy().into_owned();
        let out = self.run_acdd_bin(&["--config", &cfg_str, "--db", &db_str, "build"]);
        super::assertions::assert_command_succeeded(&out);
    }

    /// Runs `acdd delta` for the given paths against the default code-map.
    pub fn delta(&self, paths: &[&str]) {
        let db_str = self.db().to_string_lossy().into_owned();
        let mut args = vec!["--db", &db_str, "delta"];
        args.extend_from_slice(paths);
        let out = self.run_acdd_bin(&args);
        super::assertions::assert_command_succeeded(&out);
    }

    /// Executes a read-only SQL query via `acdd --format json query sql <sql>`.
    pub fn sql_json(&self, db_path: Option<&Path>, query: &str) -> Value {
        let db = db_path.map(Path::to_path_buf).unwrap_or_else(|| self.db());
        let db_str = db.to_string_lossy().into_owned();
        let out = self.run_acdd_bin(&["--db", &db_str, "--format", "json", "query", "sql", query]);
        super::assertions::assert_command_succeeded(&out);
        let parsed: Value =
            serde_json::from_slice(&out.stdout).expect("acdd query sql should emit valid JSON");
        parsed.get("data").cloned().unwrap_or(parsed)
    }
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.root));
    }
}
