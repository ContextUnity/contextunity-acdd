//! Canonical build/parse owner for code node ids: `{prefix}:{path}:{line}:[{column}:]{name}`.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeId<'a> {
    pub prefix: &'a str,
    pub path: &'a str,
    pub line: usize,
    pub name: &'a str,
    /// Disambiguates same-line same-name nodes; it sits in the anchor, never after the name.
    pub column: Option<usize>,
}

impl<'a> NodeId<'a> {
    pub fn new(prefix: &'a str, path: &'a str, line: usize, name: &'a str) -> Self {
        Self {
            prefix,
            path,
            line,
            name,
            column: None,
        }
    }

    pub fn with_column(self, column: usize) -> Self {
        Self {
            column: Some(column),
            ..self
        }
    }

    /// Recovers the collision column of a stored id from its row's `path`, `line` and `name`
    /// columns, so a path or name containing `:{digits}:` is never mistaken for the anchor.
    pub fn stored_column(id: &str, path: &str, line: usize, name: &str) -> Option<usize> {
        let anchor = id
            .split_once(':')?
            .1
            .strip_prefix(path)?
            .strip_prefix(':')?;
        let anchor = anchor
            .strip_prefix(line.to_string().as_str())?
            .strip_prefix(':')?;
        let column = anchor.strip_suffix(name)?.strip_suffix(':')?;
        (!column.is_empty() && column.bytes().all(|b| b.is_ascii_digit()))
            .then(|| column.parse().ok())
            .flatten()
    }
}

impl fmt::Display for NodeId<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}:", self.prefix, self.path, self.line)?;
        if let Some(column) = self.column {
            write!(f, "{column}:")?;
        }
        f.write_str(self.name)
    }
}
