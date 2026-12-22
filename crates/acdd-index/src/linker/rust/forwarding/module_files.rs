//! Rust module-file layout: the file a `mod` declaration loads and the integration-test binary
//! that owns a file.

use super::cfg::may_exist;
use super::visibility::{
    is_descendant_module, is_inline_module_declaration, is_module_scope, RUST_ALIAS_DEPTH,
};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::types::{self, LanguageFamily};
use crate::models::{
    tags::{LanguageId, NodeKind},
    Node, Reference,
};
use hashbrown::HashMap;

/// The directory the out-of-line child modules of the module file `local` live in: its own
/// directory for crate roots and `mod.rs`, otherwise the directory named after the file.
fn child_directory(local: &str) -> String {
    let source = std::path::Path::new(local);
    let parent = source.parent().unwrap_or_else(|| std::path::Path::new(""));
    let directory = if parent
        .file_name()
        .is_some_and(|name| name == "tests" || name == "bin")
        || matches!(
            source.file_name().and_then(|name| name.to_str()),
            Some("lib.rs" | "main.rs" | "mod.rs" | "build.rs")
        ) {
        parent.to_path_buf()
    } else {
        source.with_extension("")
    };
    directory.to_string_lossy().replace('\\', "/")
}

/// The file a `mod` declaration names: a `self::name` binding of `owner` (the file module
/// `file` or an inline module inside it; a crate root writes `crate::name`) made by the
/// out-of-line `ModuleDeclaration` among `nodes` that `owner` declares at the binding's exact
/// source position, so `use self::name;` never counts. Resolved like rustc: at the module
/// layout (`<dir>/name.rs`, `<dir>/name/mod.rs`) or, for `#[path]` (whose literal, kept as the
/// expression, never contains `:`), relative to the declaring file's directory or inside inline
/// modules to the directory their files would occupy. `None` for other references or an absent
/// layout file; `Some(None)` when the declaration or an enclosing inline module cannot exist
/// (`cfg`) or a `#[path]` literal escapes the workspace or is unindexed.
pub(in crate::linker::rust) fn declared_module_file<'n>(
    path: &str,
    declaration: &Reference,
    (file, owner): (&Node, &Node),
    nodes: impl IntoIterator<Item = &'n Node>,
    indexed: &dyn Fn(&str) -> bool,
) -> Option<Option<String>> {
    let module = declaration.module.as_deref()?;
    let name = (module.strip_prefix("self::"))
        .or_else(|| {
            module
                .strip_prefix("crate::")
                .filter(|_| owner.id == file.id)
        })
        .filter(|name| !name.contains("::") && declaration.alias.as_deref() == Some(name))?;
    // The `mod` and every inline module enclosing it must be able to exist (`cfg`).
    let (mut declared, mut exists) = (false, true);
    for node in nodes {
        if node.kind == NodeKind::ModuleDeclaration
            && !is_inline_module_declaration(node)
            && (node.qualname.strip_prefix(owner.qualname.as_str()))
                .and_then(|member| member.strip_prefix('.'))
                == Some(name)
            && (node.line, node.column()) == (declaration.line, declaration.column)
        {
            (declared, exists) = (true, exists && may_exist(node));
        } else if is_inline_module_declaration(node)
            && (node.id == owner.id || is_descendant_module(&owner.qualname, node))
        {
            exists &= may_exist(node);
        }
    }
    if !(declared && exists) {
        return declared.then_some(None);
    }
    let owner_chain = match owner.qualname.strip_prefix(file.qualname.as_str()) {
        _ if owner.id == file.id => "",
        Some(chain) => chain.strip_prefix('.')?,
        None => return None,
    };
    let (workspace, local) = types::workspace_path(path);
    let mut directory = child_directory(local);
    for segment in owner_chain.split('.').filter(|segment| !segment.is_empty()) {
        directory = in_workspace(&directory, segment.to_owned());
    }
    if declaration.expression.contains(':') {
        return default_child_file(workspace, &directory, name, indexed).map(Some);
    }
    if owner_chain.is_empty() {
        directory = local
            .rsplit_once('/')
            .map_or("", |(parent, _)| parent)
            .to_owned();
    }
    Some(
        acdd_core::path_policy::resolve_relative_path(&directory, &declaration.expression)
            .map(|target| in_workspace(workspace, target))
            .filter(|target| indexed(target)),
    )
}

fn in_workspace(workspace: &str, local: String) -> String {
    if workspace.is_empty() {
        local
    } else {
        format!("{workspace}/{local}")
    }
}

/// The indexed file of a module `first` declared without `#[path]` in `directory`.
fn default_child_file(
    workspace: &str,
    directory: &str,
    first: &str,
    indexed: &dyn Fn(&str) -> bool,
) -> Option<String> {
    let directory = if directory.is_empty() {
        String::new()
    } else {
        format!("{directory}/")
    };
    [
        format!("{directory}{first}.rs"),
        format!("{directory}{first}/mod.rs"),
    ]
    .into_iter()
    .map(|local| in_workspace(workspace, local))
    .find(|file| indexed(file))
}

/// `<pkg>/tests`, when `path` lies in a Rust package's integration tests.
pub(in crate::linker::rust) fn integration_tests_dir(
    dependencies: &DependencyRegistry,
    path: &str,
) -> Option<String> {
    let package = dependencies
        .nearest_manifest_scope_for_path(LanguageFamily(LanguageId::Rust.as_str()), path)
        .unwrap_or_else(|| types::workspace_path(path).0);
    let tests = in_workspace(package, "tests".to_owned());
    path.strip_prefix(tests.as_str())?
        .starts_with('/')
        .then_some(tests)
}

/// Whether `path` is an integration-test binary root: `<tests>/<bin>.rs` or `<tests>/<bin>/main.rs`.
pub(in crate::linker::rust) fn is_test_binary_root(
    dependencies: &DependencyRegistry,
    path: &str,
) -> bool {
    let Some(tests) = integration_tests_dir(dependencies, path) else {
        return false;
    };
    // `integration_tests_dir` proved `path` continues with `/` after `tests`.
    let binary = &path[tests.len() + 1..];
    match binary.split_once('/') {
        Some((_, main)) => main == "main.rs",
        None => binary.ends_with(".rs"),
    }
}

/// The module (file or inline) whose `mod` declaration includes each declared Rust file
/// (`file_modules` maps every indexed Rust file to its module); `None` when two modules declare it.
pub(in crate::linker::rust) fn declaring_modules<'a>(
    all: &'a dyn crate::FactsLookup,
    file_modules: &HashMap<&'a str, &'a Node>,
) -> HashMap<&'a str, Option<&'a Node>> {
    let mut declared_by = HashMap::new();
    let indexed = |file: &str| file_modules.contains_key(file);
    for (path, facts) in all.iter_facts() {
        let Some(&file_module) = file_modules.get(path) else {
            continue;
        };
        let (mut scopes, mut declarations) = (HashMap::new(), Vec::new());
        for node in &facts.nodes {
            if is_module_scope(node) {
                scopes.insert(node.id.as_str(), node);
            }
            if node.kind == NodeKind::ModuleDeclaration {
                declarations.push(node);
            }
        }
        for reference in facts.references.iter().filter(|reference| {
            reference.kind == "imports"
                && (reference.module.as_deref())
                    .is_some_and(|m| m.starts_with("self::") || m.starts_with("crate::"))
        }) {
            let Some(&owner) = scopes.get(reference.source.as_str()) else {
                continue;
            };
            let Some((&file, _)) = declared_module_file(
                path,
                reference,
                (file_module, owner),
                declarations.iter().copied(),
                &indexed,
            )
            .flatten()
            .and_then(|file| file_modules.get_key_value(file.as_str())) else {
                continue;
            };
            declared_by
                .entry(file)
                .and_modify(|declarer: &mut Option<&Node>| {
                    *declarer = declarer.filter(|declarer| declarer.id == owner.id);
                })
                .or_insert(Some(owner));
        }
    }
    declared_by
}

/// The file at the top of `path`'s `mod` declaration chain (`path` itself when undeclared);
/// `None` when a module on the chain is declared twice or the chain is too deep.
pub(super) fn declaration_root<'p>(
    declared_by: &HashMap<&str, Option<&'p Node>>,
    mut path: &'p str,
) -> Option<&'p str> {
    for _ in 0..RUST_ALIAS_DEPTH {
        match declared_by.get(path) {
            Some(declarer) => path = &(*declarer)?.path,
            None => return Some(path),
        }
    }
    None
}
