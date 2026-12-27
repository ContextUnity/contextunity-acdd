use super::path_primitives::path_error;
use std::path::{Path, PathBuf};

/// Resolve a workspace root to a canonical directory.
pub fn canonical_root(path: &Path) -> std::io::Result<PathBuf> {
    let root = super::CanonicalPath::new(path)?;
    if !root.is_dir() {
        return Err(path_error("workspace root must be a directory"));
    }
    Ok(root.into_path_buf())
}

/// Return whether a path consists only of normal relative components.
pub fn safe_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path.components().all(|part| {
            matches!(
                part,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
}

/// Return whether a path consists only of normal relative components (no `.`, `..`, root, or prefix).
pub fn is_normalized_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !path.is_absolute()
        && path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}

/// Return whether a path represents a documentation file.
pub fn is_doc_path(p: &str) -> bool {
    crate::file_roles::classify_path(p).is_doc()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_normalized_relative() {
        assert!(is_normalized_relative(Path::new("src/lib.rs")));
        assert!(is_normalized_relative(Path::new("tests/acdd/tasks.rs")));
        assert!(is_normalized_relative(Path::new("src/space # λ.rs")));
        assert!(!is_normalized_relative(Path::new("")));
        assert!(!is_normalized_relative(Path::new("/src/lib.rs")));
        assert!(!is_normalized_relative(Path::new("../src/lib.rs")));
        assert!(!is_normalized_relative(Path::new("./src/lib.rs")));
        assert!(!is_normalized_relative(Path::new("foo/../bar.rs")));
    }
}
