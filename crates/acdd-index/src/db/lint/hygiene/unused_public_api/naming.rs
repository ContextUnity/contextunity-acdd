use crate::languages::dependency_registry::DependencyRegistry;

pub(super) fn evidence_tail(evidence: &str) -> &str {
    evidence.rsplit("::").next().unwrap_or(evidence)
}

pub(super) fn pkg_scope_for_path(path: &str, dep_registry: Option<&DependencyRegistry>) -> String {
    if let Some((scope, _)) = dep_registry.and_then(|reg| reg.rust_package_for_path(path)) {
        return scope.to_owned();
    }
    path.split_once("/src/")
        .map_or_else(String::new, |(prefix, _)| prefix.to_owned())
}
