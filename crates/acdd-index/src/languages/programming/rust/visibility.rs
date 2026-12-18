use crate::ast::syntax::{text, Syntax};
use crate::languages::types::{module_stem, workspace_path, ImportPath};
use crate::models::details::NodeDetailKey;
use crate::models::Node;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct RestrictedExport {
    pub name: String,
    pub module: Option<String>,
    pub scope: String,
}

/// Rust visibility read from a declaration's parsed `visibility_modifier`, so whitespace and
/// comments inside the modifier never change the decision.
enum DeclaredVisibility {
    Private,
    Public,
    /// Normalized `pub(..)` restriction: `crate`, `self`, `super`, or `in <path>`.
    Restricted(String),
}

fn declared_visibility(declaration: Syntax<'_>, source: &str) -> DeclaredVisibility {
    let mut cursor = declaration.walk();
    let Some(modifier) = declaration
        .children(&mut cursor)
        .find(|child| child.kind() == "visibility_modifier")
    else {
        return DeclaredVisibility::Private;
    };
    let mut tokens = Vec::new();
    let mut pending = vec![modifier];
    while let Some(node) = pending.pop() {
        if node.is_extra() {
            continue;
        }
        if node.child_count() == 0 {
            tokens.push(text(node, source));
            continue;
        }
        let mut cursor = node.walk();
        let children: Vec<_> = node.children(&mut cursor).collect();
        pending.extend(children.into_iter().rev());
    }
    let Some(open) = tokens.iter().position(|token| *token == "(") else {
        return DeclaredVisibility::Public;
    };
    let restriction = tokens[open + 1..]
        .iter()
        .take_while(|token| **token != ")")
        .map(|token| if *token == "in" { "in " } else { token })
        .collect();
    DeclaredVisibility::Restricted(restriction)
}

pub(super) fn unrestricted_public(node: Syntax<'_>, source: &str) -> bool {
    if node.kind() == "macro_definition"
        && super::has_outer_attribute(node, source, &["#[macro_export"])
    {
        return true;
    }
    matches!(
        declared_visibility(node, source),
        DeclaredVisibility::Public
    )
}

/// Normalized `pub(..)` restriction of a declaration, persisted as
/// `NodeDetailKey::RESTRICTED_VISIBILITY` so consumers never re-parse signature text.
pub(super) fn visibility_restriction(declaration: Syntax<'_>, source: &str) -> Option<String> {
    match declared_visibility(declaration, source) {
        DeclaredVisibility::Restricted(restriction) => Some(restriction),
        DeclaredVisibility::Private | DeclaredVisibility::Public => None,
    }
}

/// Records a field's visibility facts: `is_public: false` when module-private, `true` for bare
/// `pub`, and the restriction (with `is_public` absent) for `pub(..)` scopes.
pub(super) fn record_field_visibility(field: &mut Node, declaration: Syntax<'_>, source: &str) {
    match declared_visibility(declaration, source) {
        DeclaredVisibility::Private => field.set_detail(NodeDetailKey::IS_PUBLIC, false.into()),
        DeclaredVisibility::Public => field.set_detail(NodeDetailKey::IS_PUBLIC, true.into()),
        DeclaredVisibility::Restricted(restriction) => {
            field.set_detail(NodeDetailKey::RESTRICTED_VISIBILITY, restriction.into());
        }
    }
}

/// Scope admitted by the restriction a parsed declaration carries, resolved against `module`.
pub(super) fn syntax_restricted_scope(
    declaration: Syntax<'_>,
    source: &str,
    module: &str,
    path: &str,
) -> Option<String> {
    restricted_scope(&visibility_restriction(declaration, source)?, module, path)
}

/// Scope admitted by an indexed node's persisted restriction, resolved against `module`.
pub(crate) fn declared_restricted_scope(node: &Node, module: &str) -> Option<String> {
    let restriction = node
        .detail_entry(NodeDetailKey::RESTRICTED_VISIBILITY)
        .as_str()?;
    restricted_scope(restriction, module, &node.path)
}

/// Whether an owner declared in `owner_module` (file `owner_path`) with the persisted `restriction` is visible
/// from `requester`; a private declaration is the `self` restriction.
pub(crate) fn restriction_admits(
    restriction: &str,
    owner_module: &str,
    owner_path: &str,
    requester: &str,
) -> bool {
    restricted_scope(restriction, owner_module, owner_path)
        .is_some_and(|scope| within(requester, &scope))
}

pub(crate) fn module_namespace(name: &str) -> &str {
    name.strip_suffix(".lib")
        .or_else(|| name.strip_suffix(".main"))
        .unwrap_or(name)
}

pub(crate) fn crate_namespace(path: &str) -> String {
    let (workspace, local) = workspace_path(path);
    let namespace = if let Some((prefix, _)) = local.split_once("/src/") {
        format!("{}.src", prefix.replace('/', "."))
    } else {
        local.split('/').next().unwrap_or(local).to_owned()
    };
    if workspace.is_empty() {
        namespace
    } else {
        format!("{workspace}.{namespace}")
    }
}

pub(crate) fn within(requester: &str, scope: &str) -> bool {
    let requester = module_namespace(requester);
    requester == scope
        || requester
            .strip_prefix(scope)
            .is_some_and(|tail| tail.starts_with('.'))
}

fn restricted_scope(restriction: &str, module: &str, path: &str) -> Option<String> {
    let module = module_namespace(module);
    let crate_root = crate_namespace(path);
    // `pub(crate)`, `pub(self)` and `pub(super)` are the one-segment forms of `pub(in ..)`.
    let rest = match restriction {
        "crate" | "self" | "super" => restriction,
        _ => restriction.strip_prefix("in ")?,
    };
    let scope = path_namespace(rest, module, &crate_root)?;
    (within(module, &scope) && within(&scope, &crate_root)).then_some(scope)
}

/// The namespace a module path (`crate::a`, `self::b`, `super::c`) written inside the `module`
/// namespace of the crate rooted at `crate_root` names.
fn path_namespace(mut rest: &str, module: &str, crate_root: &str) -> Option<String> {
    let mut cur = module;
    Some(loop {
        if let Some(tail) = rest.strip_prefix("super::") {
            cur = cur.rsplit_once('.')?.0;
            rest = tail;
            continue;
        }
        match rest {
            "crate" => break crate_root.to_owned(),
            "self" => break cur.to_owned(),
            "super" => break cur.rsplit_once('.')?.0.to_owned(),
            _ => {}
        }
        if let Some(tail) = rest.strip_prefix("crate::") {
            // The path names an ancestor of `module`, so anchor it in the namespace of the
            // root file (`lib`/`main`) that declares inline modules.
            let anchor = [".lib", ".main"]
                .into_iter()
                .map(|entry| format!("{crate_root}{entry}"))
                .find(|root| within(module, root))
                .unwrap_or_else(|| crate_root.to_owned());
            break format!("{anchor}.{}", tail.replace("::", "."));
        }
        let tail = rest.strip_prefix("self::").unwrap_or(rest);
        break format!("{cur}.{}", tail.replace("::", "."));
    })
}

/// The nominal type an `impl` block names, without generic arguments.
pub(super) fn impl_type_name<'a>(node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    if node.kind() != "impl_item" {
        return None;
    }
    let mut nominal = node.child_by_field_name("type")?;
    while nominal.kind() == "generic_type" {
        let Some(base) = nominal.child_by_field_name("type") else {
            break;
        };
        nominal = base;
    }
    let raw = text(nominal, source).trim();
    let clean = raw.split_once('<').map_or(raw, |(base, _)| base.trim_end());
    (!clean.is_empty()).then_some(clean)
}

/// The name a type path written in the file at `path`, inside `module` and its lexical `scopes`,
/// declares a member owner under: a path to that same namespace (`self::Store`,
/// `crate::ops::Store` inside `ops`) names the bare `Store`, as the unqualified spelling does.
pub(super) fn local_type_name<'a>(
    ty: &'a str,
    (path, module, scopes): (&str, &str, &[String]),
) -> &'a str {
    let Some((prefix, name)) = ty.rsplit_once("::") else {
        return ty;
    };
    let namespace = std::iter::once(module)
        .chain(scopes.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(".");
    let here = module_namespace(&namespace);
    match path_namespace(prefix, here, &crate_namespace(path)) {
        Some(scope) if scope == here => name,
        _ => ty,
    }
}

pub(crate) fn restricted_exports(module: &Node) -> Vec<RestrictedExport> {
    module
        .detail_get(crate::models::details::NodeDetailKey::RUST_RESTRICTED_EXPORTS)
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default()
}

pub(crate) fn rust_module_name(path: &str) -> String {
    let mut stem = module_stem(path);
    while let Some(parent) = stem.strip_suffix("/mod") {
        stem = parent;
    }
    stem.replace('/', ".")
}

pub(crate) fn normalize_root_crate_import(crate_name: &str, module: &str) -> Option<ImportPath> {
    let (head, tail) = module.split_once("::").unwrap_or((module, ""));
    if head != crate_name {
        return None;
    }
    Some(ImportPath {
        namespace: if tail.is_empty() || tail == "*" {
            "src".into()
        } else {
            format!("src.{}", tail.replace("::", "."))
        },
        relative: true,
        symbol_path: true,
    })
}

pub(crate) fn is_rust_stdlib(module: &str) -> bool {
    matches!(
        module.split("::").next(),
        Some("std" | "core" | "alloc" | "proc_macro")
    )
}
