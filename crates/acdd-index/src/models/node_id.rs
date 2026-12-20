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

/// Owned transparent wrapper for an indexed graph symbol/node identifier (`Node.id`).
///
/// Preserves wire-JSON and SQLite TEXT representation verbatim while distinguishing symbol IDs
/// from arbitrary strings across internal models and metadata.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct SymbolNodeId(pub String);

impl SymbolNodeId {
    /// Wrap a raw symbol node identifier string.
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    /// Borrow the inner identifier string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for SymbolNodeId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for SymbolNodeId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SymbolNodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for SymbolNodeId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SymbolNodeId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl PartialEq<str> for SymbolNodeId {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for SymbolNodeId {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl PartialEq<String> for SymbolNodeId {
    fn eq(&self, other: &String) -> bool {
        self.0 == *other
    }
}

impl PartialEq<SymbolNodeId> for String {
    fn eq(&self, other: &SymbolNodeId) -> bool {
        *self == other.0
    }
}

macro_rules! define_borrowed_id_ref {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
        #[serde(transparent)]
        pub struct $name<'a>(pub &'a str);

        impl<'a> $name<'a> {
            /// Borrow the inner identifier slice.
            pub fn as_str(self) -> &'a str {
                self.0
            }
        }

        impl AsRef<str> for $name<'_> {
            fn as_ref(&self) -> &str {
                self.0
            }
        }

        impl fmt::Display for $name<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.0)
            }
        }
    };
}

define_borrowed_id_ref!(
    /// Borrowed transparent wrapper for an indexed graph symbol/node identifier.
    SymbolNodeIdRef
);

define_borrowed_id_ref!(
    /// Borrowed transparent wrapper for an extraction grammar identifier (e.g. `rust`, `python`, `vue`).
    GrammarId
);

define_borrowed_id_ref!(
    /// Borrowed transparent wrapper for a syntax/extraction rule identifier.
    RuleIdRef
);
