//! Directory-ancestor lookup shared by manifest-scope and workspace-declaration resolution.

use crate::languages::types::workspace_path;

/// Walks from `path`'s directory up to its workspace root and returns the first directory `find` accepts.
pub(crate) fn nearest_ancestor_directory<T>(
    path: &str,
    mut find: impl FnMut(&str) -> Option<T>,
) -> Option<T> {
    let mut found = None;
    visit_ancestor_directories(path, |directory| {
        found = find(directory);
        found.is_none()
    });
    found
}

/// Visits every directory from `path`'s parent up to its workspace root while `visit` returns `true`.
pub(crate) fn visit_ancestor_directories(path: &str, mut visit: impl FnMut(&str) -> bool) {
    let workspace = workspace_path(path).0;
    let mut directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
    loop {
        if !visit(directory) {
            return;
        }
        if directory.is_empty() || (!workspace.is_empty() && directory == workspace) {
            return;
        }
        directory = directory.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
}

/// Whether the file or directory `path` is `dir` or lies below it (`""` contains every path).
pub(super) fn is_directory_ancestor(dir: &str, path: &str) -> bool {
    dir.is_empty()
        || path == dir
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}
