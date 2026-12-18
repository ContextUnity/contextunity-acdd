use super::path_primitives::normalize_path;
use std::{
    fs,
    path::{Path, PathBuf},
};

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
    let resolved = resolve_path_with_existing_prefix(path);
    #[cfg(target_os = "macos")]
    {
        if let Some(raw) = resolved.to_str() {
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
    resolved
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
}
