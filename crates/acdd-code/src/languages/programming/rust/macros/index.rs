//! Crate-wide `macro_rules!` definition index and lexical macro-path resolution for the pre-link
//! projection pass: workspace crate roots, `#[macro_export]`, `#[macro_use]`, re-exports, and imports.

use super::templates::MacroTemplate;
use crate::languages::types::module_stem;
use crate::models::details::{is_macro_use_module, NodeDetailKey};
use crate::models::tags::{LanguageId, NodeKind};
use crate::models::{Facts, Reference};
use crate::semantic::typed_facts::TypedFacts;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// Name of the std macro a bare `thread_local!` invokes unless a workspace macro shadows it.
pub(super) const TLS: &str = "thread_local";

/// A `macro_rules!` definition visible to cross-module resolution; opaque (untemplated) definitions
/// still compete for their name so resolution never picks a `#[cfg]` twin.
struct MacroDef {
    path: String,
    name: String,
    crate_root: String,
    /// Crate-relative module path of the defining file (`a::b`, empty at the crate root).
    module: String,
    exported: bool,
    /// Path-addressable: its module `use`s the macro name (`pub(crate) use name;`).
    reexported: bool,
    template: Option<MacroTemplate>,
}

/// Directory holding a file's child modules.
fn scope_dir(path: &str) -> &str {
    let stem = module_stem(path);
    let (dir, name) = stem.rsplit_once('/').unwrap_or(("", stem));
    if matches!(name, "lib" | "main" | "mod") {
        dir
    } else {
        stem
    }
}

fn crate_root(path: &str) -> &str {
    path.split_once("/src/").map_or("", |(prefix, _)| prefix)
}

/// Extern name of the workspace crate rooted at `crate_root` (its directory, `-` as `_`).
fn crate_name(crate_root: &str) -> String {
    crate_root
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .replace('-', "_")
}

/// Crate-relative module path (`a::b`) of a file, empty for the crate root.
fn module_path(path: &str) -> String {
    let dir = scope_dir(path);
    let relative = dir.strip_prefix(crate_root(path)).unwrap_or(dir);
    let relative = relative.trim_start_matches('/');
    let relative = relative.strip_prefix("src").unwrap_or(relative);
    relative.trim_start_matches('/').replace('/', "::")
}

/// Crate-relative lexical module (`a::b::inline`) of module node `scope_id` in file `path`: the file
/// module path plus its inline parent modules; the file module when `scope_id` is not a node.
fn lexical_module(path: &str, facts: &Facts, scope_id: &str) -> String {
    let file = facts.nodes.iter().find(|n| n.kind == NodeKind::Module);
    let scope = facts.nodes.iter().find(|node| node.id == scope_id);
    let [file, scope] = [file, scope].map(|node| node.map_or("", |node| node.qualname.as_str()));
    let inline = scope.strip_prefix(file).unwrap_or_default();
    let inline = inline.trim_matches('.');
    let module = format!("{}::{}", module_path(path), inline.replace('.', "::"));
    module.trim_matches(':').to_owned()
}

/// Crate-relative module a macro path qualifier names from lexical module `base`; `None` for extern
/// (`::x`) or out-of-crate (`super` past the root) paths. A leading segment that is not
/// `crate`/`self`/`super` is a child module of `base`, so dependency paths never match a local module.
fn qualified_module(base: &str, qualifier: &str) -> Option<String> {
    let mut segments = qualifier.split("::").peekable();
    let rooted = segments.next_if_eq(&"crate").is_some();
    if !rooted {
        segments.next_if_eq(&"self");
    }
    let start = if rooted { "" } else { base };
    let module: Vec<&str> = start.split("::").filter(|s| !s.is_empty()).collect();
    segments
        .try_fold(module, |mut module, segment| {
            match segment {
                "super" => {
                    module.pop()?;
                }
                "" => return None,
                _ => module.push(segment),
            }
            Some(module)
        })
        .map(|module| module.join("::"))
}

/// Name an import binds: its alias, or the last path segment.
fn import_name(reference: &Reference) -> &str {
    reference.alias.as_deref().unwrap_or_else(|| {
        let path = reference.module.as_deref().unwrap_or(&reference.expression);
        path.rsplit("::").next().unwrap_or_default()
    })
}

/// Whether `import` in lexical module `module` re-exports that module's own macro `name` (`use name;`,
/// `use self::name;`, or a path back to `module`), not another module's same-named item.
fn reexports_local_macro(import: &Reference, module: &str, name: &str) -> bool {
    let path = import.module.as_deref().unwrap_or(&import.expression);
    let (qualifier, target) = path.rsplit_once("::").unwrap_or(("self", path));
    target == name && qualified_module(module, qualifier).as_deref() == Some(module)
}

/// Imports binding `name` declared in module `scope`.
fn imports_binding<'f>(
    facts: &'f Facts,
    scope: &'f str,
    name: &'f str,
) -> impl Iterator<Item = &'f Reference> + 'f {
    facts.references.iter().filter(move |reference| {
        reference.kind == "imports" && reference.source == scope && import_name(reference) == name
    })
}

/// Crate-wide view of `macro_rules!` definitions and `#[macro_use] mod name;` declarations.
#[derive(Default)]
pub(super) struct MacroIndex {
    defs: Vec<MacroDef>,
    /// Roots of every workspace crate holding Rust files.
    crate_roots: BTreeSet<String>,
    /// `(declaring file, declaring scope directory, module name)` of every `#[macro_use] mod name;`;
    /// the scope directory includes inline parent modules.
    macro_use: Vec<(String, String, String)>,
}

/// Anchors nested `$crate::m!` calls to the defining crate root (`$crate@<root>::m`), so they resolve
/// in the definition's crate, root package included, wherever the outer macro expands.
fn anchor_crate_calls(mut template: MacroTemplate, path: &str) -> MacroTemplate {
    for (call, _) in template.rules.iter_mut().flat_map(|rule| &mut rule.calls) {
        if let Some(rest) = call.strip_prefix("$crate::") {
            *call = format!("$crate@{}::{rest}", crate_root(path));
        }
    }
    template
}

/// `None` when no definition is visible, `Some(None)` when it is opaque or ambiguous.
fn single_template<'d>(
    mut visible: impl Iterator<Item = &'d MacroDef>,
) -> Option<Option<&'d MacroTemplate>> {
    let found = visible.next()?;
    Some(found.template.as_ref().filter(|_| visible.next().is_none()))
}

/// Lexical identity a macro path denotes, classified once before any definition is matched.
enum MacroTarget<'a> {
    /// `#[macro_export]` definitions of another (or the anchored) workspace crate.
    ForeignExport { crate_root: &'a str, name: &'a str },
    /// A local module's re-export (or the crate root's exports when `module` is empty).
    LocalModule { module: String, name: &'a str },
    /// A bare name defined in the invoking file: textual scope wins over any import of it.
    SameFile { name: &'a str },
    /// An unimported bare name: textual (`#[macro_export]`, `#[macro_use]`) scope.
    Unqualified { name: &'a str },
    /// Several imports bind the name.
    Ambiguous,
}

impl MacroIndex {
    pub(super) fn collect(all: &BTreeMap<String, TypedFacts>) -> Self {
        let mut index = Self::default();
        for (path, typed) in all {
            let nodes = || {
                typed
                    .facts
                    .nodes
                    .iter()
                    .filter(|node| node.language == LanguageId::Rust)
            };
            let file_qualname = nodes()
                .find(|node| node.kind == NodeKind::Module)
                .map_or("", |node| node.qualname.as_str());
            if nodes().next().is_none() {
                continue;
            }
            index.crate_roots.insert(crate_root(path).to_owned());
            for node in nodes() {
                // Inline parent modules sit between the file module and the declaration.
                let lexical = node.qualname.strip_suffix(node.name.as_str());
                let lexical = lexical.unwrap_or_default().trim_end_matches('.');
                if node.kind == NodeKind::Macro {
                    let template = node
                        .detail_get(NodeDetailKey::RUST_MACRO_TEMPLATE)
                        .and_then(|value| MacroTemplate::deserialize(value).ok());
                    // Only an import in the definition's own module re-exports it.
                    let module_kind = [NodeKind::Module, NodeKind::ModuleDeclaration];
                    let scope =
                        nodes().find(|m| m.qualname == lexical && module_kind.contains(&m.kind));
                    let scope = scope.map_or("", |scope| scope.id.as_str());
                    let module = lexical_module(path, &typed.facts, scope);
                    let mut imports = imports_binding(&typed.facts, scope, &node.name);
                    let reexported =
                        imports.any(|import| reexports_local_macro(import, &module, &node.name));
                    index.defs.push(MacroDef {
                        path: path.clone(),
                        name: node.name.clone(),
                        crate_root: crate_root(path).to_owned(),
                        module,
                        exported: node.detail_bool(NodeDetailKey::IS_PUBLIC) == Some(true),
                        reexported,
                        template: template.map(|template| anchor_crate_calls(template, path)),
                    });
                } else if is_macro_use_module(node) {
                    let parents = lexical.strip_prefix(file_qualname).unwrap_or_default();
                    let parents = parents.trim_matches('.');
                    let dir = scope_dir(path);
                    let dir = match parents {
                        "" => dir.to_owned(),
                        parents => format!("{dir}/{}", parents.replace('.', "/")),
                    };
                    index.macro_use.push((path.clone(), dir, node.name.clone()));
                }
            }
        }
        index
    }

    /// `#[macro_use] mod name;` makes the macro visible in its declaring scope and everything below it.
    fn macro_use_reaches(&self, def: &MacroDef, invoker: &str) -> bool {
        self.macro_use.iter().any(|(declaring, dir, name)| {
            (def.path == format!("{dir}/{name}.rs") || def.path == format!("{dir}/{name}/mod.rs"))
                && ((declaring == invoker && dir == scope_dir(declaring))
                    || invoker.starts_with(&format!("{dir}/")))
        })
    }

    /// Root of the single workspace crate an extern path head (`acdd_core`) names; `None` when no
    /// crate or several crates share that directory name.
    fn crate_named(&self, head: &str) -> Option<&str> {
        let head = head.trim_start_matches("::");
        if head.is_empty() || head.contains("::") {
            return None;
        }
        let mut roots = self
            .crate_roots
            .iter()
            .filter(|root| crate_name(root) == head);
        let root = roots.next()?;
        roots.next().is_none().then_some(root.as_str())
    }

    /// Where `macro_path` invoked in module `scope` of `invoker` must be defined; `None` when the
    /// path leaves the crate. A leading workspace-crate name, qualified or the head of the single
    /// import binding the name, selects that crate's exports; `$crate@<root>` the anchored crate; a
    /// local path or import its module and imported name. A bare name defined in the invoking file
    /// keeps that textual definition over any import; an unimported one falls back to textual
    /// (`#[macro_export]`, `#[macro_use]`) scope.
    fn classify_macro_target<'a>(
        &'a self,
        invoker: &str,
        (facts, scope): (&'a Facts, &'a str),
        macro_path: &'a str,
    ) -> Option<MacroTarget<'a>> {
        let foreign_or_local = |qualifier: &'a str, name: &'a str| {
            let crate_root =
                (qualifier.strip_prefix("$crate@")).or_else(|| self.crate_named(qualifier));
            Some(match crate_root {
                Some(crate_root) => MacroTarget::ForeignExport { crate_root, name },
                None => MacroTarget::LocalModule {
                    module: qualified_module(&lexical_module(invoker, facts, scope), qualifier)?,
                    name,
                },
            })
        };
        if let Some((qualifier, name)) = macro_path.rsplit_once("::") {
            return foreign_or_local(qualifier, name);
        }
        if (self.defs.iter()).any(|def| def.path == invoker && def.name == macro_path) {
            return Some(MacroTarget::SameFile { name: macro_path });
        }
        let mut imports = imports_binding(facts, scope, macro_path);
        let Some(import) = imports.next() else {
            return Some(MacroTarget::Unqualified { name: macro_path });
        };
        if imports.next().is_some() {
            // Competing imports of one name (e.g. `#[cfg]`-gated) fail closed.
            return Some(MacroTarget::Ambiguous);
        }
        let path = import.module.as_deref().unwrap_or(&import.expression);
        let (head, target) = path.rsplit_once("::")?;
        foreign_or_local(head, target)
    }

    /// The single visible definition of `macro_path` invoked in module `scope` of `invoker`: `None`
    /// when none is visible, `Some(None)` when it is opaque or ambiguous.
    pub(super) fn resolve(
        &self,
        invoker: &str,
        lexical: (&Facts, &str),
        macro_path: &str,
    ) -> Option<Option<&MacroTemplate>> {
        let root = crate_root(invoker);
        let target = self.classify_macro_target(invoker, lexical, macro_path)?;
        let visible = self.defs.iter().filter(|def| match &target {
            MacroTarget::ForeignExport { crate_root, name } => {
                def.crate_root == *crate_root && def.name == *name && def.exported
            }
            // `#[macro_export]` places the macro at the crate root.
            MacroTarget::LocalModule { module, name } => {
                def.crate_root == root
                    && def.name == *name
                    && ((module.is_empty() && def.exported)
                        || (def.reexported && def.module == *module))
            }
            MacroTarget::SameFile { name } => def.path == invoker && def.name == *name,
            MacroTarget::Unqualified { name } => {
                def.crate_root == root
                    && def.name == *name
                    && (def.exported || self.macro_use_reaches(def, invoker))
            }
            MacroTarget::Ambiguous => false,
        });
        if matches!(target, MacroTarget::Ambiguous) {
            return Some(None);
        }
        single_template(visible)
    }

    /// Whether a visible definition, or an import of the name or a glob, may shadow `thread_local!`.
    pub(super) fn shadows_std_thread_local(
        &self,
        invoker: &str,
        (facts, scope): (&Facts, &str),
    ) -> bool {
        imports_binding(facts, scope, TLS).next().is_some()
            || imports_binding(facts, scope, "*").next().is_some()
            || self.resolve(invoker, (facts, scope), TLS).is_some()
    }
}
