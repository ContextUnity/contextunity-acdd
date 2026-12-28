//! Shared support for integration tests.

pub mod assertions;
#[cfg(feature = "test-support")]
pub mod cli;
#[cfg(feature = "test-support")]
pub mod mcp_client;
#[cfg(feature = "test-support")]
pub mod mcp_harness;
pub mod sqlite;
pub mod workspace;

pub use workspace::Workspace;

/// Removes a file that a test step may or may not have created; any other failure fails the test.
pub fn remove_file_if_exists(path: impl AsRef<std::path::Path>) {
    let path = path.as_ref();
    if let Err(error) = std::fs::remove_file(path) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::NotFound,
            "could not remove {}: {error}",
            path.display()
        );
    }
}

/// Kills and reaps a test child during teardown; a child that already exited is not an error.
pub fn kill_and_reap(child: &mut std::process::Child) {
    #[expect(
        clippy::let_underscore_must_use,
        reason = "kill fails harmlessly when the child already exited; wait below reaps it either way"
    )]
    let _ = child.kill();
    #[expect(
        clippy::let_underscore_must_use,
        reason = "teardown reap only; the exit status of a killed child carries no test signal"
    )]
    let _ = child.wait();
}

/// Converts a child PID to the signed `pid_t` that process-group signals take.
#[cfg(unix)]
pub fn child_pid(child: &std::process::Child) -> libc::pid_t {
    libc::pid_t::try_from(child.id()).expect("child PID fits in pid_t")
}

/// Removes a directory tree that a test step may or may not have created.
pub fn remove_dir_all_if_exists(path: impl AsRef<std::path::Path>) {
    let path = path.as_ref();
    if let Err(error) = std::fs::remove_dir_all(path) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::NotFound,
            "could not remove {}: {error}",
            path.display()
        );
    }
}

/// Removes ambient `ACDD_*` and `GIT_*` environment variables not explicitly configured on `command`.
pub fn isolate_acdd_env(command: &mut std::process::Command) -> &mut std::process::Command {
    let explicit: std::collections::HashSet<_> = command
        .get_envs()
        .map(|(key, _)| key.to_os_string())
        .collect();
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy();
        if (name.starts_with("ACDD_") || name.starts_with("GIT_")) && !explicit.contains(&key) {
            command.env_remove(key);
        }
    }
    command
}

/// Test helper wrapping [`acdd_index::linker::link_with_registry`] without shipping a test-only
/// convenience wrapper in `acdd_index`.
pub fn link_facts(
    all: &std::collections::BTreeMap<String, acdd_index::models::Facts>,
) -> acdd_index::models::Graph {
    link_facts_with_root(all, None, None)
}

pub fn bundled_dependency_registry(
) -> &'static acdd_index::languages::dependency_registry::DependencyRegistry {
    static BUNDLED: std::sync::OnceLock<
        acdd_index::languages::dependency_registry::DependencyRegistry,
    > = std::sync::OnceLock::new();
    BUNDLED.get_or_init(|| {
        acdd_index::languages::dependency_registry::DependencyRegistry::collect(None)
    })
}

/// Extracts public AST facts using a pre-collected [`DependencyRegistry`] so callers reuse cached
/// bundled framework rules instead of recompiling them on every snippet.
pub fn extract_with_registry(
    path: &str,
    language: &str,
    source: &str,
    registry: &acdd_index::languages::dependency_registry::DependencyRegistry,
) -> anyhow::Result<acdd_index::models::Facts> {
    let role = acdd_core::file_roles::classify_path(path);
    let mut facts =
        acdd_index::ast::extract_typed_with_registry(path, language, source, role, registry)?
            .into_public();
    if role.is_test() {
        for node in &mut facts.nodes {
            node.is_test = true;
        }
    }
    Ok(facts)
}

/// Test helper wrapping [`acdd_index::linker::link_with_registry`] with optional owners/root.
pub fn link_facts_with_root(
    all: &std::collections::BTreeMap<String, acdd_index::models::Facts>,
    owners: Option<&std::collections::BTreeSet<String>>,
    root: Option<&std::path::Path>,
) -> acdd_index::models::Graph {
    if let Some(root) = root {
        let dependencies =
            acdd_index::languages::dependency_registry::DependencyRegistry::collect(Some(root));
        acdd_index::linker::link_with_registry(all, owners, Some(root), &dependencies)
    } else {
        acdd_index::linker::link_with_registry(all, owners, None, bundled_dependency_registry())
    }
}

/// Test helper wrapping [`acdd_index::linker::link_compact_catalog_with_registry`].
#[cfg(feature = "test-support")]
pub fn link_catalog(catalog: &acdd_index::typed_facts::SymbolCatalog) -> acdd_index::models::Graph {
    acdd_index::linker::link_compact_catalog_with_registry(
        catalog,
        None,
        bundled_dependency_registry(),
    )
    .into()
}

/// Test helper decoding persisted `local_facts` payloads via [`acdd_index::typed_facts::decode_facts`].
pub fn decode_local_facts(blob: &[u8]) -> anyhow::Result<acdd_index::models::Facts> {
    Ok(acdd_index::typed_facts::decode_facts(blob)?.into_public())
}

/// Test helper resolving one selector via [`acdd_index::db::reader::inspect_paged_with_path`].
pub fn select_node(
    conn: &rusqlite::Connection,
    selector: &str,
) -> anyhow::Result<serde_json::Value> {
    let options = acdd_core::response::QueryOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        Some(1),
        0,
        Some(acdd_core::response::Detail::Full),
        None,
    )?;
    Ok(
        acdd_index::db::reader::inspect_paged_with_path(conn, selector, None, false, &options)?
            ["node"]
            .clone(),
    )
}

/// Test helper running the default `summary` analysis (path diagnostics, never SQL) through the
/// canonical `acdd_index::db::analyze::analyze_with_mode` owner.
pub fn analyze_summary(
    conn: &rusqlite::Connection,
    target: &str,
    include_cycles: Option<bool>,
    page: &acdd_core::response::QueryOptions,
) -> anyhow::Result<serde_json::Value> {
    use acdd_index::db::analyze::{analyze_with_mode, AnalyzeMode, AnalyzeRequest};
    analyze_with_mode(
        conn,
        &AnalyzeRequest {
            mode: AnalyzeMode::Summary,
            target,
            to: None,
            include_cycles,
            page,
            root: None,
            base: None,
            policy: None,
            lint: None,
        },
    )
}

/// Lint configuration of `root` for an already loaded `adapter`, loaded as production loads it.
pub fn lint_of(
    root: &std::path::Path,
    adapter: &acdd_core::config::Adapter,
) -> acdd_lint::ArchitectureConfig {
    acdd_lint::load_architecture(root, &adapter.lint_dirs).unwrap()
}

/// Writes `(relative path, content)` fixtures under `root`, creating parent directories.
pub fn write_files(root: &std::path::Path, files: &[(&str, &str)]) {
    for (rel, content) in files {
        let abs = root.join(rel);
        if let Some(parent) = abs.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(abs, content).unwrap();
    }
}

/// Removes every entry directly under `root` while keeping `root` itself.
pub fn clear_dir_contents(root: &std::path::Path) {
    for entry in std::fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            std::fs::remove_dir_all(entry.path()).unwrap();
        } else {
            std::fs::remove_file(entry.path()).unwrap();
        }
    }
}

/// Python source with `count` `Choice{N}` classes selected through one if/elif/else join before
/// `receiver.execute()`.
pub fn python_branch_chain_source(count: usize) -> String {
    use std::fmt::Write as _;
    let mut source = String::new();
    for index in 0..count {
        writeln!(source, "class Choice{index}:\n    def execute(self): pass").unwrap();
    }
    source.push_str("def run(choice):\n");
    for index in 0..count - 1 {
        let keyword = if index == 0 { "if" } else { "elif" };
        writeln!(source, "    {keyword} choice == {index}:").unwrap();
        writeln!(source, "        receiver = Choice{index}()").unwrap();
    }
    source.push_str("    else:\n");
    writeln!(source, "        receiver = Choice{}()", count - 1).unwrap();
    source.push_str("    receiver.execute()\n");
    source
}
