use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

macro_rules! wire_tags {
    ($name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        #[repr(u8)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $wire)] $variant),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub const WIRE_NAMES: &'static [&'static str] = &[$($wire),+];
            pub const fn as_str(&self) -> &'static str { match self { $(Self::$variant => $wire),+ } }
            pub fn parse(value: &str) -> Option<Self> {
                match value { $($wire => Some(Self::$variant),)+ _ => None }
            }
        }
        impl FromStr for $name {
            type Err = ();
            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Self::parse(value).ok_or(())
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.as_str()) }
        }
    };
}

pub use acdd_core::contracts::facts::{EdgeConfidence, EdgeKind, EntrypointCategory, NodeKind};

/// Intrinsic evidence persisted as `entrypoint_base`: an entrypoint category, or a liveness-only protocol hook that never ranks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntrypointBase {
    Category(EntrypointCategory),
    Protocol,
}

impl EntrypointBase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Category(category) => category.as_str(),
            Self::Protocol => "python_protocol",
        }
    }
}

impl From<EntrypointCategory> for EntrypointBase {
    fn from(category: EntrypointCategory) -> Self {
        Self::Category(category)
    }
}

wire_tags!(CoverageStatus {
    Resolved => "resolved",
    External => "external",
    Ambiguous => "ambiguous",
    Unresolved => "unresolved",
});

impl CoverageStatus {
    /// Whether a row with wire `status` carries an `UnresolvedReason` (unresolved and external outcomes only).
    pub(crate) fn carries_reason(status: &str) -> bool {
        status == Self::Unresolved.as_str() || status == Self::External.as_str()
    }
}

wire_tags!(ReferenceKind {
    Call => "call",
    CallsEndpoint => "calls_endpoint",
    Import => "import",
    Reads => "reads",
    Writes => "writes",
    Injects => "injects",
    Renders => "renders",
    Includes => "includes",
    Member => "member",
    Extends => "extends",
    Metaclass => "metaclass",
    DefinesTable => "defines_table",
    ReferencesRoute => "references_route",
    SemanticNamedDefinition => "semantic_named_definition",
    SemanticNamedReference => "semantic_named_reference",
    SemanticKey => "semantic_key",
    SqlTypeQueriesTable => "sql_type_queries_table",
    TemplateImports => "template_imports",
    TemplateLoads => "template_loads",
    TemplateBindings => "template_bindings",
    QueriesTable => "queries_table",
    MutatesTable => "mutates_table",
    ReferencesTable => "references_table",
});

wire_tags!(LanguageId {
    Rust => "rust",
    Python => "python",
    Typescript => "typescript",
    Javascript => "javascript",
    Vue => "vue",
    Html => "html",
    Go => "go",
    Java => "java",
    Kotlin => "kotlin",
    Csharp => "csharp",
    Php => "php",
    Ruby => "ruby",
    C => "c",
    Cpp => "cpp",
    Sql => "sql",
    Proto => "proto",
    Yaml => "yaml",
    Toml => "toml",
    Bash => "bash",
    Css => "css",
    Json => "json",
    Markdown => "markdown",
    Workspace => "workspace",
});

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_copy<T: Copy>() {}

    #[test]
    fn graph_tags_are_closed_one_byte_copy_enums() {
        assert_copy::<NodeKind>();
        assert_copy::<LanguageId>();
        assert_copy::<EdgeKind>();
        assert_copy::<EdgeConfidence>();
        assert_copy::<CoverageStatus>();
        assert_copy::<ReferenceKind>();

        assert_eq!(std::mem::size_of::<NodeKind>(), 1);
        assert_eq!(std::mem::size_of::<LanguageId>(), 1);
        assert_eq!(std::mem::size_of::<EdgeKind>(), 1);
        assert_eq!(std::mem::size_of::<EdgeConfidence>(), 1);
        assert_eq!(std::mem::size_of::<CoverageStatus>(), 1);
        assert_eq!(std::mem::size_of::<ReferenceKind>(), 1);

        assert_eq!(NodeKind::ALL.len(), 36);
        assert_eq!(EdgeKind::ALL.len(), 34);
        assert_eq!(ReferenceKind::ALL.len(), 23);
        for (tag, wire) in ReferenceKind::ALL.iter().zip(ReferenceKind::WIRE_NAMES) {
            assert_eq!(tag.as_str(), *wire);
            assert_eq!(ReferenceKind::parse(wire), Some(*tag));
        }
    }
}

// Closed finding kinds of the edit-pulse baseline ratchets.
wire_tags!(RatchetKind {
    FileGrowth => "file_growth",
    ComplexityRegression => "complexity_regression",
    NewPublicSymbol => "new_public_symbol",
    NewFile => "new_file",
});
