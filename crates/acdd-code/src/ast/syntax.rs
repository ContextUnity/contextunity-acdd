use std::collections::HashSet;
pub(crate) use tree_sitter::Node as Syntax;

/// Slices source text covered by `node`.
pub(crate) fn text<'a>(node: Syntax<'_>, source: &'a str) -> &'a str {
    &source[node.byte_range()]
}

/// Extracts child field text by field name.
pub(crate) fn field<'a>(node: Syntax<'_>, source: &'a str, name: &str) -> Option<&'a str> {
    node.child_by_field_name(name)
        .map(|n| &source[n.byte_range()])
}

pub(crate) fn strip_outer_parentheses(value: &str) -> &str {
    let trimmed = value.trim();
    if !trimmed.starts_with('(') {
        return trimmed;
    }
    let mut depth = 0_usize;
    for (index, character) in trimmed.char_indices() {
        match character {
            '(' => depth += 1,
            ')' if depth == 1 && index == trimmed.len() - 1 => return trimmed[1..index].trim(),
            ')' if depth == 1 => return trimmed,
            ')' => depth -= 1,
            _ => {}
        }
    }
    trimmed
}

pub(crate) fn qualified(module: &str, scopes: &[String], name: &str) -> String {
    std::iter::once(module)
        .chain(scopes.iter().map(String::as_str))
        .chain(std::iter::once(name))
        .collect::<Vec<_>>()
        .join(".")
}

/// Produces a length-bounded string expression representation.
pub(crate) fn bounded_expression(value: &str) -> String {
    if value.len() <= 512 {
        return value.into();
    }
    format!(
        "{}… [sha256:{}]",
        value.chars().take(256).collect::<String>(),
        acdd_core::format::hash::sha256_hex(value.as_bytes())
    )
}

pub(crate) fn parse_island(
    parser: &mut tree_sitter::Parser,
    input: &str,
    offset: usize,
    position: tree_sitter::Point,
) -> Option<tree_sitter::Tree> {
    let mut padded = String::with_capacity(input.len() + 1);
    padded.push('\n');
    padded.push_str(input);
    let mut tree = parser.parse(&padded, None)?;
    // A virtual prefix keeps parent traversal in the same coordinate system.
    tree.edit(&tree_sitter::InputEdit {
        start_byte: 0,
        old_end_byte: 1,
        new_end_byte: offset,
        start_position: tree_sitter::Point::new(0, 0),
        old_end_position: tree_sitter::Point::new(1, 0),
        new_end_position: position,
    });
    Some(tree)
}

/// Names visible at a scope boundary and names rebound within that scope.
#[derive(Debug, Default)]
pub struct ScopeBindings {
    /// All bindings visible after processing the scope.
    pub all: Vec<String>,
    /// Names assigned or otherwise rebound in this scope.
    pub rebindings: Vec<String>,
}

/// Trait implemented by language-specific incremental scope visitors.
pub(crate) trait ScopeVisitor<'source, 'tree> {
    fn enter(&mut self, node: Syntax<'tree>);
    fn enter_with_kind(&mut self, node: Syntax<'tree>, _kind: &str) {
        self.enter(node);
    }
    fn exit(&mut self, node: Syntax<'tree>);
    fn observe_module_event(&mut self, _node: Syntax<'tree>, _entering: bool) {}
    fn module_exports(
        &self,
        _bindings: &ScopeBindings,
    ) -> Option<(
        Vec<crate::semantic::types::model::ExportBinding>,
        serde_json::Value,
    )> {
        None
    }
    /// Asked right after a scope boundary is entered: whether its subtree must still be delivered
    /// through `enter_suspended`/`exit_suspended`.
    fn wants_suspended(&self) -> bool {
        false
    }
    fn enter_suspended(&mut self, _node: Syntax<'tree>) {}
    fn exit_suspended(&mut self, _node: Syntax<'tree>) {}
    fn finish(
        self: Box<Self>,
        collect_module_aliases: bool,
    ) -> (
        crate::semantic::types::model::ValueFlowFacts,
        Option<HashSet<String>>,
    );
}
