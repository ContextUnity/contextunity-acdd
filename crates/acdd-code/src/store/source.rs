use crate::languages;
use crate::models::Facts;
use crate::semantic::typed_facts::TypedFacts;
use crate::store::commitments::MetadataKey;
pub use acdd_core::fs::walk::check_sensitive_path_with_case;
use acdd_core::{
    config,
    fs::{path_identity::is_case_insensitive_volume, walk::PathPatterns},
    path_policy::{normalize_rel_path, WorkspacePathPolicy},
};
use anyhow::{bail, Context, Result};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    io::Read,
    path::{Path, PathBuf},
};

/// Combined canonical sensitive-path and [`WorkspacePathPolicy`] exposure filter for Git diagnostics.
pub struct PathExposureFilter {
    sensitive: PathPatterns,
    policy: WorkspacePathPolicy,
    fingerprint: String,
}

impl PathExposureFilter {
    /// Builds an exposure filter and deterministic policy fingerprint for `root`.
    pub fn new(
        root: &Path,
        adapter: &config::Adapter,
        policy: Option<&WorkspacePathPolicy>,
    ) -> Result<Self> {
        let case_insensitive = is_case_insensitive_volume(root);
        let sensitive = PathPatterns::gitignore(&adapter.sensitive, case_insensitive)?;
        let policy = policy.cloned().unwrap_or_default();
        let bytes = serde_json::to_vec(&json!({
            "case_insensitive": case_insensitive,
            "sensitive": &adapter.sensitive,
            "policy": &policy,
        }))?;
        Ok(Self {
            sensitive,
            policy,
            fingerprint: crate::store::commitments::hash(&bytes),
        })
    }

    /// Returns the deterministic SHA-256 fingerprint of the active sensitive + path policy.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Returns `true` when `rel_path` is a safe relative path admitted by diagnostic exposure rules.
    ///
    /// Rejects all internal `.acdd` paths (including profile/framework whitelists), policy-excluded
    /// paths, SQLite DB/sidecars, and adapter `sensitive` matches.
    pub fn is_allowed(&self, rel_path: &str) -> bool {
        let Some(normalized) = normalize_rel_path(rel_path) else {
            return false;
        };
        let lower = normalized.to_ascii_lowercase();
        if lower == ".acdd" || lower.starts_with(".acdd/") {
            return false;
        }
        self.policy.is_candidate_included(&normalized)
            && !self.sensitive.matches_path_or_parents(&normalized)
    }

    /// Returns all indexed `path_dictionary.path_id` entries excluded by this filter.
    pub(crate) fn disallowed_path_ids(&self, conn: &Connection) -> Result<Vec<i64>> {
        let mut stmt = conn.prepare("SELECT path_id, path FROM path_dictionary")?;
        let mut rows = stmt.query([])?;
        let mut excluded = Vec::new();
        while let Some(row) = rows.next()? {
            let path_id: i64 = row.get(0)?;
            let path: String = row.get(1)?;
            if path != "." && !self.is_allowed(&path) {
                excluded.push(path_id);
            }
        }
        Ok(excluded)
    }
}

pub(crate) fn read_confined_source_bytes(
    root: &Path,
    adapter: &config::Adapter,
    path: &str,
    max_bytes: u64,
    unavailable_context: &'static str,
    limit_message: &'static str,
) -> Result<Vec<u8>> {
    let resolved = config::resolve_file_path(root, adapter, path)?;
    let parent = resolved
        .parent()
        .context("source file path requires a parent directory")?;
    let name = resolved
        .file_name()
        .context("source file path requires a file name")?;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    let file = acdd_core::fs::confined_io::open_confined(parent, Path::new(name), &mut opts)
        .context(unavailable_context)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        bail!("source must be a regular file");
    }
    if metadata.len() > max_bytes {
        bail!("{limit_message}");
    }
    let mut bytes = Vec::with_capacity(
        usize::try_from(metadata.len()).map_or(64 * 1024, |len| len.min(64 * 1024)),
    );
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        bail!("{limit_message}");
    }
    Ok(bytes)
}

pub(crate) struct VerifiedSourceCache {
    linked_loaded: bool,
    linked: Vec<(String, PathBuf)>,
    adapters: HashMap<PathBuf, config::Adapter>,
}

impl VerifiedSourceCache {
    pub(crate) fn new() -> Self {
        Self {
            linked_loaded: false,
            linked: Vec::new(),
            adapters: HashMap::new(),
        }
    }

    fn linked_workspaces(
        &mut self,
        conn: &dyn crate::store::lattice::LatticeView,
    ) -> Result<&[(String, PathBuf)]> {
        if !self.linked_loaded {
            let linked_json = conn.metadata_optional(MetadataKey::AdapterLinkedWorkspaces)?;
            let linked: Value = linked_json
                .map(|json| serde_json::from_str(&json))
                .transpose()?
                .unwrap_or_else(|| json!([]));
            if let Some(workspaces) = linked.as_array() {
                for workspace in workspaces {
                    if let (Some(name), Some(path)) = (
                        workspace.get("name").and_then(Value::as_str),
                        workspace.get("path").and_then(Value::as_str),
                    ) {
                        self.linked
                            .push((format!("[{name}]/"), PathBuf::from(path)));
                    }
                }
            }
            self.linked_loaded = true;
        }
        Ok(&self.linked)
    }

    pub(crate) fn read(
        &mut self,
        conn: &dyn crate::store::lattice::LatticeView,
        root: &Path,
        path: &str,
    ) -> Result<String> {
        let digest = conn
            .indexed_file_digest(path)?
            .with_context(|| format!("indexed file digest missing for '{path}'"))?;
        self.read_with_digest(conn, root, path, &digest)
    }

    /// Reads the confined source of `path` and verifies it against `expected_digest`, the digest the caller
    /// preloaded from the indexed file inventory.
    pub(crate) fn read_with_digest(
        &mut self,
        conn: &dyn crate::store::lattice::LatticeView,
        root: &Path,
        path: &str,
        expected_digest: &str,
    ) -> Result<String> {
        let linked_root = self
            .linked_workspaces(conn)?
            .iter()
            .find_map(|(prefix, linked_path)| {
                let relative = path.strip_prefix(prefix.as_str())?;
                Some((linked_path.clone(), relative.to_owned()))
            });
        let (source_root, source_path) = match linked_root {
            Some(pair) => pair,
            None => (root.to_path_buf(), path.to_owned()),
        };
        if !self.adapters.contains_key(&source_root) {
            let adapter = config::load_adapter_index_only(&source_root, None)?;
            self.adapters.insert(source_root.clone(), adapter);
        }
        let adapter = self
            .adapters
            .get(&source_root)
            .context("cached adapter missing")?;
        let bytes = read_confined_source_bytes(
            &source_root,
            adapter,
            &source_path,
            config::MAX_FILE_BYTES,
            "source file unavailable; rebuild index",
            "source exceeds file byte limit",
        )?;
        if crate::store::commitments::hash(&bytes) != expected_digest {
            bail!("source changed since indexing; update or rebuild index");
        }
        String::from_utf8(bytes).context("source is not UTF-8")
    }
}

pub(crate) fn verified_source(conn: &Connection, root: &Path, path: &str) -> Result<String> {
    VerifiedSourceCache::new().read(conn, root, path)
}

/// Confined, size-capped, digest-bound live worktree source read.
pub struct LiveSource {
    /// SHA-256 commitment digest of the exact bytes read.
    pub digest: String,
    /// UTF-8 source text.
    pub source: String,
}

/// Verified-source overlay of live (possibly unsaved or unindexed) worktree files: every read is
/// confined to `root`, honors sensitive-path policy and `MAX_FILE_BYTES`, and records the file digest
/// so callers can compare it against the indexed `files.digest`.
pub struct LiveSourceOverlay {
    root: PathBuf,
    adapter: config::Adapter,
    case_insensitive: bool,
    roles: acdd_core::file_roles::FileRoleClassifier,
    facts: BTreeMap<String, Facts>,
    digests: BTreeMap<String, String>,
}

impl LiveSourceOverlay {
    /// Creates an empty overlay with an explicit caller-provided [`FileRoleClassifier`].
    pub fn with_roles(
        root: &Path,
        adapter: &config::Adapter,
        roles: acdd_core::file_roles::FileRoleClassifier,
    ) -> Self {
        Self {
            root: root.to_path_buf(),
            adapter: adapter.clone(),
            case_insensitive: is_case_insensitive_volume(root),
            roles,
            facts: BTreeMap::new(),
            digests: BTreeMap::new(),
        }
    }

    /// Reads `rel` through the confined source reader; fails closed on escapes, sensitive paths,
    /// non-regular files, oversize files, and non-UTF-8 bytes.
    pub fn read(&self, rel: &str) -> Result<LiveSource> {
        check_sensitive_path_with_case(&self.adapter, rel, self.case_insensitive)?;
        let bytes = read_confined_source_bytes(
            &self.root,
            &self.adapter,
            rel,
            config::MAX_FILE_BYTES,
            "live source unavailable",
            "live source exceeds file byte limit",
        )?;
        Ok(LiveSource {
            digest: crate::store::commitments::hash(&bytes),
            source: String::from_utf8(bytes).context("source is not UTF-8")?,
        })
    }

    /// Reads, digests, and parses `rel` once; returns `None` for unsupported languages, unreadable
    /// sources, or extraction failures.
    pub fn load(&mut self, rel: &str) -> Option<&Facts> {
        if !self.facts.contains_key(rel) {
            let (digest, typed) = self.read_typed(rel).ok()?; // allow-discard: documented None for unreadable/unparseable source
            self.digests.insert(rel.to_owned(), digest);
            self.facts.insert(rel.to_owned(), typed.into_public());
        }
        self.facts.get(rel)
    }

    /// Extracts typed facts for `source` at `rel` under the workspace-effective file role (configured roles and
    /// framework test paths), for live sources and their Git baselines alike.
    pub fn extract_typed(&self, rel: &str, lang: &str, source: &str) -> Result<TypedFacts> {
        crate::ast::default_extractor().extract_typed_with_role(
            rel,
            lang,
            source,
            self.roles.classify(rel),
        )
    }

    /// Reads `rel` once and parses those exact bytes; returns the verified digest with the typed facts.
    pub fn read_typed(&self, rel: &str) -> Result<(String, TypedFacts)> {
        let lang = languages::for_path(Path::new(rel)).context("unsupported language")?;
        let live = self.read(rel)?;
        let typed = self.extract_typed(rel, lang.id(), &live.source)?;
        Ok((live.digest, typed))
    }

    /// Parsed live facts by workspace-relative path.
    pub fn facts(&self) -> &BTreeMap<String, Facts> {
        &self.facts
    }

    /// Live source digests by workspace-relative path.
    pub fn digests(&self) -> &BTreeMap<String, String> {
        &self.digests
    }

    /// Returns `true` when the live bytes of `rel` match the `indexed` digest recorded for it.
    pub fn matches_indexed_digest(&self, rel: &str, indexed: Option<&str>) -> bool {
        indexed.is_some_and(|expected| match self.digests.get(rel) {
            Some(live) => live == expected,
            None => self.read(rel).is_ok_and(|live| live.digest == expected),
        })
    }
}

/// Returns `true` when `abs` exists and is a symlink or directory (non-regular allow-file guard).
pub(crate) fn is_symlink_or_dir(abs: &Path) -> bool {
    matches!(std::fs::symlink_metadata(abs), Ok(m) if m.file_type().is_symlink() || m.is_dir())
}

/// Confined, read-only directory-listing and regular-file metadata port over a workspace root.
pub(crate) trait WorkspaceSourcePort {
    /// Lists entry file names inside workspace-relative directory `rel_dir`.
    fn read_dir_names(&self, rel_dir: &Path) -> std::io::Result<Vec<std::ffi::OsString>>;
    /// Returns the confined path when workspace-relative `rel_path` is a regular non-symlink file.
    fn confined_regular_file(&self, rel_path: &Path) -> Option<PathBuf>;
}

/// Default confined filesystem implementation of [`WorkspaceSourcePort`].
pub(crate) struct ConfinedWorkspaceSource<'a> {
    root: &'a Path,
}

impl<'a> ConfinedWorkspaceSource<'a> {
    pub(crate) fn new(root: &'a Path) -> Self {
        Self { root }
    }
}

impl WorkspaceSourcePort for ConfinedWorkspaceSource<'_> {
    fn read_dir_names(&self, rel_dir: &Path) -> std::io::Result<Vec<std::ffi::OsString>> {
        let dir = if rel_dir.as_os_str().is_empty() {
            self.root.to_path_buf()
        } else {
            acdd_core::fs::confined_io::checked_child(self.root, rel_dir)?
        };
        let mut names = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            names.push(entry?.file_name());
        }
        Ok(names)
    }

    fn confined_regular_file(&self, rel_path: &Path) -> Option<PathBuf> {
        // allow-discard: unconfined or missing candidate is treated as absent
        let checked = acdd_core::fs::confined_io::checked_child(self.root, rel_path).ok()?;
        std::fs::symlink_metadata(&checked)
            .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
            .then_some(checked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acdd_core::contracts::facts::FileRole;
    use acdd_core::file_roles::{FileRoleClassifier, FileRoleConfig, FileRolePatterns};

    #[test]
    fn with_roles_uses_injected_classifier_instead_of_adapter_defaults() {
        let adapter = config::Adapter::default();
        let injected = FileRoleClassifier::new(FileRoleConfig {
            patterns: FileRolePatterns {
                generated: vec!["src/special.rs".to_owned()],
                ..FileRolePatterns::default()
            },
            ..FileRoleConfig::from_adapter(&adapter)
        });
        let overlay = LiveSourceOverlay::with_roles(Path::new("."), &adapter, injected);
        assert_eq!(
            overlay.roles.classify("src/special.rs"),
            FileRole::Generated
        );
        assert_eq!(
            FileRoleClassifier::new(FileRoleConfig::from_adapter(&adapter))
                .classify("src/special.rs"),
            FileRole::Production
        );
    }

    #[test]
    fn confined_workspace_source_admits_regular_file_and_rejects_dir() {
        let port = ConfinedWorkspaceSource::new(Path::new(env!("CARGO_MANIFEST_DIR")));
        assert!(port
            .confined_regular_file(Path::new("Cargo.toml"))
            .is_some());
        assert!(port.confined_regular_file(Path::new("src")).is_none());
        assert!(port
            .confined_regular_file(Path::new("missing.txt"))
            .is_none());
        assert!(port
            .confined_regular_file(Path::new("../Cargo.toml"))
            .is_none());
        assert!(port
            .confined_regular_file(Path::new("/etc/hosts"))
            .is_none());
        #[cfg(unix)]
        {
            struct RemoveOnDrop(PathBuf);
            impl Drop for RemoveOnDrop {
                fn drop(&mut self) {
                    drop(std::fs::remove_dir_all(&self.0)); // allow-discard: best-effort test cleanup
                }
            }
            let base = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../.acdd/tmp")
                .join(format!("source-port-sym-{}", std::process::id()));
            std::fs::create_dir_all(&base).unwrap();
            let _guard = RemoveOnDrop(base.clone());
            std::fs::write(base.join("real.txt"), "ok").unwrap();
            std::os::unix::fs::symlink(base.join("real.txt"), base.join("link.txt")).unwrap();
            let sym_port = ConfinedWorkspaceSource::new(&base);
            assert!(sym_port
                .confined_regular_file(Path::new("real.txt"))
                .is_some());
            assert!(sym_port
                .confined_regular_file(Path::new("link.txt"))
                .is_none());
        }
        let names = port.read_dir_names(Path::new("")).unwrap();
        assert!(names.iter().any(|n| n == "Cargo.toml"));
    }
}
