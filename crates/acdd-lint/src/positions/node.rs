//! Node tree of the first YAML document with the 0-based line each node starts on.

/// Node of the first YAML document with the 0-based line its own start falls on.
pub(super) struct Node {
    pub(super) line: usize,
    pub(super) kind: NodeKind,
}

pub(super) enum NodeKind {
    Scalar(String),
    Sequence(Vec<Node>),
    Mapping(Vec<(Node, Node)>),
    /// Alias to an anchored collection.
    Alias,
    /// Absent value.
    Null,
}

impl Node {
    /// Key node and value of the mapping entry whose scalar key is `key`.
    pub(super) fn entry(&self, key: &str) -> Option<&(Node, Node)> {
        self.pairs()
            .iter()
            .find(|(name, _)| matches!(&name.kind, NodeKind::Scalar(n) if n == key))
    }

    /// Key and value pairs of a mapping node (empty for any other node).
    pub(super) fn pairs(&self) -> &[(Node, Node)] {
        match &self.kind {
            NodeKind::Mapping(pairs) => pairs,
            _ => &[],
        }
    }

    /// Start lines of the items of a sequence node (empty for any other node).
    pub(super) fn item_lines(&self) -> Vec<usize> {
        match &self.kind {
            NodeKind::Sequence(items) => items.iter().map(|item| item.line).collect(),
            _ => Vec::new(),
        }
    }
}
