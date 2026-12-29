//! Host-verified `TreeOid` snapshot, control-plane-complete diff collection, and confined
//! ephemeral scratch directory cleanup for `acdd-gw`.

use acdd_core::contracts::guard::{
    scan_guard_diff, GuardDiffChangeKind, GuardDiffEntry, GuardDiffInput, GuardDiffReport,
    TaintClass,
};
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_dirs::ensure_confined_dir_all;
use acdd_core::fs::path_identity::canonicalize_path;
use acdd_core::fs::ConfinedDir;
use acdd_core::git::{git_common_dir, git_head_oid, run_git_raw};
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_SCRATCH_CLEANUP_DEPTH: usize = 16;
const CONTROL_PLANE_FILES: &[&str] = &[".acdd/hooks.yaml", ".acdd/hooks.yml"];

static SCRATCH_NONCE: AtomicU64 = AtomicU64::new(0);

/// Confined RAII scratch directory created under `<worktree>/.acdd/tmp/gw-scratch-<pid>-<nonce>/`.
#[derive(Debug)]
pub(crate) struct EphemeralScratchDir {
    path: PathBuf,
}

impl EphemeralScratchDir {
    /// Allocate a confined scratch directory inside `worktree_root/.acdd/tmp/`.
    pub(crate) fn create(worktree_root: &Path) -> Result<Self, AcddError> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0u128, |d| d.as_nanos());
        let seq = SCRATCH_NONCE.fetch_add(1, Ordering::Relaxed);
        let name = format!("gw-scratch-{}-{nanos:x}-{seq}", std::process::id());
        let rel = Path::new(".acdd/tmp").join(name);
        let path = ensure_confined_dir_all(worktree_root, &rel).map_err(|e| {
            AcddError::new(
                ErrorCode::GuardIsolationUnavailable,
                format!("failed to create confined scratch dir: {e}"),
            )
        })?;
        Ok(Self { path })
    }

    /// Return the absolute path to this confined scratch directory.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for EphemeralScratchDir {
    fn drop(&mut self) {
        if let Err(err) = remove_confined_tree(&self.path, MAX_SCRATCH_CLEANUP_DEPTH) {
            eprintln!(
                "warning: failed to clean scratch dir '{}': {err}",
                self.path.display()
            );
        }
    }
}

/// Depth-bounded recursive removal that never follows symlinks.
fn remove_confined_tree(path: &Path, remaining_depth: usize) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return fs::remove_file(path);
    }
    if remaining_depth == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "scratch cleanup exceeded maximum depth",
        ));
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            remove_confined_tree(&entry.path(), remaining_depth - 1)?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    fs::remove_dir(path)
}

/// Output of host-verified working-tree snapshot and guard diff scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorktreeGuardSnapshot {
    pub(crate) tree_oid: TreeOid,
    pub(crate) input: GuardDiffInput,
    pub(crate) report: GuardDiffReport,
}

/// Return `true` when `rel_path` is a control-plane file explicitly included even though
/// [`WorkspacePathPolicy::is_candidate_included`] excludes `.acdd/hooks.yaml` and `.git/**`.
fn is_control_plane_override_path(rel_path: &str) -> bool {
    let Some(norm) = normalize_rel_path(rel_path) else {
        return false;
    };
    let lower = norm.to_ascii_lowercase();
    if CONTROL_PLANE_FILES.contains(&lower.as_str()) {
        return true;
    }
    lower
        .strip_prefix(".git/hooks/")
        .is_some_and(|name| !name.is_empty() && !name.ends_with(".sample"))
}

/// Include both candidate paths and control-plane overrides so no hazard is silently dropped.
pub(crate) fn should_include_guard_diff_path(policy: &WorkspacePathPolicy, rel_path: &str) -> bool {
    policy.is_candidate_included(rel_path) || is_control_plane_override_path(rel_path)
}

/// Quote an alternate Git objects directory path according to `git(1)` separator rules.
fn quote_alt_objects_env(objects_dir: &Path) -> String {
    let raw = objects_dir.to_string_lossy();
    let sep = if cfg!(windows) { ';' } else { ':' };
    if raw.contains([sep, '"']) {
        format!("\"{}\"", raw.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        raw.into_owned()
    }
}

fn decode_utf8_path(raw: &[u8], context: &str) -> Result<String, AcddError> {
    std::str::from_utf8(raw).map(str::to_owned).map_err(|_| {
        AcddError::new(
            ErrorCode::GuardIsolationUnavailable,
            format!("non-UTF-8 path in {context}"),
        )
    })
}

fn control_plane_err(path: &str, err: impl std::fmt::Display) -> AcddError {
    AcddError::new(
        ErrorCode::GuardIsolationUnavailable,
        format!("control-plane check failed for '{path}': {err}"),
    )
}

/// Parse NUL-delimited `git diff --name-status -z` output into `(rel_path, change_kind)` pairs.
fn parse_name_status_z(bytes: &[u8]) -> Result<Vec<(String, GuardDiffChangeKind)>, AcddError> {
    let mut parts = bytes.split(|b| *b == 0).filter(|s| !s.is_empty());
    let mut out = Vec::new();
    while let Some(status_bytes) = parts.next() {
        let code = status_bytes.first().copied().unwrap_or(b'M');
        let (kind, skip_old) = match code {
            b'R' | b'C' => (GuardDiffChangeKind::Renamed, true),
            b'A' => (GuardDiffChangeKind::Added, false),
            b'D' => (GuardDiffChangeKind::Deleted, false),
            _ => (GuardDiffChangeKind::Modified, false),
        };
        if skip_old {
            let _old = parts.next();
        }
        if let Some(path) = parts.next() {
            out.push((decode_utf8_path(path, "git diff")?, kind));
        }
    }
    Ok(out)
}

fn git_err(context: &str, err: impl std::fmt::Display) -> AcddError {
    AcddError::new(ErrorCode::ExternalGitDrift, format!("{context}: {err}"))
}

fn run_git_checked(
    worktree: &Path,
    index_file: Option<&Path>,
    extra_env: &[(&str, &str)],
    args: &[&str],
    stdin_bytes: Option<&[u8]>,
) -> Result<std::process::Output, AcddError> {
    let mut full_args = Vec::with_capacity(args.len() + 2);
    full_args.extend_from_slice(&["-c", "core.fsmonitor=false"]);
    full_args.extend_from_slice(args);
    let out = run_git_raw(worktree, &full_args, index_file, extra_env, stdin_bytes)
        .map_err(|e| git_err("git command failed", e))?;
    if !out.status.success() {
        return Err(git_err(
            &format!("git {} failed", args.join(" ")),
            String::from_utf8_lossy(&out.stderr).trim(),
        ));
    }
    Ok(out)
}

fn collect_changed_paths(
    root: &Path,
    index_file: &Path,
    extra_env: &[(&str, &str)],
    has_head: bool,
    policy: &WorkspacePathPolicy,
) -> Result<(BTreeMap<String, GuardDiffChangeKind>, BTreeSet<String>), AcddError> {
    let mut changes = BTreeMap::new();
    let mut head_paths = BTreeSet::new();
    if has_head {
        let diff_out = run_git_checked(
            root,
            Some(index_file),
            extra_env,
            &["diff", "--no-renames", "--name-status", "-z", "HEAD"],
            None,
        )?;
        for (rel, kind) in parse_name_status_z(&diff_out.stdout)? {
            if should_include_guard_diff_path(policy, &rel) {
                changes.insert(rel, kind);
            }
        }
        let cached = run_git_checked(
            root,
            Some(index_file),
            extra_env,
            &["ls-files", "--cached", "-z"],
            None,
        )?;
        for raw in cached.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
            head_paths.insert(decode_utf8_path(raw, "git ls-files --cached")?);
        }
    }
    for (use_isolated, args, default_kind, ctx) in [
        (
            true,
            &["ls-files", "--others", "--exclude-standard", "-z"][..],
            GuardDiffChangeKind::Added,
            "git ls-files --others",
        ),
        (
            false,
            &[
                "ls-files",
                "--cached",
                "--ignored",
                "--exclude-standard",
                "-z",
            ][..],
            GuardDiffChangeKind::Added,
            "git ls-files --cached --ignored",
        ),
    ] {
        let out = if use_isolated {
            run_git_checked(root, Some(index_file), extra_env, args, None)?
        } else {
            run_git_checked(root, None, &[], args, None)?
        };
        for raw in out.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
            let rel = decode_utf8_path(raw, ctx)?;
            if (use_isolated || !head_paths.contains(&rel))
                && should_include_guard_diff_path(policy, &rel)
            {
                changes.entry(rel).or_insert(default_kind);
            }
        }
    }
    Ok((changes, head_paths))
}

fn collect_control_plane_entries(
    root: &Path,
    head_paths: &BTreeSet<String>,
    map: &mut BTreeMap<String, GuardDiffChangeKind>,
) -> Result<(), AcddError> {
    for rel in CONTROL_PLANE_FILES {
        match fs::symlink_metadata(root.join(rel)) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(control_plane_err(rel, err)),
            Ok(m) if m.file_type().is_symlink() => {
                return Err(control_plane_err(rel, "symlink at control-plane path"));
            }
            Ok(m) if m.is_file() && !head_paths.contains(*rel) => {
                map.entry((*rel).to_owned())
                    .or_insert(GuardDiffChangeKind::Modified);
            }
            Ok(_) => {}
        }
    }
    // Only inspect .git/hooks when .git is a primary repo directory (avoid ENOTDIR on linked gitfiles).
    match fs::symlink_metadata(root.join(".git")) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(control_plane_err(".git", err)),
        Ok(m) if m.file_type().is_symlink() => {
            return Err(control_plane_err(".git", "symlink at control-plane path"));
        }
        Ok(m) if !m.is_dir() => return Ok(()),
        Ok(_) => {}
    }
    let entries = match fs::read_dir(root.join(".git/hooks")) {
        Ok(e) => e,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(control_plane_err(".git/hooks", err)),
    };
    for entry in entries {
        let entry = entry.map_err(|e| control_plane_err(".git/hooks", e))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| control_plane_err(".git/hooks", "non-UTF-8 hook filename"))?;
        let rel = format!(".git/hooks/{name}");
        if !is_control_plane_override_path(&rel) {
            continue;
        }
        let ft = entry.file_type().map_err(|e| control_plane_err(&rel, e))?;
        if ft.is_symlink() {
            return Err(control_plane_err(
                &rel,
                "symlink at control-plane hook path",
            ));
        }
        if ft.is_file() {
            map.entry(rel).or_insert(GuardDiffChangeKind::Added);
        }
    }
    Ok(())
}

fn write_isolated_tree(
    root: &Path,
    index_file: &Path,
    extra_env: &[(&str, &str)],
    changes: &BTreeMap<String, GuardDiffChangeKind>,
    policy: &WorkspacePathPolicy,
) -> Result<TreeOid, AcddError> {
    let mut stdin_bytes = Vec::new();
    for path in changes.keys().filter(|p| policy.is_candidate_included(p)) {
        stdin_bytes.extend_from_slice(path.as_bytes());
        stdin_bytes.push(0);
    }
    if !stdin_bytes.is_empty() {
        run_git_checked(
            root,
            Some(index_file),
            extra_env,
            &["update-index", "--add", "--remove", "-z", "--stdin"],
            Some(&stdin_bytes),
        )?;
    }
    let tree_out = run_git_checked(root, Some(index_file), extra_env, &["write-tree"], None)?;
    TreeOid::new(String::from_utf8_lossy(&tree_out.stdout).trim()).map_err(AcddError::from)
}

fn load_guard_diff_entries(
    confined: &ConfinedDir,
    changes: BTreeMap<String, GuardDiffChangeKind>,
    taint: TaintClass,
) -> Result<GuardDiffInput, AcddError> {
    let mut input = GuardDiffInput {
        taint,
        ..GuardDiffInput::default()
    };
    let read_limit = (input.max_entry_bytes as u64).saturating_add(1);
    for (rel, change) in changes {
        let bytes = if change == GuardDiffChangeKind::Deleted {
            Vec::new()
        } else {
            let file = confined.open_ro(&rel).map_err(|err| {
                AcddError::new(
                    ErrorCode::GuardIsolationUnavailable,
                    format!("confined read rejected for '{rel}': {err}"),
                )
            })?;
            let mut buf = Vec::new();
            file.take(read_limit).read_to_end(&mut buf).map_err(|e| {
                AcddError::new(
                    ErrorCode::GuardIsolationUnavailable,
                    format!("failed to read '{rel}': {e}"),
                )
            })?;
            buf
        };
        input.entries.push(GuardDiffEntry {
            path: rel,
            change,
            bytes,
        });
    }
    Ok(input)
}

/// Capture a host-verified working-tree `TreeOid` using an isolated temporary index and object
/// directory (never mutating host `.git/index` or `.git/objects`), collect both candidate and
/// control-plane diffs, and run [`scan_guard_diff`].
pub(crate) fn capture_working_tree_and_diff(
    worktree: &Path,
    taint: TaintClass,
) -> Result<WorktreeGuardSnapshot, AcddError> {
    let root =
        canonicalize_path(worktree).map_err(|e| git_err("failed to resolve worktree root", e))?;
    let confined =
        ConfinedDir::open(&root).map_err(|e| git_err("failed to open confined worktree", e))?;
    let scratch = EphemeralScratchDir::create(&root)?;
    let has_head = git_head_oid(&root)
        .map_err(|e| git_err("git head lookup", e))?
        .is_some();
    let policy = WorkspacePathPolicy::default();
    let obj_dir = ensure_confined_dir_all(scratch.path(), Path::new("objects"))
        .map_err(|e| git_err("failed to create isolated objects dir", e))?;
    let common_dir = git_common_dir(&root).map_err(|e| git_err("git-common-dir", e))?;
    let alt_objects = quote_alt_objects_env(&common_dir.join("objects"));
    let obj_dir_str = obj_dir.to_string_lossy().into_owned();
    let extra_env = [
        ("GIT_OBJECT_DIRECTORY", obj_dir_str.as_str()),
        ("GIT_ALTERNATE_OBJECT_DIRECTORIES", alt_objects.as_str()),
    ];
    let index_file = scratch.path().join("index");
    let read_tree_arg = if has_head { "HEAD" } else { "--empty" };
    run_git_checked(
        &root,
        Some(&index_file),
        &extra_env,
        &["read-tree", read_tree_arg],
        None,
    )?;
    let (mut changes, head_paths) =
        collect_changed_paths(&root, &index_file, &extra_env, has_head, &policy)?;
    let tree_oid = write_isolated_tree(&root, &index_file, &extra_env, &changes, &policy)?;
    collect_control_plane_entries(&root, &head_paths, &mut changes)?;
    let input = load_guard_diff_entries(&confined, changes, taint)?;
    let report = scan_guard_diff(&input);
    Ok(WorktreeGuardSnapshot {
        tree_oid,
        input,
        report,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_diff_path_inclusion_matrix() {
        let policy = WorkspacePathPolicy::default();
        for (path, expected) in [
            ("src/main.rs", true),
            (".acdd/workflows/default.yaml", true),
            (".acdd/hooks.yaml", true),
            (".acdd/hooks.yml", true),
            (".git/hooks/pre-commit", true),
            (".git/hooks/pre-commit.sample", false),
            (".git/objects/ab/cdef", false),
            (".acdd/state.sqlite", false),
        ] {
            assert_eq!(
                should_include_guard_diff_path(&policy, path),
                expected,
                "path={path}"
            );
        }
    }

    #[test]
    fn parse_name_status_z_matrix() {
        let raw = b"A\0new.rs\0M\0mod.rs\0D\0del.rs\0R100\0old.rs\0ren.rs\0";
        assert_eq!(
            parse_name_status_z(raw).expect("valid utf-8"),
            vec![
                ("new.rs".to_owned(), GuardDiffChangeKind::Added),
                ("mod.rs".to_owned(), GuardDiffChangeKind::Modified),
                ("del.rs".to_owned(), GuardDiffChangeKind::Deleted),
                ("ren.rs".to_owned(), GuardDiffChangeKind::Renamed),
            ]
        );
        assert!(parse_name_status_z(b"A\0bad\xffpath\0").is_err());
    }

    #[test]
    fn alternate_object_dir_quoting_and_depth_guard() {
        assert_eq!(
            quote_alt_objects_env(Path::new("/repo/.git/objects")),
            "/repo/.git/objects"
        );
        assert_eq!(
            quote_alt_objects_env(Path::new("/repo:1/.git/objects")),
            "\"/repo:1/.git/objects\""
        );
        assert!(remove_confined_tree(Path::new("/nonexistent-acdd-gw-depth-check"), 0).is_ok());

        let tmp = EphemeralScratchDir::create(Path::new(env!("CARGO_MANIFEST_DIR")))
            .expect("scratch dir");
        let deep = tmp.path().join("a/b");
        fs::create_dir_all(&deep).expect("create nested dirs");
        fs::write(deep.join("f"), b"x").expect("write file");
        assert!(remove_confined_tree(&tmp.path().join("a"), 1).is_err());
        assert!(remove_confined_tree(&tmp.path().join("a"), 4).is_ok());
        assert!(!tmp.path().join("a").exists());

        // Read limit keeps +1 byte so oversized entries trigger InputBudgetExceeded.
        let cap = GuardDiffInput::default().max_entry_bytes;
        fs::write(tmp.path().join("big.txt"), vec![b'a'; cap + 1]).expect("write big file");
        let confined = ConfinedDir::open(tmp.path()).expect("open confined");
        let mut big = BTreeMap::new();
        big.insert("big.txt".to_owned(), GuardDiffChangeKind::Added);
        let input = load_guard_diff_entries(&confined, big, TaintClass::UntrustedWorkspace)
            .expect("load oversized entry");
        assert_eq!(input.entries[0].bytes.len(), cap + 1);
        assert!(scan_guard_diff(&input)
            .findings
            .iter()
            .any(|f| f.kind
                == acdd_core::contracts::guard::GuardDiffFindingKind::InputBudgetExceeded));

        // Confined open and control-plane checks reject symlinks instead of skipping them.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path().join("big.txt"), tmp.path().join("link.txt"))
                .expect("symlink");
            let mut link = BTreeMap::new();
            link.insert("link.txt".to_owned(), GuardDiffChangeKind::Added);
            assert!(
                load_guard_diff_entries(&confined, link, TaintClass::UntrustedWorkspace).is_err()
            );
            let hooks = tmp.path().join(".git/hooks");
            fs::create_dir_all(&hooks).expect("hooks dir");
            std::os::unix::fs::symlink(tmp.path().join("big.txt"), hooks.join("pre-commit"))
                .expect("hook symlink");
            assert!(collect_control_plane_entries(
                tmp.path(),
                &BTreeSet::new(),
                &mut BTreeMap::new()
            )
            .is_err());
            fs::remove_dir_all(tmp.path().join(".git")).expect("remove .git dir");
            std::os::unix::fs::symlink(tmp.path().join("big.txt"), tmp.path().join(".git"))
                .expect(".git symlink");
            assert!(collect_control_plane_entries(
                tmp.path(),
                &BTreeSet::new(),
                &mut BTreeMap::new()
            )
            .is_err());
        }
    }
}
