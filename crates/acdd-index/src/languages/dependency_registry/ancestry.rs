//! Directory-ancestor lookup shared by manifest-scope and workspace-declaration resolution.

use crate::languages::types::workspace_path;

/// Walks from `path`'s directory up to its workspace root and returns the first directory `find` accepts.
pub(crate) fn nearest_ancestor_directory<T>(
    path: &str,
    mut find: impl FnMut(&str) -> Option<T>,
) -> Option<T> {
    let workspace = workspace_path(path).0;
    let mut directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
    loop {
        if let Some(found) = find(directory) {
            return Some(found);
        }
        if directory.is_empty() || (!workspace.is_empty() && directory == workspace) {
            return None;
        }
        directory = directory.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
}
