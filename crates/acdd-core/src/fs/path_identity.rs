use super::path_primitives::normalize_path;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Canonical filesystem path normalized for OS-level root aliases (macOS `/var`, `/tmp`, `/etc`
/// -> `/private/...`). Constructed exclusively through `acdd_core::fs::path_identity`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CanonicalPath(PathBuf);

impl CanonicalPath {
    /// Canonicalize an existing path via the filesystem and normalize macOS system-root aliases.
    /// Follows and resolves all symlinks; never ignores symlink escapes.
    pub fn new(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::new_inner(path.as_ref())
    }

    fn new_inner(path: &Path) -> io::Result<Self> {
        let canonical = fs::canonicalize(path)?;
        Ok(Self(normalize_macos_system_prefix(canonical)))
    }

    /// Borrow the underlying [`Path`].
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// Consume this wrapper and return the owned [`PathBuf`].
    pub fn into_path_buf(self) -> PathBuf {
        self.0
    }
}

impl AsRef<Path> for CanonicalPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl std::ops::Deref for CanonicalPath {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl std::fmt::Display for CanonicalPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.display().fmt(f)
    }
}

/// Canonicalize an existing path via [`CanonicalPath::new`] and return the owned [`PathBuf`].
pub fn canonicalize_path(path: &Path) -> io::Result<PathBuf> {
    CanonicalPath::new(path).map(CanonicalPath::into_path_buf)
}

fn normalize_macos_system_prefix(path: PathBuf) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(raw) = path.to_str() {
            for prefix in ["/var", "/tmp", "/etc"] {
                if raw == prefix {
                    return PathBuf::from(format!("/private{prefix}"));
                }
                if let Some(rest) = raw.strip_prefix(&format!("{prefix}/")) {
                    return PathBuf::from(format!("/private{prefix}/{rest}"));
                }
            }
        }
    }
    path
}

/// Returns `true` when `path` is a macOS OS-level root symlink (`/var`, `/tmp`, `/etc`
/// aliasing `/private/...`) that system temp and workspace paths traverse legitimately.
pub fn is_system_root_symlink(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        matches!(path.to_str(), Some("/var" | "/tmp" | "/etc"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

/// Resolve a path by canonicalizing its deepest existing ancestor and appending
/// the remaining normalized components.
pub fn resolve_path_with_existing_prefix(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_owned())
    };
    let normalized = normalize_path(&absolute);
    canonicalize_with_missing_tail(&normalized).unwrap_or(normalized)
}

/// Normalize macOS `/var` -> `/private/var` (and `/tmp` -> `/private/tmp`, `/etc` -> `/private/etc`) alias prefixes.
pub fn canonicalize_macos_var(path: &Path) -> PathBuf {
    normalize_macos_system_prefix(resolve_path_with_existing_prefix(path))
}

/// Canonicalize the deepest resolvable ancestor and retain the unresolved tail.
/// Returns `None` when no ancestor can be resolved.
pub fn canonicalize_with_missing_tail(path: &Path) -> Option<PathBuf> {
    if let Ok(canonical) = fs::canonicalize(path) {
        return Some(canonical);
    }
    let mut tail = Vec::new();
    let mut cursor = path;
    while let (Some(parent), Some(name)) = (cursor.parent(), cursor.file_name()) {
        tail.push(name.to_os_string());
        cursor = parent;
        if let Ok(mut resolved) = fs::canonicalize(cursor) {
            for part in tail.into_iter().rev() {
                resolved.push(part);
            }
            return Some(resolved);
        }
    }
    None
}

#[cfg(unix)]
fn flip_first_ascii_alpha(name: &str) -> Option<String> {
    let mut out = String::with_capacity(name.len());
    let mut flipped = false;
    for ch in name.chars() {
        if !flipped && ch.is_ascii_alphabetic() {
            out.push(if ch.is_ascii_lowercase() {
                ch.to_ascii_uppercase()
            } else {
                ch.to_ascii_lowercase()
            });
            flipped = true;
        } else {
            out.push(ch);
        }
    }
    flipped.then_some(out)
}

#[cfg(unix)]
fn same_inode_under_case_flip(
    entry_path: &Path,
    entry_meta: &fs::Metadata,
    target_dev: u64,
) -> Option<bool> {
    use std::os::unix::fs::MetadataExt;
    let parent = entry_path.parent()?;
    let name = entry_path.file_name()?.to_str()?;
    let flipped = flip_first_ascii_alpha(name)?;
    let alt = parent.join(flipped);
    match fs::symlink_metadata(&alt) {
        Ok(alt_meta) => Some(alt_meta.dev() == target_dev && alt_meta.ino() == entry_meta.ino()),
        Err(_) => Some(false),
    }
}

/// Returns `true` when the volume backing `path` (or its deepest existing ancestor)
/// resolves ASCII case variants to the same directory entry without writing to disk.
pub fn is_case_insensitive_volume(path: &Path) -> bool {
    #[cfg(windows)]
    {
        let _ = path;
        true
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Some(existing) = path.ancestors().find(|p| fs::symlink_metadata(p).is_ok()) else {
            return false;
        };
        let Ok(base_meta) = fs::symlink_metadata(existing) else {
            return false;
        };
        let target_dev = base_meta.dev();

        for ancestor in existing.ancestors() {
            let Ok(meta) = fs::symlink_metadata(ancestor) else {
                break;
            };
            if meta.dev() != target_dev {
                break;
            }
            if let Some(matched) = same_inode_under_case_flip(ancestor, &meta, target_dev) {
                return matched;
            }
        }
        if existing.is_dir() {
            if let Ok(entries) = fs::read_dir(existing) {
                for entry in entries.flatten().take(16) {
                    let Ok(meta) = entry.metadata() else {
                        continue;
                    };
                    if meta.dev() != target_dev {
                        continue;
                    }
                    if let Some(matched) =
                        same_inode_under_case_flip(&entry.path(), &meta, target_dev)
                    {
                        return matched;
                    }
                }
            }
        }
        false
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        false
    }
}

/// Compares two paths by filesystem identity when existing, and by canonicalized
/// existing-ancestor resolution (respecting case-insensitive volumes) when absent.
pub fn same_filesystem_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    #[cfg(unix)]
    if let (Ok(left_meta), Ok(right_meta)) =
        (fs::symlink_metadata(left), fs::symlink_metadata(right))
    {
        use std::os::unix::fs::MetadataExt;
        if left_meta.dev() == right_meta.dev() && left_meta.ino() == right_meta.ino() {
            return true;
        }
    }
    let resolved_left = resolve_path_with_existing_prefix(left);
    let resolved_right = resolve_path_with_existing_prefix(right);
    if resolved_left == resolved_right {
        return true;
    }
    if is_case_insensitive_volume(&resolved_left) || is_case_insensitive_volume(&resolved_right) {
        let mut left_parts = resolved_left.components();
        let mut right_parts = resolved_right.components();
        loop {
            match (left_parts.next(), right_parts.next()) {
                (None, None) => return true,
                (Some(l), Some(r)) if l == r => continue,
                (Some(std::path::Component::Normal(l)), Some(std::path::Component::Normal(r))) => {
                    let (Some(ls), Some(rs)) = (l.to_str(), r.to_str()) else {
                        return false;
                    };
                    if ls.to_lowercase() != rs.to_lowercase() {
                        return false;
                    }
                }
                _ => return false,
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::temp::ScopedTempDir;

    #[test]
    fn test_is_system_root_symlink_only_exempts_macos_os_roots() {
        assert!(!is_system_root_symlink(Path::new("/")));
        assert!(!is_system_root_symlink(Path::new("/var/folders")));
        assert!(!is_system_root_symlink(Path::new("/tmp/evil-link")));
        assert_eq!(
            is_system_root_symlink(Path::new("/var")),
            cfg!(target_os = "macos")
        );
        assert_eq!(
            is_system_root_symlink(Path::new("/tmp")),
            cfg!(target_os = "macos")
        );
    }

    #[test]
    fn canonical_path_matrix_covers_existing_missing_tail_and_symlink_escape() {
        let dir = ScopedTempDir::create("acdd-path-id").expect("create temp dir");
        let root = CanonicalPath::new(dir.path()).expect("canonical root");
        let outside = ScopedTempDir::create("acdd-path-id-out").expect("create outside dir");
        let outside_canon = CanonicalPath::new(outside.path()).expect("canonical outside");

        assert_eq!(canonicalize_path(dir.path()).unwrap(), root.as_path());
        assert_eq!(root.as_path(), root.clone().into_path_buf().as_path());
        assert_eq!(format!("{root}"), root.display().to_string());

        let missing = dir.path().join("a").join("b").join("c.rs");
        let expected_missing = root.join("a").join("b").join("c.rs");
        assert_eq!(
            canonicalize_with_missing_tail(&missing).unwrap(),
            expected_missing
        );
        assert_eq!(
            resolve_path_with_existing_prefix(&missing),
            expected_missing
        );
        assert!(CanonicalPath::new(&missing).is_err());

        #[cfg(unix)]
        {
            let link = dir.path().join("escape");
            std::os::unix::fs::symlink(outside.path(), &link).expect("create symlink");
            let resolved_link = CanonicalPath::new(&link).expect("resolve symlink");
            assert_eq!(resolved_link.as_path(), outside_canon.as_path());
            assert!(!resolved_link.starts_with(root.as_path()));
        }
        let _ = outside_canon;
    }

    #[test]
    fn normalize_macos_system_prefix_table() {
        let cases = [
            ("/var", "/private/var"),
            ("/var/folders/x", "/private/var/folders/x"),
            ("/tmp", "/private/tmp"),
            ("/tmp/ws", "/private/tmp/ws"),
            ("/etc", "/private/etc"),
            ("/etc/hosts", "/private/etc/hosts"),
            ("/private/var/x", "/private/var/x"),
            ("/varx/foo", "/varx/foo"),
            ("/home/user", "/home/user"),
        ];
        for (input, macos_expected) in cases {
            let actual = normalize_macos_system_prefix(PathBuf::from(input));
            let expected = if cfg!(target_os = "macos") {
                macos_expected
            } else {
                input
            };
            assert_eq!(actual, PathBuf::from(expected), "input={input}");
        }
    }
}
