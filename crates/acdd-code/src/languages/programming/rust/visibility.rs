use crate::ast::syntax::{text, Syntax};
use crate::languages::types::workspace_path;
use crate::models::details::NodeDetailKey;
use crate::models::Node;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct RestrictedExport {
    pub name: String,
    pub module: Option<String>,
    pub scope: String,
}

impl RestrictedExport {
    /// Restricted re-exports persisted on a module node.
    pub(crate) fn of_module(module: &Node) -> Vec<Self> {
        module
            .detail_get(NodeDetailKey::RUST_RESTRICTED_EXPORTS)
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default()
    }
}

/// Rust visibility read from a declaration's parsed `visibility_modifier`, so whitespace and
/// comments inside the modifier never change the decision.
pub(super) enum DeclaredVisibility {
    Private,
    Public,
    /// Normalized `pub(..)` restriction: `crate`, `self`, `super`, or `in <path>`.
    Restricted(String),
}

impl DeclaredVisibility {
    pub(super) fn of(declaration: Syntax<'_>, source: &str) -> Self {
        let mut cursor = declaration.walk();
        let Some(modifier) = declaration
            .children(&mut cursor)
            .find(|child| child.kind() == "visibility_modifier")
        else {
            return Self::Private;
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
            return Self::Public;
        };
        let restriction = tokens[open + 1..]
            .iter()
            .take_while(|token| **token != ")")
            .map(|token| if *token == "in" { "in " } else { token })
            .collect();
        Self::Restricted(restriction)
    }

    /// Whether the declaration is exported without any restriction (including `#[macro_export]`).
    pub(super) fn exported(node: Syntax<'_>, source: &str) -> bool {
        if node.kind() == "macro_definition"
            && super::has_outer_attribute(node, source, &["#[macro_export"])
        {
            return true;
        }
        matches!(Self::of(node, source), Self::Public)
    }

    /// Normalized `pub(..)` restriction, persisted as `NodeDetailKey::RESTRICTED_VISIBILITY` so
    /// consumers never re-parse signature text.
    pub(super) fn restriction(self) -> Option<String> {
        match self {
            Self::Restricted(restriction) => Some(restriction),
            Self::Private | Self::Public => None,
        }
    }

    /// Records a field's visibility facts: `is_public: false` when module-private, `true` for
    /// bare `pub`, and the restriction (with `is_public` absent) for `pub(..)` scopes.
    pub(super) fn record_on(self, field: &mut Node) {
        match self {
            Self::Private => field.set_detail(NodeDetailKey::IS_PUBLIC, false.into()),
            Self::Public => field.set_detail(NodeDetailKey::IS_PUBLIC, true.into()),
            Self::Restricted(restriction) => {
                field.set_detail(NodeDetailKey::RESTRICTED_VISIBILITY, restriction.into());
            }
        }
    }

    /// Scope admitted by the restriction a parsed declaration carries, resolved against `module`.
    pub(super) fn restricted_scope(self, module: &str, path: &str) -> Option<String> {
        restricted_scope(&self.restriction()?, module, path)
    }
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
    } else if let Some((prefix, _)) = local.split_once("/tests/") {
        format!("{}.tests", prefix.replace('/', "."))
    } else {
        local.split('/').next().unwrap_or(local).to_owned()
    };
    if workspace.is_empty() {
        namespace
    } else {
        format!("{workspace}.{namespace}")
    }
}

/// A namespace with its crate-root file (`src.lib`/`src.main`) collapsed into the crate itself, so inline
/// modules of the root file and out-of-line module files name the same module.
fn canonical_namespace(namespace: &str) -> std::borrow::Cow<'_, str> {
    for root in ["src.lib", "src.main"] {
        let Some(start) = namespace.find(root) else {
            continue;
        };
        let (head, tail) = (&namespace[..start], &namespace[start + root.len()..]);
        if (head.is_empty() || head.ends_with('.')) && (tail.is_empty() || tail.starts_with('.')) {
            return format!("{head}src{tail}").into();
        }
    }
    namespace.into()
}

pub(crate) fn within(requester: &str, scope: &str) -> bool {
    let (requester, scope) = (
        canonical_namespace(module_namespace(requester)),
        canonical_namespace(scope),
    );
    requester == scope
        || requester
            .strip_prefix(scope.as_ref())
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
            break format!("{crate_root}.{}", tail.replace("::", "."));
        }
        let tail = rest.strip_prefix("self::").unwrap_or(rest);
        break format!("{cur}.{}", tail.replace("::", "."));
    })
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
        Some(scope) if within(&scope, here) && within(here, &scope) => name,
        _ => ty,
    }
}

#[cfg(test)]
mod tests {
    use super::{crate_namespace, restriction_admits};

    #[test]
    fn crate_namespace_maps_src_and_tests_roots() {
        for (path, expected) in [
            ("crates/pkg/src/lib.rs", "crates.pkg.src"),
            ("crates/pkg/tests/it.rs", "crates.pkg.tests"),
            ("src/lib.rs", "src"),
        ] {
            assert_eq!(crate_namespace(path), expected, "{path}");
        }
    }

    /// A `pub(in crate::x)` restriction admits the module and its descendants whichever way `x` is declared:
    /// inline in the crate root file, `src/x.rs`, `src/x/mod.rs`, or a child file `src/x/y.rs`.
    #[test]
    fn restriction_admits_matrix_across_module_layouts() {
        let rows = [
            // (restriction, owner module, owner file, requester module, admitted)
            ("in crate::x", "src.x.s", "src/x/s.rs", "src.x.y", true),
            ("in crate::x", "src.x.s", "src/x/s.rs", "src.x", true),
            ("in crate::x", "src.x.s", "src/x/s.rs", "src.lib.x", true),
            ("in crate::x", "src.x.s", "src/x/s.rs", "src.other", false),
            ("in crate::x", "src.lib.x.s", "src/lib.rs", "src.x.y", true),
            (
                "in crate::x",
                "src.lib.x.s",
                "src/lib.rs",
                "src.lib.x",
                true,
            ),
            (
                "in crate::x",
                "src.lib.x.s",
                "src/lib.rs",
                "src.other",
                false,
            ),
            (
                "in crate::x",
                "src.main.x.s",
                "src/main.rs",
                "src.x.y",
                true,
            ),
            ("crate", "src.lib.x", "src/lib.rs", "src.x.y", true),
            ("self", "src.lib.x", "src/lib.rs", "src.lib.x.deep", true),
            ("self", "src.lib.x", "src/lib.rs", "src.x.y", true),
            ("self", "src.lib.x", "src/lib.rs", "src.other", false),
        ];
        for (restriction, module, path, requester, admitted) in rows {
            assert_eq!(
                restriction_admits(restriction, module, path, requester),
                admitted,
                "{restriction} {module} {requester}"
            );
        }
    }
}
