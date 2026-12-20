//! Declarative binding, complexity/fingerprint metrics, and compiled bitflags for [`super::SyntaxGrammarSpec`].

/// Visibility of declarations to sibling files without an explicit import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SiblingVisibility {
    /// No implicit cross-file visibility.
    #[default]
    None,
    /// Declarations are visible to sibling files in the same directory.
    SameDirectory,
    /// Declarations are visible to any file in the project/namespace.
    AnyFile,
}

/// Typed import form for declarative grammar classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImportKind {
    /// Imports a module or namespace.
    Module,
    /// Imports a named member from a module/type.
    Member,
    /// Wildcard/glob import.
    Wildcard,
    /// Static member or type import.
    Static,
    /// Preprocessor or textual include.
    Include,
    /// Relative path import.
    Relative,
}

/// Binding-name extraction rule for a grammar node kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingRule {
    /// Identifier leaf emitted directly.
    Ident,
    /// Parameter node: inspect `name`, `pattern`, `declarator`, or first identifier child.
    Parameter,
    /// Container node: recurse into every named child.
    Container,
    /// Recurse into a named field child (`declarator`, `left`, `value`, `alias`).
    Field(&'static str),
    /// Recurse into `named_child(0)`.
    FirstChild,
    /// Recurse into `named_child(0)` when it is not the `type` field.
    FirstNonTypeChild,
    /// Walk descendants skipping the `type` field.
    PatternSkipType,
    /// Inner recursive-only node kind for [`Self::PatternSkipType`] (never matched as a standalone root).
    PatternSkipTypeInner,
}

/// Local-binding LHS extraction rule for `BindingCollector`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingLhsRule {
    /// Read `child_by_field_name(field)`.
    Field(&'static str),
    /// Read `name`, `pattern`, or `declarator` (with optional first-identifier fallback).
    Declarator { fallback_ident: bool },
    /// Read the first identifier named child.
    FirstIdent,
    /// Bind every named child.
    AllChildren,
}

/// Declarative binding-extraction grammar data for a profile.
#[derive(Clone, Copy, Debug, Default)]
pub struct BindingGrammarSpec {
    pub rules: &'static [(&'static str, BindingRule)],
    pub lhs: &'static [(&'static str, BindingLhsRule)],
    pub param_list_children: &'static [&'static str],
    pub callable_values: &'static [&'static str],
    pub class_binding_scopes: &'static [&'static str],
    /// Anonymous callable scopes (in `SyntaxGrammarSpec::scopes` without a callable declaration role).
    pub callable_scopes: &'static [&'static str],
}

impl BindingGrammarSpec {
    pub const DEFAULT: Self = Self {
        rules: &[],
        lhs: &[],
        param_list_children: &[],
        callable_values: &[],
        class_binding_scopes: &[],
        callable_scopes: &[],
    };
}

/// Declarative cognitive-complexity and statement-fingerprinting roles for a profile.
#[derive(Clone, Copy, Debug, Default)]
pub struct MetricsGrammarSpec {
    pub nested_decls: &'static [&'static str],
    pub statement_containers: &'static [&'static str],
    pub control_clauses: &'static [&'static str],
    pub ignored_stmts: &'static [&'static str],
    pub case_headers: &'static [&'static str],
    pub branch_and_nest: &'static [&'static str],
    pub loop_kinds: &'static [&'static str],
    pub loop_callbacks: &'static [&'static str],
    pub if_branches: &'static [&'static str],
    pub else_clause: Option<&'static str>,
    pub elif_clause: Option<&'static str>,
    pub closures: &'static [&'static str],
    pub logical_binary: &'static [&'static str],
    pub logical_ops: &'static [&'static str],
    pub labeled_jumps: &'static [&'static str],
    pub jump_labels: &'static [&'static str],
    pub opaque_paths: &'static [&'static str],
    pub call_excludes: &'static [&'static str],
    pub member_excludes: &'static [&'static str],
    pub ident_normalize: Option<&'static str>,
    pub string_skeletons: &'static [&'static str],
    pub number_skeletons: &'static [&'static str],
}

impl MetricsGrammarSpec {
    pub const DEFAULT: Self = Self {
        nested_decls: &[],
        statement_containers: &[],
        control_clauses: &[],
        ignored_stmts: &[],
        case_headers: &[],
        branch_and_nest: &[],
        loop_kinds: &[],
        loop_callbacks: &[],
        if_branches: &[],
        else_clause: None,
        elif_clause: None,
        closures: &[],
        logical_binary: &[],
        logical_ops: &[],
        labeled_jumps: &[],
        jump_labels: &[],
        opaque_paths: &[],
        call_excludes: &[],
        member_excludes: &[],
        ident_normalize: None,
        string_skeletons: &[],
        number_skeletons: &[],
    };
}

/// Bitflags recorded per compiled tree-sitter node kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum KindFlag {
    Reference = 1 << 0,
    Scope = 1 << 1,
    Import = 1 << 2,
    MemberAccess = 1 << 3,
    Comment = 1 << 4,
    TypedBinding = 1 << 5,
    Constructor = 1 << 6,
    MemberCall = 1 << 7,
    Heritage = 1 << 8,
    Conditional = 1 << 9,
    Assignment = 1 << 10,
    Mutation = 1 << 11,
    ModuleScope = 1 << 12,
    ClassBindingScope = 1 << 13,
    NonBoundaryScope = 1 << 14,
    RouteCandidate = 1 << 15,
    ModuleExportEnter = 1 << 16,
    NestedDecl = 1 << 17,
    StatementContainer = 1 << 18,
    ControlClause = 1 << 19,
    IgnoredStmt = 1 << 20,
    CaseHeader = 1 << 21,
    BranchAndNest = 1 << 22,
    IfBranch = 1 << 23,
    ElseClause = 1 << 24,
    ElifClause = 1 << 25,
    Closure = 1 << 26,
    LogicalBinary = 1 << 27,
    LabeledJump = 1 << 28,
    JumpLabel = 1 << 29,
    OpaquePath = 1 << 30,
    CallExclude = 1 << 31,
    MemberExclude = 1 << 32,
    IdentNormalize = 1 << 33,
    StringSkeleton = 1 << 34,
    NumberSkeleton = 1 << 35,
    ParamListChild = 1 << 36,
    CallableValue = 1 << 37,
    SignatureBody = 1 << 38,
    DocWrapper = 1 << 39,
    NameParent = 1 << 40,
    Decorator = 1 << 41,
    DecoratorContainer = 1 << 42,
    DecoratorSiblingOwner = 1 << 43,
    TypeWrapper = 1 << 44,
    QualifiedTypeRef = 1 << 45,
    SimpleTypeRef = 1 << 46,
    TypeQuery = 1 << 47,
    TypeParameter = 1 << 48,
    InferType = 1 << 49,
    AssignmentParent = 1 << 50,
    AnonymousCallableScope = 1 << 51,
    SearchLiteral = 1 << 52,
    Loop = 1 << 53,
}
