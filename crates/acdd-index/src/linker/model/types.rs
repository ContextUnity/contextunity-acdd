//! Core leaf types and pure helper functions shared across linker subsystems.

use crate::interner::{LinkerInterner, PathId, SymbolId};
use crate::languages::types::{ImportPath, LanguageFamily};
use crate::models::Node;
use hashbrown::HashMap;
use std::borrow::Cow;

/// Per-node symbol IDs collected for declaration and rebinding lookups.
pub type NodeBindingIndex = HashMap<SymbolId, Vec<SymbolId>>;

pub(crate) fn shadowed_by_late_import(
    alias_import_positions: &HashMap<
        (&str, &str),
        crate::semantic::types::primitives::SourcePosition,
    >,
    scope: &str,
    head: &str,
    line: usize,
    candidates: &mut Vec<&Node>,
) -> bool {
    let shadowed = !candidates.is_empty()
        && alias_import_positions
            .get(&(scope, head))
            .is_some_and(|p| p.line <= line && candidates.iter().any(|c| c.line < p.line));
    if shadowed {
        candidates.clear();
    }
    shadowed
}

/// Package re-exports indexed by interned owner file and imported name.
pub type PackageExports<'a> = HashMap<PathId, HashMap<SymbolId, Option<&'a Node>>>;

/// Cross-file indexes available while resolving one import reference.
pub type ModulesByNamespace<'a> = HashMap<LanguageFamily, HashMap<String, Vec<&'a Node>>>;

/// Borrowed lookup indexes shared by reference resolution and semantic admission.
#[derive(Clone, Copy)]
pub(crate) struct LinkerIndex<'a> {
    pub(in crate::linker) by_qual: &'a HashMap<&'a str, Vec<&'a Node>>,
    pub(in crate::linker) by_id: &'a HashMap<SymbolId, &'a Node>,
    pub(in crate::linker) by_module: &'a HashMap<&'a str, Vec<&'a Node>>,
    pub(in crate::linker) node_bindings: &'a NodeBindingIndex,
    pub(in crate::linker) node_rebindings: &'a NodeBindingIndex,
    pub(in crate::linker) profiles:
        &'a HashMap<&'a str, &'static dyn crate::languages::LanguageProfile>,
    pub(in crate::linker) normalized_imports: &'a HashMap<(&'a str, &'a str), Option<ImportPath>>,
    pub(in crate::linker) modules_by_namespace: &'a ModulesByNamespace<'a>,
    pub(in crate::linker) package_exports: &'a HashMap<&'static str, PackageExports<'a>>,
}

/// Read-only property lookup interface decoupled from full semantic context.
// Public until Wave 2a narrows LanguageLinker to pub(crate).
pub(crate) trait BuiltinPropertyLookup {
    /// Returns the configured property type name for `receiver.member` in `path`.
    fn property_type_for_path(&self, path: &str, receiver: &str, member: &str) -> Option<String>;
}

pub(crate) fn package_export<'a>(
    exports: &PackageExports<'a>,
    interner: &LinkerInterner<'_>,
    path: &str,
    name: &str,
) -> Option<Option<&'a Node>> {
    exports
        .get(&interner.lookup_path(path)?)?
        .get(&interner.lookup_symbol(name)?)
        .copied()
}

pub(crate) fn insert_package_export<'a>(
    exports: &mut PackageExports<'a>,
    interner: &mut LinkerInterner<'a>,
    path: &'a str,
    name: &'a str,
    target: Option<&'a Node>,
) -> Option<Option<&'a Node>> {
    exports
        .entry(interner.intern_path(path))
        .or_default()
        .insert(interner.intern_symbol(name), target)
}

/// Select the nearest indexed module providers using the importing file's workspace and path.
pub(crate) fn import_provider_modules<'a, 'n>(
    path: &str,
    normalized: &'n ImportPath,
    family: LanguageFamily,
    modules_by_namespace: &ModulesByNamespace<'a>,
) -> (Vec<&'a Node>, &'n str) {
    let workspace = crate::languages::types::workspace_path(path).0;
    let mut providers = Vec::new();
    let mut selected_namespace = "";
    for local in [true, false] {
        if !local && normalized.relative {
            break;
        }
        let mut namespace = normalized.namespace.as_str();
        loop {
            if local || namespace.contains('.') {
                providers = modules_by_namespace
                    .get(&family)
                    .and_then(|namespaces| namespaces.get(namespace))
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|node| {
                        (crate::languages::types::workspace_path(&node.path).0 == workspace)
                            == local
                    })
                    .collect();
            }
            if !providers.is_empty() {
                selected_namespace = namespace;
                break;
            }
            if !normalized.symbol_path {
                break;
            }
            let Some((parent, _)) = namespace.rsplit_once('.') else {
                break;
            };
            namespace = parent;
        }
        if !providers.is_empty() {
            break;
        }
    }
    (providers, selected_namespace)
}

pub(crate) fn qualified<'a>(buffer: &'a mut String, namespace: &str, name: &str) -> &'a str {
    buffer.clear();
    buffer.push_str(namespace);
    buffer.push('.');
    buffer.push_str(name);
    buffer
}

#[derive(Clone, Copy)]
pub(crate) enum ReceiverType<'a> {
    Local(&'a Node),
    External(&'a str, usize),
    Ambiguous,
    Unknown,
}

/// Reference name in dotted lookup form; `None` when it is not a plain path. Separator spelling is
/// owned by `path-syntax-facts`; type annotations arrive already normalised.
pub(crate) fn symbol_path_name(raw: &str) -> Option<Cow<'_, str>> {
    let name = raw.trim();
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | ':' | '$');
    if name.is_empty() || !name.chars().all(plain) {
        return None;
    }
    Some(if name.contains("::") {
        Cow::Owned(name.replace("::", "."))
    } else {
        Cow::Borrowed(name)
    })
}
