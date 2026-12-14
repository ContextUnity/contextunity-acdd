use crate::ast::extract_typed_with_role;
use crate::db::commitments::{self, read_metadata_optional, MetadataKey};
use crate::languages;
use crate::models::Facts;
use crate::scanner::PathPatterns;
use crate::typed_facts::TypedFacts;
use acdd_core::{
    config,
    fs::is_case_insensitive_volume,
    path_policy::{normalize_rel_path, WorkspacePathPolicy},
};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    io::Read,
    path::{Path, PathBuf},
};

/// Compiled canonical matcher for adapter `sensitive` glob patterns (`INV-SINGLE-OWNER`).
pub struct SensitivePathMatcher {
    matcher: PathPatterns,
}

impl SensitivePathMatcher {
    /// Compiles `patterns` using the requested volume case-sensitivity semantics.
    pub fn new(patterns: &[String], case_insensitive: bool) -> Result<Self> {
        Ok(Self {
            matcher: PathPatterns::gitignore(patterns, case_insensitive)?,
        })
    }

    /// Returns `true` when `path` or any parent directory matches the sensitive policy.
    pub fn is_sensitive(&self, path: &str) -> bool {
        self.matcher.matches_path_or_parents(path)
    }
}

/// Built-in reader denials (VCS internals, dotenv secrets, engine SQLite state, debug command logs).
/// Compiled as a separate matcher that is consulted before user `sensitive` patterns, so configured
/// `!` negations can add exceptions among user rules but never re-allow a built-in denial.
const BUILTIN_SENSITIVE_PATTERNS: [&str; 4] = [
    ".git",
    ".env*",
    ".acdd/*.sqlite*",
    ".acdd/command-log-debug--*",
];

/// Validates that `path` is not blocked by built-in denials or `adapter.sensitive` under `case_insensitive` matching.
///
/// `path` must be a relative plain path (`.` components, repeated and trailing separators are
/// dropped by the native path parser; filename bytes such as whitespace are preserved exactly).
/// Rooted, prefixed, or `..` spellings are refused with an ordinary path diagnostic.
pub fn check_sensitive_path_with_case(
    adapter: &config::Adapter,
    path: &str,
    case_insensitive: bool,
) -> Result<()> {
    let plain = Path::new(path);
    ensure!(
        acdd_core::fs::safe_relative(plain),
        "path must be a relative plain path"
    );
    let rel = plain
        .iter()
        .filter_map(std::ffi::OsStr::to_str)
        .filter(|segment| *segment != ".")
        .collect::<Vec<_>>()
        .join("/");
    let builtin = BUILTIN_SENSITIVE_PATTERNS.map(String::from);
    for patterns in [&builtin[..], &adapter.sensitive[..]] {
        ensure!(
            !SensitivePathMatcher::new(patterns, case_insensitive)?.is_sensitive(&rel),
            "SENSITIVE_FILE: blocked by sensitive policy"
        );
    }
    Ok(())
}

/// Combined canonical sensitive-path and [`WorkspacePathPolicy`] exposure filter for Git diagnostics.
pub struct PathExposureFilter {
    sensitive: SensitivePathMatcher,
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
        let sensitive = SensitivePathMatcher::new(&adapter.sensitive, case_insensitive)?;
        let policy = policy.cloned().unwrap_or_default();
        let bytes = serde_json::to_vec(&json!({
            "case_insensitive": case_insensitive,
            "sensitive": &adapter.sensitive,
            "policy": &policy,
        }))?;
        Ok(Self {
            sensitive,
            policy,
            fingerprint: commitments::hash(&bytes),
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
        self.policy.is_candidate_included(&normalized) && !self.sensitive.is_sensitive(&normalized)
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
    let file = acdd_core::fs::open_confined(parent, Path::new(name), &mut opts)
        .context(unavailable_context)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        bail!("source must be a regular file");
    }
    if metadata.len() > max_bytes {
        bail!("{limit_message}");
    }
    let mut bytes = Vec::with_capacity((metadata.len() as usize).min(64 * 1024));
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

    fn linked_workspaces(&mut self, conn: &Connection) -> Result<&[(String, PathBuf)]> {
        if !self.linked_loaded {
            let linked_json = read_metadata_optional(conn, MetadataKey::AdapterLinkedWorkspaces)?;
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

    pub(crate) fn read(&mut self, conn: &Connection, root: &Path, path: &str) -> Result<String> {
        let digest: String =
            conn.query_row("SELECT digest FROM files WHERE path=?1", [path], |r| {
                r.get(0)
            })?;
        self.read_with_digest(conn, root, path, &digest)
    }

    /// Reads the confined source of `path` and verifies it against `expected_digest`, the digest the caller
    /// preloaded from the indexed file inventory.
    pub(crate) fn read_with_digest(
        &mut self,
        conn: &Connection,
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
            let adapter = config::load_adapter(&source_root, None)?;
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
        if commitments::hash(&bytes) != expected_digest {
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
    /// Creates an empty overlay reading from `root` under `adapter` policy.
    pub fn new(root: &Path, adapter: &config::Adapter) -> Self {
        Self {
            root: root.to_path_buf(),
            adapter: adapter.clone(),
            case_insensitive: is_case_insensitive_volume(root),
            roles: crate::pipeline::effective_file_role_classifier(root, adapter),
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
            digest: commitments::hash(&bytes),
            source: String::from_utf8(bytes).context("source is not UTF-8")?,
        })
    }

    /// Reads, digests, and parses `rel` once; returns `None` for unsupported languages, unreadable
    /// sources, or extraction failures.
    pub fn load(&mut self, rel: &str) -> Option<&Facts> {
        if !self.facts.contains_key(rel) {
            let (digest, typed) = self.read_typed(rel).ok()?;
            self.digests.insert(rel.to_owned(), digest);
            self.facts.insert(rel.to_owned(), typed.into_public());
        }
        self.facts.get(rel)
    }

    /// Extracts typed facts for `source` at `rel` under the workspace-effective file role (configured roles and
    /// framework test paths), for live sources and their Git baselines alike.
    pub fn extract_typed(&self, rel: &str, lang: &str, source: &str) -> Result<TypedFacts> {
        extract_typed_with_role(rel, lang, source, self.roles.classify(rel))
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
