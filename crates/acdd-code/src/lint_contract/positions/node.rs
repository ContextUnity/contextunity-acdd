//! YamlNode tree of the first YAML document with the 0-based line each node starts on.

/// YamlNode of the first YAML document with the 0-based line its own start falls on.
pub(super) struct YamlNode {
    pub(super) line: usize,
    pub(super) kind: NodeKind,
}

pub(super) enum NodeKind {
    Scalar(String),
    Sequence(Vec<YamlNode>),
    Mapping(Vec<(YamlNode, YamlNode)>),
    /// Alias to an anchored collection.
    Alias,
    /// Absent value.
    Null,
}

impl YamlNode {
    /// Key node and value of the mapping entry whose scalar key is `key`.
    pub(super) fn entry(&self, key: &str) -> Option<&(YamlNode, YamlNode)> {
        self.pairs()
            .iter()
            .find(|(name, _)| matches!(&name.kind, NodeKind::Scalar(n) if n == key))
    }

    /// Key and value pairs of a mapping node (empty for any other node).
    pub(super) fn pairs(&self) -> &[(YamlNode, YamlNode)] {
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
