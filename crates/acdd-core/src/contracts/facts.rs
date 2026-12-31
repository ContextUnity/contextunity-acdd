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
    /// Canonical role of a workspace file, persisted at ingest.
    #[derive(Default)]
    pub enum FileRole {
        #[default]
        Production => "production",
        Test => "test",
        Bench => "bench",
        Archive => "archive",
        Generated => "generated",
        Documentation => "documentation",
    }
}

impl FileRole {
    /// Whether the role is an archived collection file.
    pub const fn is_archive(self) -> bool {
        matches!(self, Self::Archive)
    }

    /// Whether the role is generated code.
    pub const fn is_generated(self) -> bool {
        matches!(self, Self::Generated)
    }

    /// Whether the role is documentation, archived or live.
    pub const fn is_doc(self) -> bool {
        matches!(self, Self::Documentation | Self::Archive)
    }

    /// Whether the role is test or bench code (excluded from production metrics).
    pub const fn is_test(self) -> bool {
        matches!(self, Self::Test | Self::Bench)
    }
}

closed_wire_enum! {
    /// Persisted admission status of a workspace file in `files` and `source_inventory`.
    #[derive(Default)]
    pub enum FileStatus {
        #[default]
        Indexed => "indexed",
        SkippedOversized => "skipped_oversized",
        SkippedUnreadable => "skipped_unreadable",
        SkippedBinary => "skipped_binary",
    }
}

impl FileStatus {
    /// Skip reason for non-indexed rows, or `None` when indexed.
    pub const fn skip_reason(self) -> Option<AdmissionSkipReason> {
        match self {
            Self::Indexed => None,
            Self::SkippedOversized => Some(AdmissionSkipReason::Oversized),
            Self::SkippedUnreadable => Some(AdmissionSkipReason::Unreadable),
            Self::SkippedBinary => Some(AdmissionSkipReason::Binary),
        }
    }
}

closed_wire_enum! {
    /// Closed reason a candidate file was skipped during scanner admission.
    pub enum AdmissionSkipReason {
        Oversized => "oversized",
        Unreadable => "unreadable",
        Binary => "binary",
    }
}

impl AdmissionSkipReason {
    /// Maps this skip reason 1:1 to its persisted [`FileStatus`] wire variant.
    pub const fn into_status(self) -> FileStatus {
        match self {
            Self::Oversized => FileStatus::SkippedOversized,
            Self::Unreadable => FileStatus::SkippedUnreadable,
            Self::Binary => FileStatus::SkippedBinary,
        }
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

closed_wire_enum! {
    /// Canonical closed set of the 7 cleanliness scoring axes (compiled with or without the `lint` feature).
    pub enum ScoreAxisId {
        ModularityCohesion => "modularity_cohesion",
        ApiEncapsulation => "api_encapsulation",
        DuplicationDeadWeight => "duplication_dead_weight",
        AgentIntegrityErrorHygiene => "agent_integrity_error_hygiene",
        TestSignalIsolation => "test_signal_isolation",
        BoundaryDocAlignment => "boundary_doc_alignment",
        Performance => "performance",
    }
}

impl ScoreAxisId {
    /// Position in [`Self::ALL`].
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Declares the persisted node detail keys once: the closed enum plus a `&'static str` constant per key.
macro_rules! node_detail_keys {
    ($($variant:ident $konst:ident => $wire:literal),+ $(,)?) => {
        closed_wire_enum! {
            /// Persisted node details key; the single closed vocabulary for the index and lint selectors.
            pub enum NodeDetailKey { $($variant => $wire),+ }
        }

        impl NodeDetailKey {
            $(pub const $konst: &'static str = $wire;)+
        }
    };
}

node_detail_keys! {
        Signature SIGNATURE => "signature",
        Doc DOC => "doc",
        Docstring DOCSTRING => "docstring",
        Params PARAMS => "params",
        ParamBindings PARAM_BINDINGS => "param_bindings",
        Async ASYNC => "async",
        DefaultExport DEFAULT_EXPORT => "default_export",
        ReturnType RETURN_TYPE => "return_type",
        Rule RULE => "rule",
        Entrypoint ENTRYPOINT => "entrypoint",
        EntrypointBase ENTRYPOINT_BASE => "entrypoint_base",
        EntrypointOriginalJson ENTRYPOINT_ORIGINAL_JSON => "entrypoint_original_json",
        ImplTrait IMPL_TRAIT => "impl_trait",
        TraitDefault TRAIT_DEFAULT => "trait_default",
        Decorators DECORATORS => "decorators",
        IsStub IS_STUB => "is_stub",
        IsOverload IS_OVERLOAD => "is_overload",
        SourcePath SOURCE_PATH => "source_path",
        ArchRules ARCH_RULES => "arch_rules",
        CognitiveComplexity COGNITIVE_COMPLEXITY => "cognitive_complexity",
        MaxNestingDepth MAX_NESTING_DEPTH => "max_nesting_depth",
        HasLoop HAS_LOOP => "has_loop",
        CallSites CALL_SITES => "call_sites",
        CallSitesTruncated CALL_SITES_TRUNCATED => "call_sites_truncated",
        CallSitesUnrecorded CALL_SITES_UNRECORDED => "call_sites_unrecorded",
        TestFacts TEST_FACTS => "test_facts",
        Suppressions SUPPRESSIONS => "suppressions",
        StubKind STUB_KIND => "stub_kind",
        ParamReads PARAM_READS => "param_reads",
        ErrorHandlingFacts ERROR_HANDLING_FACTS => "error_handling_facts",
        FactLimitExceeded FACT_LIMIT_EXCEEDED => "fact_limit_exceeded",
        Bindings BINDINGS => "bindings",
        Rebindings REBINDINGS => "rebindings",
        ParamTypes PARAM_TYPES => "param_types",
        Receiver RECEIVER => "receiver",
        ReceiverType RECEIVER_TYPE => "receiver_type",
        ValueFlow VALUE_FLOW => "value_flow",
        RequestNodeRole REQUEST_NODE_ROLE => "request_node_role",
        RoutePath ROUTE_PATH => "route_path",
        RouteNamespace ROUTE_NAMESPACE => "route_namespace",
        IncludeNamespace INCLUDE_NAMESPACE => "include_namespace",
        IncludeModule INCLUDE_MODULE => "include_module",
        IncludeDepth INCLUDE_DEPTH => "include_depth",
        SourceId SOURCE_ID => "source_id",
        SourceLine SOURCE_LINE => "source_line",
        SourceQualname SOURCE_QUALNAME => "source_qualname",
        Method METHOD => "method",
        Name NAME => "name",
        IncludedFrom INCLUDED_FROM => "included_from",
        PythonLoggingFactories PYTHON_LOGGING_FACTORIES => "python_logging_factories",
        CommonjsBindings COMMONJS_BINDINGS => "commonjs_bindings",
        LazyExports LAZY_EXPORTS => "lazy_exports",
        Exports EXPORTS => "exports",
        SemanticFacts SEMANTIC_FACTS => "semantic_facts",
        Column COLUMN => "column",
        EntrypointDirectModule ENTRYPOINT_DIRECT_MODULE => "entrypoint_direct_module",
        NamedDefinitionUncertainties NAMED_DEFINITION_UNCERTAINTIES => "named_definition_uncertainties",
        IsStatic IS_STATIC => "is_static",
        NamedDefinitionUncertaintyFault NAMED_DEFINITION_UNCERTAINTY_FAULT => "named_definition_uncertainty_fault",
        ClassicGlobal CLASSIC_GLOBAL => "classic_global",
        TestRole TEST_ROLE => "test_role",
        IsPublic IS_PUBLIC => "is_public",
        UrlStatus URL_STATUS => "url_status",
        ImportModules IMPORT_MODULES => "import_modules",
        TemplateBinding TEMPLATE_BINDING => "template_binding",
        CommonjsDefaultCallable COMMONJS_DEFAULT_CALLABLE => "commonjs_default_callable",
        ReceiverName RECEIVER_NAME => "receiver_name",
        ManifestOrigin MANIFEST_ORIGIN => "manifest_origin",
        ManifestName MANIFEST_NAME => "manifest_name",
        Callable CALLABLE => "callable",
        DirectModule DIRECT_MODULE => "direct_module",
        IsConditional IS_CONDITIONAL => "is_conditional",
        Bases BASES => "bases",
        EmbeddedLanguage EMBEDDED_LANGUAGE => "embedded_language",
        HtmlImportOwner HTML_IMPORT_OWNER => "html_import_owner",
        HtmlHandler HTML_HANDLER => "html_handler",
        RouteName ROUTE_NAME => "route_name",
        RustEnumVariant RUST_ENUM_VARIANT => "rust_enum_variant",
        UnprovenBounds UNPROVEN_BOUNDS => "unproven_bounds",
        DerefUnproven DEREF_UNPROVEN => "deref_unproven",
        GenericImpl GENERIC_IMPL => "generic_impl",
        UniformGenericImpl UNIFORM_GENERIC_IMPL => "uniform_generic_impl",
        RustMacroImplTraits RUST_MACRO_IMPL_TRAITS => "rust_macro_impl_traits",
        RustMacroTypeInvocations RUST_MACRO_TYPE_INVOCATIONS => "rust_macro_type_invocations",
        Synthesized SYNTHESIZED => "synthesized",
        RustMacroProjected RUST_MACRO_PROJECTED => "rust_macro_projected",
        RustMacroTemplate RUST_MACRO_TEMPLATE => "rust_macro_template",
        RustPendingMacroInvocations RUST_PENDING_MACRO_INVOCATIONS => "rust_pending_macro_invocations",
        RustSynthReturn RUST_SYNTH_RETURN => "rust_synth_return",
        Prototype PROTOTYPE => "prototype",
        RequireImports REQUIRE_IMPORTS => "require_imports",
        DecoratedRegistrations DECORATED_REGISTRATIONS => "decorated_registrations",
        AssignmentEvents ASSIGNMENT_EVENTS => "assignment_events",
        Handlers HANDLERS => "handlers",
        RustRestrictedExports RUST_RESTRICTED_EXPORTS => "rust_restricted_exports",
        RestrictedVisibility RESTRICTED_VISIBILITY => "restricted_visibility",
        ConversionBoundsOnly CONVERSION_BOUNDS_ONLY => "conversion_bounds_only",
        AliasTarget ALIAS_TARGET => "alias_target",
        PrototypeMember PROTOTYPE_MEMBER => "prototype_member",
        PrototypeAssignmentLine PROTOTYPE_ASSIGNMENT_LINE => "prototype_assignment_line",
        PrototypeAssignmentColumn PROTOTYPE_ASSIGNMENT_COLUMN => "prototype_assignment_column",
        PrototypeValid PROTOTYPE_VALID => "prototype_valid",
        PrototypeConstructor PROTOTYPE_CONSTRUCTOR => "prototype_constructor",
        PrototypeLexicalThis PROTOTYPE_LEXICAL_THIS => "prototype_lexical_this",
        VueSlot VUE_SLOT => "vue_slot",
        RustDeclaredField RUST_DECLARED_FIELD => "rust_declared_field",
        IsAbstract IS_ABSTRACT => "is_abstract",
        IsMethod IS_METHOD => "is_method",
        IsOptional IS_OPTIONAL => "is_optional",
        HasUnmodeledSignatures HAS_UNMODELED_SIGNATURES => "has_unmodeled_signatures",
        SymbolClaims SYMBOL_CLAIMS => "symbol_claims",
        InlineModule INLINE_MODULE => "inline_module",
        CliCommandParser CLI_COMMAND_PARSER => "cli_command_parser",
        CliCommandSubcommand CLI_COMMAND_SUBCOMMAND => "cli_command_subcommand",
        CliCommandDispatch CLI_COMMAND_DISPATCH => "cli_command_dispatch",
        AttributeRoles ATTRIBUTE_ROLES => "attribute_roles",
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

/// Synthetic coverage expression marking a `dyn Trait` dispatch site.
pub const TRAIT_OBJECT_DISPATCH_MARKER: &str = "trait_object_dispatch";
/// Synthetic coverage expression marking an unanalyzed macro expansion.
pub const MACRO_EXPANSION_NOT_ANALYZED_MARKER: &str = "macro_expansion_not_analyzed";

closed_wire_enum! {
    /// Why a reference is not resolved to a workspace declaration; the single typed reason vocabulary.
    ///
    /// The declaration index is the persisted `resolution_coverage.reason_id` (append-only).
    #[derive(Default)]
    pub enum UnresolvedReason {
        #[default]
        Unclassified =>"unclassified",
        DynamicCallee => "dynamic_callee",
        ShadowedBinding => "shadowed_binding",
        NoLexicalCandidate => "no_lexical_candidate",
        NoVerifiedMethod => "no_verified_method",
        NoWorkspaceMethod => "no_workspace_method",
        AnalysisGap => "analysis_gap",
        FrameworkMagic => "framework_magic",
        FrameworkMember => "framework_member",
        ExternalImportCall => "external_import_call",
        LanguageBuiltin => "language_builtin",
        MissingIndexedImport => "missing_indexed_import",
        AliasTargetMissing => "alias_target_missing",
        TypeOnlyImport => "type_only_import",
        RemoteEndpoint => "remote_endpoint",
        UnresolvedReceiverType => "unresolved_receiver_type",
        DynamicCallback => "dynamic_callback",
    }
}

impl UnresolvedReason {
    /// Stable persisted id (declaration index).
    pub fn id(self) -> i64 {
        Self::ALL
            .iter()
            .position(|reason| *reason == self)
            .map_or(0, |index| i64::try_from(index).unwrap_or(0))
    }

    /// The reason with persisted `id`; unknown ids read as `Unclassified`.
    pub fn from_id(id: i64) -> Self {
        usize::try_from(id)
            .ok()
            .and_then(|index| Self::ALL.get(index))
            .copied()
            .unwrap_or(Self::Unclassified)
    }

    /// Human label shown in overview and diagnostics.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unclassified => "Unclassified",
            Self::DynamicCallee => "Dynamic callee",
            Self::ShadowedBinding => "Shadowed binding",
            Self::NoLexicalCandidate => "No lexical candidate",
            Self::NoVerifiedMethod => "No verified method candidate",
            Self::NoWorkspaceMethod => "Method not declared in workspace",
            Self::AnalysisGap => "Analysis gap",
            Self::FrameworkMagic => "Framework magic",
            Self::FrameworkMember => "Framework member",
            Self::ExternalImportCall => "Call through external import",
            Self::LanguageBuiltin => "Language built-in",
            Self::MissingIndexedImport => "Import has no indexed provider",
            Self::AliasTargetMissing => "Import alias target missing",
            Self::TypeOnlyImport => "Type-only import used at runtime",
            Self::RemoteEndpoint => "Remote HTTP endpoint",
            Self::UnresolvedReceiverType => "Unresolved receiver type",
            Self::DynamicCallback => "Dynamic callbacks",
        }
    }

    /// Whether `subject` of this reason names an external module (import-backed externals only).
    pub const fn subject_is_module(self) -> bool {
        matches!(
            self,
            Self::ExternalImportCall
                | Self::MissingIndexedImport
                | Self::FrameworkMagic
                | Self::FrameworkMember
        )
    }
}

/// Closed analysis mode dispatched by `code_map_analyze` / `acdd-code analyze`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnalyzeMode {
    #[default]
    Summary,
    Hotspots,
    Boundary,
    Path,
    Entrypoints,
    DiffImpact,
    Cochange,
    FileDomains,
    Score,
    WorktreeDiff,
}

impl AnalyzeMode {
    /// All closed variants of `AnalyzeMode` in canonical declaration order.
    pub const ALL: &'static [Self] = &[
        Self::Summary,
        Self::Hotspots,
        Self::Boundary,
        Self::Path,
        Self::Entrypoints,
        Self::DiffImpact,
        Self::Cochange,
        Self::FileDomains,
        Self::Score,
        Self::WorktreeDiff,
    ];

    /// Canonical `snake_case` wire identifier.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Hotspots => "hotspots",
            Self::Boundary => "boundary",
            Self::Path => "path",
            Self::Entrypoints => "entrypoints",
            Self::DiffImpact => "diff_impact",
            Self::Cochange => "cochange",
            Self::FileDomains => "file_domains",
            Self::Score => "score",
            Self::WorktreeDiff => "worktree_diff",
        }
    }
}

impl fmt::Display for AnalyzeMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AnalyzeMode {
    type Err = AcddError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let lower = value.trim().to_ascii_lowercase();
        Self::ALL
            .iter()
            .copied()
            .find(|mode| mode.as_str() == lower)
            .ok_or_else(|| {
                let all: Vec<&str> = Self::ALL.iter().map(Self::as_str).collect();
                AcddError::new(
                    crate::errors::ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "unsupported analyze mode '{lower}'; expected one of: {}",
                        all.join(", ")
                    ),
                )
            })
    }
}
