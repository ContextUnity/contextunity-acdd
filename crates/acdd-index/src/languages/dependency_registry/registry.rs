use super::parser::ModulePrefix;
use super::parsers;
use crate::languages::context::{LanguageContext, RuleIRHandle};
use crate::languages::dependency_registry::ancestry::nearest_ancestor_directory;
use crate::languages::manifests::{
    ActivationCondition, ActivationMatch, FrameworkManifest, RuleIdentity,
};
use crate::languages::registries::{
    javascript_packages::JavascriptPackageRegistry, typescript_paths::TypeScriptPathsRegistry,
};
use crate::languages::types::{workspace_path, ImportPath, LanguageFamily};
use acdd_core::path_policy::normalize_rel_path;
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::Path,
    sync::Arc,
};

pub(crate) type ManifestSnapshots = BTreeMap<String, sha2::digest::Output<Sha256>>;

/// A manifest's UTF-8 contents at a canonical workspace-relative path.
#[derive(Clone, Copy, Debug)]
pub struct ManifestSource<'a> {
    /// A dependency filename or `.acdd/frameworks/<identity>.{toml,yaml,yml}`.
    pub path: &'a str,
    /// The manifest contents, bounded to 4 MiB.
    pub source: &'a str,
}

/// An explicit manifest inventory isolated to one workspace.
pub struct WorkspaceManifestSources<'a> {
    /// Empty for the primary workspace; otherwise an opaque linked-workspace name.
    pub name: &'a str,
    /// Each canonical path occurs once within this workspace.
    pub manifests: &'a [ManifestSource<'a>],
}

pub(crate) type LanguageContextKey = (String, Vec<(String, String)>);

#[derive(Clone, Debug)]
pub(crate) struct ManifestEntrypoint {
    pub origin: String,
    pub scope: String,
    pub name: String,
    pub target: String,
    pub python: bool,
}

impl ManifestEntrypoint {
    pub(crate) fn relative_path<'a>(&self, path: &'a str) -> Option<&'a str> {
        if self.scope.is_empty() {
            Some(path)
        } else {
            path.strip_prefix(&self.scope)
                .and_then(|rest| rest.strip_prefix('/'))
        }
    }
}

#[derive(Default)]
/// Workspace dependency manifests, module prefixes, and compiled framework rule contexts.
pub struct DependencyRegistry {
    pub(in crate::languages) packages: HashMap<LanguageFamily, HashSet<String>>,
    pub(crate) scoped_packages: HashMap<LanguageFamily, HashMap<String, HashSet<String>>>,
    pub(in crate::languages) scoped_origins:
        HashMap<LanguageFamily, HashMap<String, HashMap<String, String>>>,
    pub(in crate::languages) module_prefixes:
        HashMap<LanguageFamily, HashMap<String, Vec<ModulePrefix>>>,
    pub(in crate::languages) python_import_roots: HashMap<String, Vec<String>>,
    pub(crate) own_packages: HashMap<String, HashSet<String>>,
    /// The manifest named for each manifest scope per language family: the latest non-lockfile origin, and
    /// whether any manifest of the scope failed to parse.
    pub(in crate::languages) scope_manifests:
        HashMap<LanguageFamily, HashMap<String, (String, bool)>>,
    /// Declared package name of each manifest scope per language family.
    pub(in crate::languages) package_names: HashMap<LanguageFamily, HashMap<String, String>>,
    pub(crate) workspaces: HashSet<String>,
    pub(crate) named_provider_scopes:
        HashMap<crate::languages::manifests::projections::NamedProviderScope, String>,
    pub(in crate::languages) rust_libraries: HashMap<String, String>,
    pub(in crate::languages) rust_package_libraries: HashMap<String, String>,
    pub(crate) framework_manifests: HashMap<(String, String), FrameworkManifest>,
    pub(crate) standard_framework_manifests: HashMap<String, FrameworkManifest>,
    pub(crate) language_contexts: HashMap<LanguageContextKey, Arc<LanguageContext>>,
    pub(crate) rule_ir: HashMap<String, RuleIRHandle>,
    pub(in crate::languages) javascript_packages: JavascriptPackageRegistry,
    pub(in crate::languages) typescript_paths: TypeScriptPathsRegistry,
    #[cfg(feature = "lang-rust")]
    pub(in crate::languages) rust_root_crates: HashMap<String, String>,
    pub(crate) digest: String,
    pub(in crate::languages) manifest_entrypoints: Vec<ManifestEntrypoint>,
}

impl DependencyRegistry {
    pub(crate) fn manifest_entrypoints(&self) -> &[ManifestEntrypoint] {
        &self.manifest_entrypoints
    }

    /// Resolves local package exports and TypeScript path aliases from the dependency snapshot.
    pub(crate) fn normalize_javascript_import(
        &self,
        profile_id: &str,
        owner: &str,
        module: &str,
        indexed_modules: &HashSet<&str>,
    ) -> Option<ImportPath> {
        if !matches!(profile_id, "javascript" | "typescript")
            || module.starts_with('.')
            || module.starts_with('/')
        {
            return None;
        }
        if profile_id == "typescript" {
            if let Some(path) = self
                .typescript_paths
                .resolve_import(owner, module, indexed_modules)
            {
                return Some(path);
            }
        }
        self.javascript_packages.normalize_import(owner, module)
    }

    #[cfg(feature = "lang-rust")]
    pub(crate) fn root_rust_crate_for_path(&self, path: &str) -> Option<&str> {
        if !self.is_rust_sibling_target_path(path) {
            return None;
        }
        let workspace = workspace_path(path).0;
        let name = self.rust_root_crates.get(workspace)?;
        if self.nearest_manifest_scope_for_path(LanguageFamily("rust"), path)? != workspace {
            return None;
        }
        Some(name)
    }

    /// Returns candidate workspace-relative entrypoint paths discovered from manifests.
    pub fn workspace_entrypoint_candidates(&self) -> Vec<String> {
        let mut out = BTreeSet::new();
        for entry in &self.manifest_entrypoints {
            if !entry.scope.starts_with('[') {
                collect_manifest_entrypoint_candidates(entry, &mut out);
            }
        }
        self.collect_family_entrypoint_candidates(&mut out);
        out.into_iter().collect()
    }

    fn collect_family_entrypoint_candidates(&self, out: &mut BTreeSet<String>) {
        if let Some(scopes) = self.scoped_packages.get(&LanguageFamily("rust")) {
            for scope in scopes.keys().filter(|s| !s.starts_with('[')) {
                out.extend(join_entrypoint_scope(scope, "src/lib.rs"));
                out.extend(join_entrypoint_scope(scope, "src/main.rs"));
            }
        }
        if let Some(scopes) = self.scoped_packages.get(&LanguageFamily("javascript")) {
            for scope in scopes.keys().filter(|s| !s.starts_with('[')) {
                for ext in ["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"] {
                    out.extend(join_entrypoint_scope(scope, &format!("index.{ext}")));
                    out.extend(join_entrypoint_scope(scope, &format!("src/index.{ext}")));
                }
            }
        }
        if let Some(scopes) = self.scoped_packages.get(&LanguageFamily("python")) {
            for scope in scopes.keys().filter(|s| !s.starts_with('[')) {
                out.extend(join_entrypoint_scope(scope, "__init__.py"));
                out.extend(join_entrypoint_scope(scope, "src/__init__.py"));
                for name in self.own_packages.get(scope).into_iter().flatten() {
                    let pkg = name.replace('-', "_");
                    out.extend(join_entrypoint_scope(scope, &format!("{pkg}/__init__.py")));
                    out.extend(join_entrypoint_scope(
                        scope,
                        &format!("src/{pkg}/__init__.py"),
                    ));
                }
            }
        }
    }

    /// Returns the deterministic SHA-256 digest of collected dependency and framework manifests.
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// Returns the root Cargo library name normalized for Rust import syntax.
    pub(crate) fn rust_library_for_path(&self, path: &str) -> Option<&str> {
        let workspace = workspace_path(path).0;
        if self.nearest_manifest_scope_for_path(LanguageFamily("rust"), path) != Some(workspace) {
            return None;
        }
        self.rust_libraries.get(workspace).map(String::as_str)
    }

    /// Returns the Cargo package scope directory and normalized crate name for `path`.
    pub fn rust_package_for_path(&self, path: &str) -> Option<(&str, &str)> {
        let scope = self.nearest_manifest_scope_for_path(LanguageFamily("rust"), path)?;
        let name = self
            .rust_package_libraries
            .get(scope)
            .or_else(|| self.rust_libraries.get(scope))
            .map(String::as_str);
        #[cfg(feature = "lang-rust")]
        let name = name.or_else(|| self.rust_root_crates.get(scope).map(String::as_str));
        Some((scope, name?))
    }

    /// Manifest package of the source file `path` by its language family: the family, the package scope
    /// directory, and the declared library name when the manifest format carries one.
    pub fn package_for_file(&self, path: &str) -> Option<(LanguageFamily, &str, Option<&str>)> {
        let family = crate::languages::for_path(Path::new(path))?.family();
        let scope = self.nearest_manifest_scope_for_path(family, path)?;
        let name = if family == LanguageFamily("rust") {
            self.rust_package_for_path(path).map(|(_, name)| name)
        } else {
            self.package_names
                .get(&family)
                .and_then(|scopes| scopes.get(scope))
                .map(String::as_str)
        };
        Some((family, scope, name))
    }

    /// Returns whether `path` is a sibling non-library Cargo target (`tests/`, `examples/`,
    /// `benches/`, `src/main.rs`, `src/bin/`) that implicitly imports its own package's library crate.
    ///
    /// This is Cargo's exact target layout, not a file-role decision: it deliberately stays separate from
    /// `FileRoleClassifier` (a classifier "test" rule would treat `src/tests.rs`, a library module, as a target crate).
    pub fn is_rust_sibling_target_path(&self, path: &str) -> bool {
        let Some(scope) = self.nearest_manifest_scope_for_path(LanguageFamily("rust"), path) else {
            return false;
        };
        let rel = if scope.is_empty() {
            path
        } else if let Some(rest) = path
            .strip_prefix(scope)
            .and_then(|rest| rest.strip_prefix('/'))
        {
            rest
        } else {
            workspace_path(path).1
        };
        rel == "src/main.rs"
            || rel.starts_with("src/bin/")
            || rel.starts_with("tests/")
            || rel.starts_with("examples/")
            || rel.starts_with("benches/")
    }

    /// Returns `(pkg_scope, lib_name)` ONLY when `path` is a sibling Cargo target.
    pub(crate) fn sibling_rust_package_library_for_path(&self, path: &str) -> Option<(&str, &str)> {
        if !self.is_rust_sibling_target_path(path) {
            return None;
        }
        let scope = self.nearest_manifest_scope_for_path(LanguageFamily("rust"), path)?;
        let lib = self.rust_package_libraries.get(scope).map(String::as_str)?;
        Some((scope, lib))
    }

    /// Returns the root package library name ONLY when `path` is a sibling Cargo target.
    pub(crate) fn sibling_rust_library_for_path(&self, path: &str) -> Option<&str> {
        if !self.is_rust_sibling_target_path(path) {
            return None;
        }
        self.rust_library_for_path(path)
    }

    /// Returns ordered workspace-relative [`ModulePrefix`] entries applicable to `path` in `family`.
    pub(crate) fn module_prefixes_for_path(
        &self,
        family: LanguageFamily,
        path: &str,
    ) -> Vec<&ModulePrefix> {
        let Some(scopes) = self.module_prefixes.get(&family) else {
            return Vec::new();
        };
        let workspace = workspace_path(path).0;
        let mut directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
        let mut collected = Vec::new();
        loop {
            if let Some(entries) = scopes.get(directory) {
                let mut scoped: Vec<&ModulePrefix> = entries.iter().collect();
                scoped.sort_by(|left, right| {
                    let left_matches = is_directory_ancestor(&left.source_root, path);
                    let right_matches = is_directory_ancestor(&right.source_root, path);
                    right_matches
                        .cmp(&left_matches)
                        .then_with(|| right.source_root.len().cmp(&left.source_root.len()))
                        .then_with(|| right.prefix.len().cmp(&left.prefix.len()))
                        .then_with(|| left.prefix.cmp(&right.prefix))
                });
                collected.extend(scoped);
            }
            if directory.is_empty() || (!workspace.is_empty() && directory == workspace) {
                break;
            }
            directory = directory.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
        collected
    }

    /// Returns the highest-priority workspace-relative [`ModulePrefix`] for `path` in `family`.
    #[cfg(test)]
    pub(crate) fn module_prefix_for_path(
        &self,
        family: LanguageFamily,
        path: &str,
    ) -> Option<&ModulePrefix> {
        self.module_prefixes_for_path(family, path)
            .into_iter()
            .next()
    }

    pub(crate) fn declares_for_path(
        &self,
        family: LanguageFamily,
        path: &str,
        package: &str,
    ) -> bool {
        let Some(scope) = self.nearest_manifest_scope_for_path(family, path) else {
            return false;
        };
        self.scoped_packages
            .get(&family)
            .and_then(|scopes| scopes.get(scope))
            .is_some_and(|packages| packages.contains(&package_identity(family, package)))
    }

    /// Resolves nearest manifest package scope for a given file path.
    pub fn nearest_manifest_scope_for_path(
        &self,
        family: LanguageFamily,
        path: &str,
    ) -> Option<&str> {
        let scopes = self.scoped_packages.get(&family)?;
        nearest_ancestor_directory(path, |directory| {
            scopes
                .get_key_value(directory)
                .map(|(scope, _)| scope.as_str())
        })
    }
}

pub(super) fn is_directory_ancestor(dir: &str, path: &str) -> bool {
    dir.is_empty()
        || path == dir
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub(super) fn join_workspace_root(scope: &str, relative: &str) -> String {
    match (scope.is_empty(), relative.is_empty()) {
        (true, _) => relative.to_owned(),
        (false, true) => scope.to_owned(),
        (false, false) => format!("{scope}/{relative}"),
    }
}

impl DependencyRegistry {
    pub(super) fn record_family_dependencies(
        &mut self,
        family: LanguageFamily,
        scope: &str,
        origin: &str,
        malformed: bool,
        dependencies: &[String],
    ) {
        let (named, broken) = self
            .scope_manifests
            .entry(family)
            .or_default()
            .entry(scope.to_owned())
            .or_insert_with(|| (origin.to_owned(), false));
        *broken |= malformed;
        if !preferred_manifest(origin, named) {
            origin.clone_into(named);
        }
        let origins = self
            .scoped_origins
            .entry(family)
            .or_default()
            .entry(scope.to_owned())
            .or_default();
        for dependency in dependencies {
            let recorded = origins.entry(dependency.clone()).or_default();
            if recorded.is_empty() || preferred_manifest(origin, recorded) {
                *recorded = origin.to_owned();
            }
        }
        self.scoped_packages
            .entry(family)
            .or_default()
            .entry(scope.to_owned())
            .or_default()
            .extend(dependencies.iter().cloned());
        self.packages
            .entry(family)
            .or_default()
            .extend(dependencies.iter().cloned());
    }

    pub(super) fn finish(mut self, snapshots: ManifestSnapshots) -> Result<Self> {
        self.javascript_packages.apply_pnpm_workspaces();
        self.typescript_paths.resolve_all();
        self.prepare_scoped_policies()?;
        let mut hasher = Sha256::new();
        hasher.update(b"acdd-dependency-registry-v1\0");
        let standard_digest = DependencyRegistry::standard_manifests_digest_static();
        hasher.update((standard_digest.len() as u64).to_be_bytes());
        hasher.update(standard_digest.as_bytes());
        for (path, digest) in snapshots {
            hasher.update((path.len() as u64).to_be_bytes());
            hasher.update(path.as_bytes());
            hasher.update(digest);
        }
        self.digest = hex::encode(hasher.finalize());
        self.prepare_language_contexts();
        self.validate_type_flow_policies()?;
        Ok(self)
    }
}
static STANDARD_FRAMEWORK_MANIFESTS_DIGEST: std::sync::OnceLock<String> =
    std::sync::OnceLock::new();

impl DependencyRegistry {
    /// Exposes the static deterministic digest of bundled standard framework manifests.
    pub fn standard_manifests_digest_static() -> &'static str {
        STANDARD_FRAMEWORK_MANIFESTS_DIGEST.get_or_init(|| {
            let mut hasher = Sha256::new();
            hasher.update(b"acdd-standard-framework-manifests-v1\0");
            for (name, extension, source) in super::collect::STANDARD_FRAMEWORK_MANIFESTS {
                hasher.update((name.len() as u64).to_be_bytes());
                hasher.update(name.as_bytes());
                hasher.update((extension.len() as u64).to_be_bytes());
                hasher.update(extension.as_bytes());
                hasher.update((source.len() as u64).to_be_bytes());
                hasher.update(source.as_bytes());
            }
            hex::encode(hasher.finalize())
        })
    }
}

pub(super) fn package_identity(family: LanguageFamily, name: &str) -> String {
    if family == LanguageFamily("python") {
        return parsers::python::normalize_package_name(name).unwrap_or_else(|| name.to_owned());
    }
    name.to_owned()
}

pub(super) fn preferred_manifest(candidate: &str, recorded: &str) -> bool {
    let rank = |path: &str| match path.rsplit('/').next().unwrap_or(path) {
        "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" => 0,
        _ => 1,
    };
    (rank(candidate), candidate) < (rank(recorded), recorded)
}

pub(super) fn read_confined_manifest_string(root: &Path, relative: &Path) -> Result<String> {
    use std::io::Read;
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    let mut file = acdd_core::fs::confined_io::open_confined(root, relative, &mut opts)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        anyhow::bail!("manifest is not a regular file");
    }
    if meta.len() > 4 * 1024 * 1024 {
        anyhow::bail!("manifest exceeds the 4 MiB limit");
    }
    let mut content = String::new();
    file.read_to_string(&mut content)?;
    Ok(content)
}

struct DirectoryContextEntry {
    registry_digest: String,
    dir: String,
    context: Arc<LanguageContext>,
}

thread_local! {
    static LEGACY_LANGUAGE_CONTEXT_CACHE: RefCell<HashMap<(String, LanguageContextKey), Arc<LanguageContext>>> =
        RefCell::new(HashMap::new());
    static DIRECTORY_LANGUAGE_CONTEXT_CACHE: RefCell<HashMap<u64, DirectoryContextEntry>> =
        RefCell::new(HashMap::new());
}

fn push_route_origins(
    origins: &mut HashMap<
        (bool, usize),
        crate::semantic::types::framework_facts::ExtractionRuleOrigin,
    >,
    is_decorator: bool,
    base: usize,
    pack: &str,
    identities: impl Iterator<Item = RuleIdentity>,
) {
    for (index, identity) in identities.enumerate() {
        origins.insert(
            (is_decorator, base + index),
            crate::semantic::types::framework_facts::ExtractionRuleOrigin {
                pack: pack.to_owned(),
                rule: serde_json::to_string(&identity).expect("typed route identity"),
            },
        );
    }
}

#[derive(Clone, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct StoredExportName {
    pub(crate) name: String,
    pub(crate) local: Option<String>,
    pub(crate) star: bool,
    pub(crate) type_only: bool,
}

impl DependencyRegistry {
    pub(crate) fn parse_node_bases_and_exports(
        details_raw: &str,
    ) -> (Option<String>, Vec<StoredExportName>) {
        if !details_raw.contains("\"bases\"") && !details_raw.contains("\"exports\"") {
            return (None, Vec::new());
        }
        #[derive(Default, serde::Deserialize)]
        #[serde(default)]
        struct Meta {
            bases: Option<String>,
            exports: Vec<StoredExportName>,
        }
        serde_json::from_str::<Meta>(details_raw)
            .map(|m| (m.bases, m.exports))
            .unwrap_or_default()
    }

    pub(crate) fn symbol_name_matches(candidate: &str, target: &str) -> bool {
        let suffix_match = |a: &str, b: &str| {
            a == b
                || a.strip_suffix(b)
                    .is_some_and(|p| p.ends_with('.') || p.ends_with("::"))
        };
        suffix_match(candidate, target) || suffix_match(target, candidate)
    }

    /// Enabled framework manifests (bundled and local) in effect for `workspace`.
    fn enabled_framework_manifests<'a>(
        &'a self,
        workspace: &'a str,
    ) -> impl Iterator<Item = &'a FrameworkManifest> + 'a {
        self.effective_manifest_names(workspace)
            .into_iter()
            .filter_map(move |name| {
                self.framework_manifests
                    .get(&(workspace.to_owned(), name.to_owned()))
                    .or_else(|| self.standard_framework_manifests.get(name))
            })
            .filter(|manifest| manifest.enabled)
    }

    /// Collects enabled `subclass_entrypoints` across bundled and local framework manifests.
    pub(crate) fn dead_tails_manifest_rules(
        &self,
        workspace: &str,
    ) -> std::collections::HashSet<String> {
        self.enabled_framework_manifests(workspace)
            .flat_map(|manifest| manifest.subclass_entrypoints.iter().cloned())
            .collect()
    }

    /// Collects enabled `test_context_paths` across bundled and local framework manifests of every discovered workspace.
    pub(crate) fn test_context_paths(&self) -> Vec<String> {
        self.distinct_manifest_values(|manifest| &manifest.test_context_paths)
    }

    /// Collects enabled `io_sinks` across bundled and local framework manifests of every discovered workspace.
    pub(crate) fn io_sinks(&self) -> Vec<String> {
        self.distinct_manifest_values(|manifest| &manifest.io_sinks)
    }

    fn distinct_manifest_values(
        &self,
        field: impl Fn(&FrameworkManifest) -> &Vec<String>,
    ) -> Vec<String> {
        let mut values = Vec::new();
        for value in std::iter::once("")
            .chain(self.workspaces.iter().map(String::as_str))
            .flat_map(|workspace| self.enabled_framework_manifests(workspace))
            .flat_map(field)
        {
            if !values.contains(value) {
                values.push(value.clone());
            }
        }
        values
    }

    /// Loads the built-in framework rules without requiring dependency manifests.
    fn effective_manifest_names(&self, workspace: &str) -> BTreeSet<&str> {
        let mut names: BTreeSet<&str> = self
            .standard_framework_manifests
            .keys()
            .map(String::as_str)
            .collect();
        names.extend(
            self.framework_manifests
                .keys()
                .filter(|(scope, _)| scope == workspace)
                .map(|(_, name)| name.as_str()),
        );
        names
    }

    /// Reuses merged extraction rules for files with the same workspace and package scope.
    pub fn language_context_for_path(&self, path: &str) -> Arc<LanguageContext> {
        let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&(self.digest.as_str(), dir), &mut hasher);
        let hash = std::hash::Hasher::finish(&hasher);
        if let Some(context) = DIRECTORY_LANGUAGE_CONTEXT_CACHE.with(|cache| {
            cache.borrow().get(&hash).and_then(|entry| {
                (entry.registry_digest == self.digest && entry.dir == dir)
                    .then(|| Arc::clone(&entry.context))
            })
        }) {
            return context;
        }

        let key = self.language_context_key(path);
        let context = if let Some(context) = self.language_contexts.get(&key) {
            Arc::clone(context)
        } else {
            let key = (self.digest.clone(), key);
            if let Some(context) =
                LEGACY_LANGUAGE_CONTEXT_CACHE.with(|cache| cache.borrow().get(&key).cloned())
            {
                context
            } else {
                let mut context = self.build_language_context(path);
                if !self.rule_ir.contains_key(workspace_path(path).0) {
                    context.rule_ir = RuleIRHandle::default();
                }
                let context = Arc::new(context);
                LEGACY_LANGUAGE_CONTEXT_CACHE.with(|cache| {
                    let mut cache = cache.borrow_mut();
                    if cache.len() >= 128 {
                        cache.clear();
                    }
                    cache.insert(key, Arc::clone(&context));
                });
                context
            }
        };

        DIRECTORY_LANGUAGE_CONTEXT_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 512 {
                cache.clear();
            }
            cache.insert(
                hash,
                DirectoryContextEntry {
                    registry_digest: self.digest.clone(),
                    dir: dir.to_owned(),
                    context: Arc::clone(&context),
                },
            );
        });
        context
    }

    fn language_context_key(&self, path: &str) -> LanguageContextKey {
        let (workspace, _) = workspace_path(path);
        let families: BTreeSet<_> = LanguageFamily::compiled().collect();
        let scopes = families
            .into_iter()
            .map(|family| {
                let scope = self
                    .nearest_manifest_scope_for_path(LanguageFamily(family), path)
                    .unwrap_or(workspace);
                (family.to_owned(), scope.to_owned())
            })
            .collect();
        (workspace.to_owned(), scopes)
    }

    fn build_language_context(&self, path: &str) -> LanguageContext {
        let (workspace, _) = workspace_path(path);
        let names = self.effective_manifest_names(workspace);

        let mut context = LanguageContext::default();
        for name in names {
            let Some(manifest) = self.effective_framework_manifest(path, name) else {
                continue;
            };
            push_route_origins(
                &mut context.route_rule_origins,
                true,
                context.route_decorators.len(),
                &manifest.name,
                manifest.route_decorators.iter().map(|rule| rule.identity()),
            );
            push_route_origins(
                &mut context.route_rule_origins,
                false,
                context.route_calls.len(),
                &manifest.name,
                manifest.route_calls.iter().map(|rule| rule.identity()),
            );
            context
                .class_hierarchy_receivers
                .extend(manifest.class_hierarchy_receivers.iter().cloned());
            context
                .route_decorators
                .extend(manifest.route_decorators.iter().cloned());
            context
                .route_calls
                .extend(manifest.route_calls.iter().cloned().map(|mut rule| {
                    rule.registration_guard = rule.registration_guard.map(|id| {
                        serde_json::to_string(&(&manifest.name, id))
                            .expect("rule identity strings serialize")
                    });
                    rule
                }));
            for (index, rule) in manifest.di_calls.iter().enumerate() {
                context.di_rule_origins.insert(
                    context.di_calls.len() + index,
                    crate::semantic::types::framework_facts::ExtractionRuleOrigin {
                        pack: manifest.name.clone(),
                        rule: serde_json::to_string(&rule.identity()).expect("typed DI identity"),
                    },
                );
            }
            context.di_calls.extend(manifest.di_calls.iter().cloned());

            for rule in &manifest.syntax_rules {
                let rule_family = rule.activation_family();
                let outcome =
                    ActivationCondition::matches_workspace_slice(&rule.activation, |pkg| {
                        rule_family.is_some_and(|family| self.declares_for_path(family, path, pkg))
                    });
                if outcome == ActivationMatch::Inactive {
                    continue;
                }
                let mut cloned = rule.clone();
                cloned.pack = manifest.name.clone();
                if outcome == ActivationMatch::Active {
                    context
                        .workspace_activated_rules
                        .entry(cloned.pack.clone())
                        .or_default()
                        .insert(cloned.id.to_string());
                }
                context.syntax_rules.push(cloned);
            }

            for rule in &manifest.semantic_rules {
                let family = LanguageFamily::of_language(rule.language());
                let scope = family
                    .and_then(|family| self.nearest_manifest_scope_for_path(family, path))
                    .unwrap_or(workspace);
                let declared_packages = family.and_then(|family| {
                    self.scoped_packages
                        .get(&family)
                        .and_then(|scopes| scopes.get(scope))
                });
                let active = matches!(
                    ActivationCondition::matches_workspace_slice(&rule.activation, |name| {
                        family.is_some_and(|family| {
                            declared_packages.is_some_and(|packages| {
                                packages.contains(&package_identity(family, name))
                            })
                        })
                    }),
                    ActivationMatch::Active
                );
                context
                    .semantic_rules
                    .push(crate::languages::semantic::EffectiveSemanticRule {
                        pack: manifest.name.clone(),
                        rule: rule.clone(),
                        scope: scope.to_owned(),
                        active,
                    });
            }
        }
        context.prepare_named_member_rules();
        if let Some(rule_ir) = self.rule_ir.get(workspace) {
            context.rule_ir = rule_ir.clone();
        }
        context
    }

    pub(super) fn prepare_language_contexts(&mut self) {
        let scopes: BTreeSet<String> = std::iter::once(String::new())
            .chain(self.workspaces.iter().cloned())
            .chain(
                self.framework_manifests
                    .keys()
                    .map(|(scope, _)| scope.clone()),
            )
            .chain(
                self.scoped_packages
                    .values()
                    .flat_map(|scopes| scopes.keys().cloned()),
            )
            .collect();
        self.language_contexts.clear();
        self.rule_ir.clear();
        for scope in scopes {
            let path = if scope.is_empty() {
                "__context_probe__".to_owned()
            } else {
                format!("{scope}/__context_probe__")
            };
            let key = self.language_context_key(&path);
            if self.language_contexts.contains_key(&key) {
                continue;
            }
            let mut context = self.build_language_context(&path);
            let rule_ir = self.rule_ir.entry(key.0.clone()).or_default();
            context.rule_ir = rule_ir.clone();
            self.language_contexts.insert(key, Arc::new(context));
        }
    }

    /// Selects one surviving finite hierarchy identity, optionally within its originating pack.
    pub(crate) fn class_hierarchy_authority_for_path(
        &self,
        path: &str,
        base: &str,
        pack: Option<&str>,
    ) -> Option<(
        &str,
        &crate::languages::manifests::ClassHierarchyReceiverRule,
    )> {
        let mut candidates = self.hierarchy_rows_for_path(path).filter(|(name, rule)| {
            pack.is_none_or(|pack| pack == *name)
                && rule.bases.iter().any(|candidate| candidate == base)
        });
        let first = candidates.next()?;
        candidates.next().is_none().then_some(first)
    }

    /// Distinct explicit return targets retain their originating effective pack identity.
    pub(crate) fn hierarchy_return_targets_for_path(&self, path: &str) -> BTreeSet<(&str, &str)> {
        self.hierarchy_rows_for_path(path)
            .flat_map(|(pack, row)| {
                row.returns.values().filter_map(move |policy| match policy {
                    crate::languages::manifests::ReturnPolicy::Receiver { base } => {
                        Some((pack, base.as_str()))
                    }
                    crate::languages::manifests::ReturnPolicy::SelfReceiver => None,
                })
            })
            .collect()
    }

    fn hierarchy_rows_for_path<'s, 'p>(
        &'s self,
        path: &'p str,
    ) -> impl Iterator<
        Item = (
            &'s str,
            &'s crate::languages::manifests::ClassHierarchyReceiverRule,
        ),
    > + 'p
    where
        's: 'p,
    {
        let (workspace, _) = workspace_path(path);
        let names = self.effective_manifest_names(workspace);
        names
            .into_iter()
            .filter_map(move |name| {
                self.effective_framework_manifest(path, name)
                    .map(|manifest| (name, manifest))
            })
            .flat_map(|(name, manifest)| {
                manifest
                    .class_hierarchy_receivers
                    .iter()
                    .map(move |rule| (name, rule))
            })
    }

    /// Resolves only explicit, already collected project/package identities.
    pub(crate) fn named_provider_scope(
        &self,
        provider: &crate::languages::manifests::projections::NamedProviderScope,
    ) -> Option<&str> {
        self.named_provider_scopes.get(provider).map(String::as_str)
    }

    /// Existing scoped policy relation used by both linking and selective hydration.
    pub fn named_scope_admits(&self, consumer: &str, provider: &str, domain: &str) -> bool {
        use crate::languages::manifests::{projections::NamedBindingForm, syntax::SyntaxOperation};
        let provider_scope = named_binding_project(provider, self);
        if named_binding_project(consumer, self) == provider_scope {
            return true;
        }
        self.language_context_for_path(consumer)
            .syntax_rules
            .iter()
            .any(|rule| {
                matches!(
                    &rule.operation,
                    SyntaxOperation::NamedBinding {
                        domain: configured,
                        binding: NamedBindingForm::CallReference { provider_scopes, .. },
                    } if configured == domain
                        && provider_scopes.iter().any(|scope| {
                            self.named_provider_scope(scope) == Some(provider_scope)
                        })
                )
            })
    }

    /// Returns a workspace-local manifest unconditionally, otherwise a bundled manifest.
    pub(crate) fn effective_framework_manifest(
        &self,
        path: &str,
        pack: &str,
    ) -> Option<&FrameworkManifest> {
        let workspace = workspace_path(path).0;
        self.framework_manifests
            .get(&(workspace.to_owned(), pack.to_owned()))
            .or_else(|| self.standard_framework_manifests.get(pack))
            .filter(|manifest| manifest.enabled)
    }
}

pub(crate) fn named_binding_project<'a>(
    path: &'a str,
    dependencies: &'a DependencyRegistry,
) -> &'a str {
    [LanguageFamily("python"), LanguageFamily("javascript")]
        .into_iter()
        .filter_map(|family| dependencies.nearest_manifest_scope_for_path(family, path))
        .max_by_key(|scope| scope.len())
        .unwrap_or(workspace_path(path).0)
}

fn join_entrypoint_scope(scope: &str, rel: &str) -> Option<String> {
    if scope.is_empty() {
        normalize_rel_path(rel)
    } else {
        normalize_rel_path(&format!("{scope}/{rel}"))
    }
}

fn collect_manifest_entrypoint_candidates(entry: &ManifestEntrypoint, out: &mut BTreeSet<String>) {
    if entry.python {
        let mod_path = entry
            .target
            .split(':')
            .next()
            .unwrap_or(&entry.target)
            .trim()
            .replace('.', "/");
        if !mod_path.is_empty() {
            out.extend(join_entrypoint_scope(
                &entry.scope,
                &format!("{mod_path}.py"),
            ));
            out.extend(join_entrypoint_scope(
                &entry.scope,
                &format!("{mod_path}/__init__.py"),
            ));
        }
        return;
    }
    let target = entry.target.trim();
    if target.is_empty() {
        return;
    }
    out.extend(join_entrypoint_scope(&entry.scope, target));
    for ext in ["ts", "tsx", "js", "jsx", "mjs", "cjs"] {
        out.extend(join_entrypoint_scope(
            &entry.scope,
            &format!("{target}.{ext}"),
        ));
        out.extend(join_entrypoint_scope(
            &entry.scope,
            &format!("{target}/index.{ext}"),
        ));
    }
}
