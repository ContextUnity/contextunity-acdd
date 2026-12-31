//! Static evaluation of a loader-root path expression over the module's own `__file__`.

use super::bindings::{
    binding_count, imported, literal, single_argument, statement, unshadowed_in_function,
};
use crate::ast::syntax::{field, text};
use std::path::{Component, Path};
use tree_sitter::Node;

pub(super) enum StaticPath {
    Path(String),
    Text(String),
}

impl StaticPath {
    fn path(self) -> Option<String> {
        match self {
            Self::Path(path) => Some(path),
            Self::Text(_) => None,
        }
    }

    pub(super) fn into_string(self) -> String {
        match self {
            Self::Path(path) | Self::Text(path) => path,
        }
    }
}

fn static_identifier_path(
    node: Node<'_>,
    root: Node<'_>,
    local_function: Option<Node<'_>>,
    source: &str,
    owner: &str,
    depth: usize,
) -> Option<StaticPath> {
    let name = text(node, source);
    if name == "__file__" {
        return (binding_count(root, source, "__file__") == 0
            && unshadowed_in_function(local_function, source, "__file__"))
        .then(|| StaticPath::Text(owner.to_owned()));
    }
    if binding_count(root, source, name) != 1
        || !unshadowed_in_function(local_function, source, name)
    {
        return None;
    }
    let mut cursor = root.walk();
    let found = root
        .named_children(&mut cursor)
        .map(statement)
        .find(|item| {
            item.kind() == "assignment"
                && item
                    .child_by_field_name("left")
                    .is_some_and(|left| left.kind() == "identifier" && text(left, source) == name)
        })
        .and_then(|assignment| assignment.child_by_field_name("right"))
        .filter(|value| value.end_byte() < node.start_byte())
        .and_then(|value| static_path(value, root, local_function, source, owner, depth - 1));
    found
}

fn static_parents_subscript_path(
    node: Node<'_>,
    root: Node<'_>,
    local_function: Option<Node<'_>>,
    source: &str,
    owner: &str,
    depth: usize,
) -> Option<StaticPath> {
    let collection = node.child_by_field_name("value")?;
    if collection.kind() != "attribute" || field(collection, source, "attribute") != Some("parents")
    {
        return None;
    }
    let index = node.child_by_field_name("subscript")?;
    if index.kind() != "integer" {
        return None;
    }
    let hops = text(index, source).parse::<usize>().ok()?.checked_add(1)?;
    if hops > 16 {
        return None;
    }
    let object = collection.child_by_field_name("object")?;
    let path = static_path(object, root, local_function, source, owner, depth - 1)?.path()?;
    let mut parent = Path::new(&path);
    for _ in 0..hops {
        parent = parent.parent()?;
    }
    Some(StaticPath::Path(parent.to_string_lossy().into_owned()))
}

fn static_join_path(
    node: Node<'_>,
    root: Node<'_>,
    local_function: Option<Node<'_>>,
    source: &str,
    owner: &str,
    depth: usize,
) -> Option<StaticPath> {
    let left = static_path(
        node.child_by_field_name("left")?,
        root,
        local_function,
        source,
        owner,
        depth - 1,
    )?
    .path()?;
    let right = literal(node.child_by_field_name("right")?, source)?;
    let relative = Path::new(right);
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    Some(StaticPath::Path(
        Path::new(&left)
            .join(relative)
            .to_string_lossy()
            .replace('\\', "/"),
    ))
}

/// Whether `function` is `os.path.<name>` of an unshadowed, imported `os`.
fn os_path_member<'a>(
    function: Node<'_>,
    root: Node<'_>,
    local_function: Option<Node<'_>>,
    source: &'a str,
) -> Option<&'a str> {
    if function.kind() != "attribute" {
        return None;
    }
    let module = function.child_by_field_name("object")?;
    if module.kind() != "attribute"
        || field(module, source, "object") != Some("os")
        || field(module, source, "attribute") != Some("path")
        || binding_count(root, source, "os") != 1
        || !unshadowed_in_function(local_function, source, "os")
    {
        return None;
    }
    let mut cursor = root.walk();
    let imported_os = root.named_children(&mut cursor).any(|node| {
        let mut names = node.walk();
        let found = node.kind() == "import_statement"
            && node.end_byte() < function.start_byte()
            && node
                .children_by_field_name("name", &mut names)
                .any(|name| matches!(text(name, source), "os" | "os.path"));
        found
    });
    imported_os.then(|| field(function, source, "attribute"))?
}

/// `os.path.dirname`/`abspath`/`join` over a static path, matching the `pathlib` result.
fn static_os_path(
    node: Node<'_>,
    member: &str,
    root: Node<'_>,
    local_function: Option<Node<'_>>,
    source: &str,
    owner: &str,
    depth: usize,
) -> Option<StaticPath> {
    let arguments = node.child_by_field_name("arguments")?;
    let mut cursor = arguments.walk();
    let mut arguments = arguments.named_children(&mut cursor);
    let first = arguments.next()?;
    let base = static_path(first, root, local_function, source, owner, depth - 1)?.into_string();
    let path = match member {
        "join" => arguments.try_fold(base, |base, part| {
            let relative = Path::new(literal(part, source)?);
            let normal = relative
                .components()
                .all(|part| matches!(part, Component::Normal(_)));
            (normal && !relative.as_os_str().is_empty()).then(|| {
                Path::new(&base)
                    .join(relative)
                    .to_string_lossy()
                    .replace('\\', "/")
            })
        })?,
        "abspath" if arguments.next().is_none() => base,
        "dirname" if arguments.next().is_none() => {
            Path::new(&base).parent()?.to_string_lossy().into_owned()
        }
        _ => return None,
    };
    Some(StaticPath::Text(path))
}

fn static_call_path(
    node: Node<'_>,
    root: Node<'_>,
    local_function: Option<Node<'_>>,
    source: &str,
    owner: &str,
    depth: usize,
) -> Option<StaticPath> {
    let function = node.child_by_field_name("function")?;
    if let Some(member) = os_path_member(function, root, local_function, source) {
        return static_os_path(node, member, root, local_function, source, owner, depth);
    }
    if function.kind() == "identifier"
        && imported(
            root,
            source,
            text(function, source),
            "pathlib",
            "Path",
            node.start_byte(),
        )
        && unshadowed_in_function(local_function, source, text(function, source))
    {
        let argument = single_argument(node)?;
        return (argument.kind() == "identifier" && text(argument, source) == "__file__")
            .then(|| {
                static_path(argument, root, local_function, source, owner, depth - 1).and_then(
                    |value| match value {
                        StaticPath::Text(path) => Some(StaticPath::Path(path)),
                        StaticPath::Path(_) => None,
                    },
                )
            })
            .flatten();
    }
    if function.kind() == "attribute"
        && field(function, source, "attribute") == Some("resolve")
        && node.child_by_field_name("arguments")?.named_child_count() == 0
    {
        return static_path(
            function.child_by_field_name("object")?,
            root,
            local_function,
            source,
            owner,
            depth - 1,
        )
        .and_then(|value| value.path().map(StaticPath::Path));
    }
    if function.kind() == "identifier"
        && text(function, source) == "str"
        && binding_count(root, source, "str") == 0
        && unshadowed_in_function(local_function, source, "str")
    {
        return static_path(
            single_argument(node)?,
            root,
            local_function,
            source,
            owner,
            depth - 1,
        )
        .and_then(|value| value.path().map(StaticPath::Text));
    }
    None
}

pub(super) fn static_path(
    node: Node<'_>,
    root: Node<'_>,
    local_function: Option<Node<'_>>,
    source: &str,
    owner: &str,
    depth: usize,
) -> Option<StaticPath> {
    if depth == 0 {
        return None;
    }
    match node.kind() {
        "identifier" => static_identifier_path(node, root, local_function, source, owner, depth),
        "attribute" if field(node, source, "attribute") == Some("parent") => {
            let object = node.child_by_field_name("object")?;
            let path =
                static_path(object, root, local_function, source, owner, depth - 1)?.path()?;
            Some(StaticPath::Path(
                Path::new(&path).parent()?.to_string_lossy().into_owned(),
            ))
        }
        "subscript" => {
            static_parents_subscript_path(node, root, local_function, source, owner, depth)
        }
        "binary_operator" if field(node, source, "operator") == Some("/") => {
            static_join_path(node, root, local_function, source, owner, depth)
        }
        "call" => static_call_path(node, root, local_function, source, owner, depth),
        _ => None,
    }
}
