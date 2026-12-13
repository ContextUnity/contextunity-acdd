//! Closed fact vocabularies shared by index producers, persisted facts, and lint selectors.
//!
//! Wire names are the persisted values; the index uses these types directly and rules select them by name.

use crate::errors::AcddError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

macro_rules! closed_wire_enum {
    ($(#[$meta:meta])* $vis:vis enum $name:ident { $($(#[$vmeta:meta])* $variant:ident => $wire:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        $vis enum $name { $($(#[$vmeta])* #[serde(rename = $wire)] $variant),+ }

        impl $name {
            /// All closed variants of this enum in canonical declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            /// Canonical `snake_case` wire identifier.
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $wire),+ }
            }
            /// The variant with wire identifier `raw`, if any.
            pub fn parse(raw: &str) -> Option<Self> {
                match raw { $($wire => Some(Self::$variant),)+ _ => None }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.as_str()) }
        }

        impl FromStr for $name {
            type Err = AcddError;
            fn from_str(raw: &str) -> Result<Self, Self::Err> {
                Self::parse(raw).ok_or_else(|| AcddError::new($crate::errors::ErrorCode::WorkflowSchemaInvalid, format!(
                    "unknown {} '{raw}'; expected one of: {}",
                    stringify!($name),
                    Self::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>().join(", ")
                )))
            }
        }
    };
}

closed_wire_enum! {
    /// Persisted graph edge kind.
    pub enum EdgeKind {
        Calls => "calls",
        PossibleCalls => "possible_calls",
        Imports => "imports",
        Contains => "contains",
        DefinesTable => "defines_table",
        QueriesTable => "queries_table",
        MutatesTable => "mutates_table",
        ReferencesTable => "references_table",
        UsesModel => "uses_model",
        CallsEndpoint => "calls_endpoint",
        ReferencesRoute => "references_route",
        RendersTemplate => "renders_template",
        InjectsDependency => "injects_dependency",
        References => "references",
        Inherits => "inherits",
        Implements => "implements",
        Bases => "bases",
        Decorates => "decorates",
        Handles => "handles",
        Mutates => "mutates",
        Registers => "registers",
        Injects => "injects",
        Renders => "renders",
        ContextProvider => "context_provider",
        Includes => "includes",
        TemplateImports => "template_imports",
        Governs => "governs",
        Documents => "documents",
        ReferencesDoc => "references_doc",
        CitesDoc => "cites_doc",
        CitedByDoc => "cited_by_doc",
        GovernedBy => "governed_by",
        Overrides => "overrides",
        Extends => "extends",
    }
}

closed_wire_enum! {
    /// Persisted edge resolution confidence.
    pub enum EdgeConfidence {
        Exact => "exact",
        Inferred => "inferred",
        Possible => "possible",
        Heuristic => "heuristic",
    }
}

closed_wire_enum! {
    /// Persisted graph node kind.
    pub enum NodeKind {
        Function => "function",
        Method => "method",
        Class => "class",
        Struct => "struct",
        Enum => "enum",
        Trait => "trait",
        Impl => "impl",
        Module => "module",
        Field => "field",
        Constant => "constant",
        Variable => "variable",
        Type => "type",
        Interface => "interface",
        Constructor => "constructor",
        Component => "component",
        Route => "route",
        Document => "document",
        Invariant => "invariant",
        Table => "table",
        Column => "column",
        Namespace => "namespace",
        Macro => "macro",
        Property => "property",
        TemplateScope => "template_scope",
        IslandScope => "island_scope",
        TemplateLoaderRoot => "template_loader_root",
        MainRegistration => "main_registration",
        CliCommandRegistration => "cli_command_registration",
        ModuleDeclaration => "module_declaration",
        View => "view",
        Service => "service",
        ToolRegistration => "tool_registration",
        EventHandlerRegistration => "event_handler_registration",
        HtmlRequest => "html_request",
        HtmlContext => "html_context",
        Object => "object",
    }
}

closed_wire_enum! {
    /// Role a profile assigns to test code.
    pub enum TestRole {
        TestCase => "test_case",
        TestFixture => "test_fixture",
        TestHelper => "test_helper",
    }
}

closed_wire_enum! {
    /// Effective entrypoint category; declaration order is the precedence rank (lowest wins).
    pub enum EntrypointCategory {
        Test => "test",
        Main => "main",
        HttpRoute => "http_route",
        McpTool => "mcp_tool",
        CliCommand => "cli_command",
        EventHandler => "event_handler",
    }
}

closed_wire_enum! {
    /// Exported (`public`) or not exported (`private`, including restricted) declaration.
    pub enum Visibility {
        Public => "public",
        Private => "private",
    }
}

impl EntrypointCategory {
    /// Precedence rank: the declaration index.
    pub const fn rank(self) -> i64 {
        self as i64
    }

    /// The category holding `rank`.
    pub fn from_rank(rank: i64) -> Option<Self> {
        usize::try_from(rank)
            .ok()
            .and_then(|i| Self::ALL.get(i))
            .copied()
    }
}
