use super::signature_facts::SignatureSpec;
use super::syntax_roles::{
    BindingGrammarSpec, BindingLhsRule, BindingRule, KindFlag, MetricsGrammarSpec,
};
pub use super::syntax_roles::{ImportKind, SiblingVisibility};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

/// Typed declaration role mapped onto [`crate::models::tags::NodeKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeclarationRole {
    /// Top-level or nested function declaration.
    Function,
    /// Method declaration owned by a type.
    Method,
    /// Constructor declaration.
    Constructor,
    /// Class declaration.
    Class,
    /// Struct or record declaration.
    Struct,
    /// Enum declaration.
    Enum,
    /// Interface or protocol declaration.
    Interface,
    /// Trait or typeclass declaration.
    Trait,
    /// Implementation block.
    Impl,
    /// Module or file-level container.
    Module,
    /// Field or member variable declaration.
    Field,
    /// Property declaration.
    Property,
    /// Constant declaration.
    Constant,
    /// Variable declaration.
    Variable,
    /// Type alias or typedef declaration.
    Type,
    /// Namespace or package declaration.
    Namespace,
    /// Macro definition.
    Macro,
}

impl DeclarationRole {
    /// Returns the canonical [`crate::models::tags::NodeKind`] for this declaration role.
    pub const fn node_kind(self) -> crate::models::tags::NodeKind {
        use crate::models::tags::NodeKind;
        match self {
            Self::Function => NodeKind::Function,
            Self::Method => NodeKind::Method,
            Self::Constructor => NodeKind::Constructor,
            Self::Class => NodeKind::Class,
            Self::Struct => NodeKind::Struct,
            Self::Enum => NodeKind::Enum,
            Self::Interface => NodeKind::Interface,
            Self::Trait => NodeKind::Trait,
            Self::Impl => NodeKind::Impl,
            Self::Module => NodeKind::Module,
            Self::Field => NodeKind::Field,
            Self::Property => NodeKind::Property,
            Self::Constant => NodeKind::Constant,
            Self::Variable => NodeKind::Variable,
            Self::Type => NodeKind::Type,
            Self::Namespace => NodeKind::Namespace,
            Self::Macro => NodeKind::Macro,
        }
    }

    /// Returns the wire node-kind string for this declaration role.
    pub const fn as_str(self) -> &'static str {
        self.node_kind().as_str()
    }

    /// Parses a wire node-kind string into a typed [`DeclarationRole`], when mapped.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "function" => Some(Self::Function),
            "method" => Some(Self::Method),
            "constructor" => Some(Self::Constructor),
            "class" => Some(Self::Class),
            "struct" => Some(Self::Struct),
            "enum" => Some(Self::Enum),
            "interface" => Some(Self::Interface),
            "trait" => Some(Self::Trait),
            "impl" => Some(Self::Impl),
            "module" => Some(Self::Module),
            "field" => Some(Self::Field),
            "property" => Some(Self::Property),
            "constant" => Some(Self::Constant),
            "variable" => Some(Self::Variable),
            "type" => Some(Self::Type),
            "namespace" => Some(Self::Namespace),
            "macro" => Some(Self::Macro),
            _ => None,
        }
    }
}

/// Typed call form for declarative grammar classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CallForm {
    /// Direct function/procedure call.
    Direct,
    /// Receiver-qualified method/member call.
    Member,
    /// Object/type construction expression.
    Constructor,
    /// Namespace/associated-path call.
    Scoped,
    /// Macro invocation.
    Macro,
}

/// Typed declaration visibility classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Visibility {
    /// Exported / publicly visible.
    Public,
    /// Private to module or enclosing type.
    Private,
    /// Protected to subclasses/derived types.
    Protected,
    /// Internal to assembly/package/crate.
    Internal,
    /// Package-private visibility.
    Package,
}

/// A profile's string-literal forms, declared independently of its string tests.
#[derive(Clone, Copy, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent escape-syntax switches per profile"
)]
pub struct StringLiteralSpec {
    /// String-literal syntax kinds.
    pub kinds: &'static [&'static str],
    /// Literal child kinds holding constant text (escape sequences included verbatim).
    pub content: &'static [&'static str],
    /// Literal child kinds holding one escape sequence.
    pub escapes: &'static [&'static str],
    /// Literal child kinds interpolating a value; such a literal is not a constant.
    pub interpolations: &'static [&'static str],
    /// Prefix letters (before the opening delimiter) marking a raw literal whose escapes stay verbatim.
    pub raw_prefixes: &'static str,
    /// Prefix letters marking a byte literal whose decoded bytes must be UTF-8.
    pub byte_prefixes: &'static str,
    /// `\ooo` (one to three octal digits) is an escape; otherwise only `\0` is.
    pub octal_escapes: bool,
    /// An escaped line break also skips the next line's leading whitespace.
    pub continuation_skips_indent: bool,
    /// `\a` is the bell character.
    pub bell_escape: bool,
    /// `\u` escapes are UTF-16 code units: a high and a low surrogate join, and a lone surrogate is invalid.
    pub utf16_surrogates: bool,
    /// An unknown escape `\c` is `c`; otherwise it stays verbatim.
    pub identity_unknown_escapes: bool,
    /// Kind joining adjacent literal fragments into one literal, such as `"a" "b"`.
    pub concat: Option<&'static str>,
    /// Tag whose template argument is raw: `String.raw`.
    pub raw_tag: Option<RawTagSpec>,
}

/// A template tag matched through syntax fields, so spacing and comments inside it do not matter.
#[derive(Clone, Copy, Debug)]
pub struct RawTagSpec {
    /// Call syntax kind and its callee field.
    pub call: (&'static str, &'static str),
    /// Member-access syntax kind of the callee.
    pub member: &'static str,
    /// Object field and text, then property field and text, of the member access: `String` and `raw`.
    pub parts: [(&'static str, &'static str); 2],
}

/// [`RawTagSpec`] with validated kind and field ids.
#[derive(Debug)]
pub(crate) struct CompiledRawTag {
    pub(crate) call: u16,
    pub(crate) callee: u16,
    pub(crate) member: u16,
    pub(crate) parts: [(u16, &'static str); 2],
}

impl StringLiteralSpec {
    fn compile(
        &self,
        grammar: &tree_sitter::Language,
        kind: &dyn Fn(&str) -> anyhow::Result<u16>,
        assign: &mut dyn FnMut(u16, StringRole, &str) -> anyhow::Result<()>,
    ) -> anyhow::Result<Option<CompiledRawTag>> {
        for (names, role) in [
            (self.kinds, StringRole::Literal),
            (self.concat.as_slice(), StringRole::Concat),
            (self.content, StringRole::Content),
            (self.escapes, StringRole::Escape),
            (self.interpolations, StringRole::Interpolation),
        ] {
            for name in names {
                assign(kind(name)?, role, name)?;
            }
        }
        let Some(tag) = self.raw_tag else {
            return Ok(None);
        };
        let part = |(field, text): (&str, &'static str)| -> anyhow::Result<(u16, &'static str)> {
            anyhow::ensure!(!text.is_empty(), "SyntaxGrammarSpec raw tag part is empty");
            Ok((field_id(grammar, field)?, text))
        };
        Ok(Some(CompiledRawTag {
            call: kind(tag.call.0)?,
            callee: field_id(grammar, tag.call.1)?,
            member: kind(tag.member)?,
            parts: [part(tag.parts[0])?, part(tag.parts[1])?],
        }))
    }
}

pub(super) fn field_id(grammar: &tree_sitter::Language, name: &str) -> anyhow::Result<u16> {
    grammar
        .field_id_for_name(name)
        .map(std::num::NonZeroU16::get)
        .ok_or_else(|| anyhow::anyhow!("SyntaxGrammarSpec names unknown field '{name}'"))
}

/// Where a call node keeps its callee and its argument list.
#[derive(Clone, Copy, Debug)]
pub struct CallSyntax {
    pub kind: &'static str,
    pub callee: &'static str,
    pub arguments: &'static str,
}

impl CallSyntax {
    pub const fn new(kind: &'static str, callee: &'static str, arguments: &'static str) -> Self {
        Self {
            kind,
            callee,
            arguments,
        }
    }
}

/// Declarative syntax categories for profiles using the shared extractor.
#[derive(Clone, Copy, Debug, Default)]
pub struct SyntaxGrammarSpec {
    /// Grammar declaration kinds paired with indexed symbol categories.
    pub declarations: &'static [(&'static str, &'static str)],
    /// Typed declaration kinds paired with [`DeclarationRole`].
    pub declaration_roles: &'static [(&'static str, DeclarationRole)],
    /// Kinds whose expressions produce references through the call hook.
    pub references: &'static [&'static str],
    /// Typed call syntax kinds paired with [`CallForm`].
    pub call_forms: &'static [(&'static str, CallForm)],
    /// Call-site syntax: where each call kind keeps its callee and arguments.
    pub call_syntax: &'static [CallSyntax],
    /// Keyword-argument kind and its name field, for languages that name arguments at the call site.
    pub keyword_argument: Option<(&'static str, &'static str)>,
    /// Callee wrapper kinds paired with the field holding the callee inside (`foo::<T>` wraps `foo`).
    pub callee_wrappers: &'static [(&'static str, &'static str)],
    /// Kinds that, standing in the argument field, are one argument rather than a list of them.
    pub lone_arguments: &'static [&'static str],
    /// Assertion, skip, and macro-call syntax of test code.
    pub test_facts: Option<&'static super::TestFactSpec>,
    /// Attribute, comment, and cast forms that suppress a diagnostic.
    pub suppressions: Option<&'static super::SuppressionSpec>,
    /// Test-environment names and decision contexts read by the special-case rule.
    pub special_case: Option<&'static super::SpecialCaseSpec>,
    /// Stub markers, constant-body kinds, feature gates, and equality methods.
    pub stub_equality: Option<&'static super::StubEqualitySpec>,
    /// Fallible return types, discard forms, cleanup callees, and handler shapes.
    pub error_handling: Option<&'static super::ErrorHandlingSpec>,
    /// Declarative value-position syntax for extracting callable-as-value references.
    pub value_position: Option<&'static super::ValuePositionSyntax>,
    /// Kinds that own lexical binding summaries.
    pub scopes: &'static [&'static str],
    /// Kinds passed to the import hook.
    pub imports: &'static [&'static str],
    /// Typed import syntax kinds paired with [`ImportKind`].
    pub import_forms: &'static [(&'static str, ImportKind)],
    /// Kinds whose member expressions produce read references.
    pub member_access: &'static [&'static str],
    /// Kinds accepted as attached documentation comments.
    pub comments: &'static [&'static str],
    /// Kinds representing typed parameter/variable bindings for `GenericScopeAnalysis`.
    pub typed_bindings: &'static [&'static str],
    /// Kinds representing assignment statements/expressions for `GenericScopeAnalysis`.
    pub assignments: &'static [&'static str],
    /// Kinds representing constructor expressions.
    pub constructors: &'static [&'static str],
    /// Kinds representing member-call expressions.
    pub member_calls: &'static [&'static str],
    /// Kinds representing inheritance/heritage clauses.
    pub heritage: &'static [&'static str],
    /// Kinds introducing conditional control-flow frames.
    pub conditionals: &'static [&'static str],
    /// Visibility modifier syntax kinds paired with [`Visibility`].
    pub visibility_modifiers: &'static [(&'static str, Visibility)],
    /// Kinds passed to the mutation relation hook.
    pub mutations: &'static [&'static str],
    /// String-literal forms decoded by the canonical AST literal decoder.
    pub string_literals: Option<&'static StringLiteralSpec>,
    /// Pattern wrapper kinds (module/program/file roots) unwrapped in AST search.
    pub pattern_wrappers: &'static [&'static str],
    /// Expression wrapper kinds unwrapped in AST search, kept separate from [`Self::pattern_wrappers`].
    pub expression_wrappers: &'static [&'static str],
    /// Root module-scope kinds.
    pub module_scopes: &'static [&'static str],
    /// Scopes that do not suspend outer frame traversal.
    pub non_boundary_scopes: &'static [&'static str],
    /// Whether non-module scopes act as traversal boundaries (otherwise only binding scopes do).
    pub type_scopes_are_boundaries: bool,
    /// Optional exit-route candidate kinds; `None` checks every node when route extraction is enabled.
    pub route_candidates: Option<&'static [&'static str]>,
    /// Module-level export-tracking entry kinds (e.g. Python lazy exports).
    pub module_export_enter: &'static [&'static str],
    /// Body kinds recognized by signature extraction and informativity checks.
    pub signature_bodies: &'static [&'static str],
    /// Ancestor wrapper kinds climbed when attaching doc comments.
    pub doc_wrappers: &'static [&'static str],
    /// Parent kinds whose `name`/`left`/`key` field names an anonymous declaration child.
    pub name_parents: &'static [&'static str],
    /// Signature, visibility, annotation, and test-role vocabulary of the language.
    pub signature: Option<&'static SignatureSpec>,
    /// Decorator, annotation, or attribute node kinds.
    pub decorator_kinds: &'static [&'static str],
    /// Container kinds whose child decorators attach to the inner declaration, or that wrap a declaration's own
    /// decorators (modifier lists, attribute lists).
    pub decorator_containers: &'static [&'static str],
    /// Declaration kind whose preceding sibling decorators attach to it.
    pub decorator_sibling_owner: Option<&'static str>,
    /// Generic/subscript wrapper kinds unwrapped by `relations::type_name`.
    pub type_wrappers: &'static [&'static str],
    /// Qualified type-reference kinds emitted verbatim.
    pub qualified_type_refs: &'static [&'static str],
    /// Simple type-reference identifier kinds.
    pub simple_type_refs: &'static [&'static str],
    /// Type-query wrapper kind (e.g. TS `typeof x`).
    pub type_query_kind: Option<&'static str>,
    /// Type-parameter declaration kind.
    pub type_parameter_kind: Option<&'static str>,
    /// Conditional `infer` type-parameter kind.
    pub infer_type_kind: Option<&'static str>,
    /// Parent kinds whose LHS/argument suppresses `member_access` read references.
    pub assignment_parents: &'static [&'static str],
    /// Optional complexity and statement-fingerprinting roles.
    pub metrics: Option<&'static MetricsGrammarSpec>,
    /// Optional binding-extraction rules.
    pub bindings: Option<&'static BindingGrammarSpec>,
    /// Non-`StringSkeleton` literal container kinds excluded from AST-search anchors (e.g. regex, heredoc).
    pub search_literal_kinds: &'static [&'static str],
    /// Implicit declaration visibility to sibling files without explicit imports.
    pub sibling_visibility: SiblingVisibility,
}

impl SyntaxGrammarSpec {
    /// Empty declarative grammar spec suitable for struct update syntax in `static` items.
    pub const DEFAULT: Self = Self {
        declarations: &[],
        declaration_roles: &[],
        references: &[],
        call_forms: &[],
        call_syntax: &[],
        keyword_argument: None,
        callee_wrappers: &[],
        lone_arguments: &[],
        test_facts: None,
        suppressions: None,
        special_case: None,
        stub_equality: None,
        error_handling: None,
        value_position: None,
        scopes: &[],
        imports: &[],
        import_forms: &[],
        member_access: &[],
        comments: &[],
        typed_bindings: &[],
        assignments: &[],
        constructors: &[],
        member_calls: &[],
        heritage: &[],
        conditionals: &[],
        visibility_modifiers: &[],
        mutations: &[],
        string_literals: None,
        pattern_wrappers: &[],
        expression_wrappers: &[],
        module_scopes: &[],
        non_boundary_scopes: &[],
        type_scopes_are_boundaries: false,
        route_candidates: None,
        module_export_enter: &[],
        signature_bodies: &[],
        doc_wrappers: &[],
        name_parents: &[],
        signature: None,
        decorator_kinds: &[],
        decorator_containers: &[],
        decorator_sibling_owner: None,
        type_wrappers: &[],
        qualified_type_refs: &[],
        simple_type_refs: &[],
        type_query_kind: None,
        type_parameter_kind: None,
        infer_type_kind: None,
        assignment_parents: &[],
        metrics: None,
        bindings: None,
        search_literal_kinds: &[],
        sibling_visibility: SiblingVisibility::None,
    };
}

#[derive(Debug)]
pub(crate) struct CompiledSyntaxGrammar {
    kinds: Vec<Option<CompiledSyntaxKind>>,
    has_value_flow_selectors: bool,
    type_scopes_are_boundaries: bool,
    filter_route_candidates: bool,
    logical_ops: &'static [&'static str],
    string_literals: Option<&'static StringLiteralSpec>,
    raw_tag: Option<CompiledRawTag>,
    call_syntax: &'static [CallSyntax],
    keyword_argument: Option<(&'static str, &'static str)>,
    callee_wrappers: &'static [(&'static str, &'static str)],
    lone_arguments: &'static [&'static str],
    /// Declared assertion, skip, and macro-call syntax of test code.
    pub(crate) test_facts: Option<&'static super::TestFactSpec>,
    /// Declared suppression forms.
    pub(crate) suppressions: Option<&'static super::SuppressionSpec>,
    pub(crate) stub_equality: Option<&'static super::StubEqualitySpec>,
    pub(crate) error_handling: Option<&'static super::ErrorHandlingSpec>,
    pub(crate) value_position: Option<&'static super::ValuePositionSyntax>,
    /// Profile-declared iterator/callback method names whose arguments execute inside a loop.
    pub(crate) loop_callbacks: &'static [&'static str],
}

/// Role of a syntax kind in string literals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StringRole {
    Literal,
    Concat,
    Content,
    Escape,
    Interpolation,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CompiledSyntaxKind {
    declaration: Option<&'static str>,
    declaration_role: Option<DeclarationRole>,
    import_kind: Option<ImportKind>,
    call_form: Option<CallForm>,
    visibility: Option<Visibility>,
    string_role: Option<StringRole>,
    binding_rule: Option<BindingRule>,
    binding_lhs: Option<BindingLhsRule>,
    flags: u64,
}

impl CompiledSyntaxKind {
    pub(super) fn or_flag(&mut self, flag: KindFlag) {
        self.flags |= flag as u64;
    }
    pub(super) fn set_binding_rule(&mut self, rule: BindingRule) {
        self.binding_rule = Some(rule);
    }
    pub(super) fn set_binding_lhs(&mut self, lhs: BindingLhsRule) {
        self.binding_lhs = Some(lhs);
    }
    pub(crate) fn has_flag(self, flag: KindFlag) -> bool {
        self.flags & (flag as u64) != 0
    }
    pub(crate) fn declaration(self) -> Option<&'static str> {
        self.declaration
    }
    pub(crate) fn declaration_role(self) -> Option<DeclarationRole> {
        self.declaration_role
    }
    #[cfg(test)]
    pub(crate) fn import_kind(self) -> Option<ImportKind> {
        self.import_kind
    }
    #[cfg(test)]
    pub(crate) fn call_form(self) -> Option<CallForm> {
        self.call_form
    }
    #[cfg(test)]
    pub(crate) fn visibility(self) -> Option<Visibility> {
        self.visibility
    }
    pub(crate) fn binding_rule(self) -> Option<BindingRule> {
        self.binding_rule
    }
    pub(crate) fn binding_lhs(self) -> Option<BindingLhsRule> {
        self.binding_lhs
    }
    pub(crate) fn is_reference(self) -> bool {
        self.has_flag(KindFlag::Reference)
    }
    pub(crate) fn is_scope(self) -> bool {
        self.has_flag(KindFlag::Scope)
    }
    pub(crate) fn is_import(self) -> bool {
        self.has_flag(KindFlag::Import)
    }
    pub(crate) fn is_member_access(self) -> bool {
        self.has_flag(KindFlag::MemberAccess)
    }
    pub(crate) fn is_comment(self) -> bool {
        self.has_flag(KindFlag::Comment)
    }
    pub(crate) fn is_typed_binding(self) -> bool {
        self.has_flag(KindFlag::TypedBinding)
    }
    pub(crate) fn is_assignment(self) -> bool {
        self.has_flag(KindFlag::Assignment)
    }
    pub(crate) fn is_constructor(self) -> bool {
        self.has_flag(KindFlag::Constructor)
    }
    pub(crate) fn is_member_call(self) -> bool {
        self.has_flag(KindFlag::MemberCall)
    }
    #[cfg(test)]
    pub(crate) fn is_heritage(self) -> bool {
        self.has_flag(KindFlag::Heritage)
    }
    pub(crate) fn is_conditional(self) -> bool {
        self.has_flag(KindFlag::Conditional)
    }
    pub(crate) fn is_mutation(self) -> bool {
        self.has_flag(KindFlag::Mutation)
    }
    pub(crate) fn is_callable_scope(self) -> bool {
        self.is_scope()
            && (matches!(
                self.declaration_role,
                Some(
                    DeclarationRole::Function
                        | DeclarationRole::Method
                        | DeclarationRole::Constructor
                )
            ) || self.has_flag(KindFlag::AnonymousCallableScope))
    }
    pub(crate) fn is_binding_scope(self) -> bool {
        self.is_callable_scope() || self.has_flag(KindFlag::ClassBindingScope)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DelimitedSplitError {
    UnbalancedClose(char),
    UnbalancedOpen,
}

#[derive(Debug, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent tokenizer toggles per call site"
)]
pub(crate) struct DelimitedSplitOptions {
    pub(crate) delimiter: char,
    pub(crate) track_angles: bool,
    pub(crate) track_brackets: bool,
    pub(crate) track_quotes: bool,
    pub(crate) strict: bool,
}

pub(crate) fn split_top_level_delimited<'a>(
    input: &'a str,
    options: DelimitedSplitOptions,
    mut on_piece: impl FnMut(&'a str, bool) -> Result<(), &'static str>,
) -> Result<(), Result<DelimitedSplitError, &'static str>> {
    let mut angle = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut in_quotes = false;
    let mut start = 0usize;
    let close_step = |count: &mut usize, ch: char| -> Result<(), DelimitedSplitError> {
        if options.strict {
            *count = count
                .checked_sub(1)
                .ok_or(DelimitedSplitError::UnbalancedClose(ch))?;
        } else {
            *count = count.saturating_sub(1);
        }
        Ok(())
    };
    for (idx, ch) in input.char_indices() {
        if ch == '"' && options.track_quotes {
            in_quotes = !in_quotes;
            continue;
        }
        if in_quotes {
            continue;
        }
        match ch {
            '<' if options.track_angles => angle += 1,
            '>' if options.track_angles => close_step(&mut angle, ch).map_err(Ok)?,
            '(' => paren += 1,
            ')' => close_step(&mut paren, ch).map_err(Ok)?,
            '[' if options.track_brackets => bracket += 1,
            ']' if options.track_brackets => close_step(&mut bracket, ch).map_err(Ok)?,
            _ if ch == options.delimiter && angle == 0 && paren == 0 && bracket == 0 => {
                on_piece(input[start..idx].trim(), false).map_err(Err)?;
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    if options.strict && (angle != 0 || paren != 0 || bracket != 0) {
        return Err(Ok(DelimitedSplitError::UnbalancedOpen));
    }
    on_piece(input[start..].trim(), true).map_err(Err)
}

impl CompiledSyntaxGrammar {
    pub(crate) fn classify(&self, kind_id: u16) -> Option<CompiledSyntaxKind> {
        self.kinds.get(usize::from(kind_id)).copied().flatten()
    }

    pub(crate) fn has_value_flow_selectors(&self) -> bool {
        self.has_value_flow_selectors
    }

    pub(crate) fn is_scope_boundary(&self, kind_id: u16) -> bool {
        self.classify(kind_id).is_some_and(|k| {
            if self.type_scopes_are_boundaries {
                k.is_scope()
                    && !k.has_flag(KindFlag::ModuleScope)
                    && !k.has_flag(KindFlag::NonBoundaryScope)
            } else {
                k.is_binding_scope()
            }
        })
    }

    pub(crate) fn allows_route_candidate(&self, kind_id: u16) -> bool {
        !self.filter_route_candidates
            || self
                .classify(kind_id)
                .is_some_and(|k| k.has_flag(KindFlag::RouteCandidate))
    }

    pub(crate) fn has_flag(&self, kind_id: u16, flag: KindFlag) -> bool {
        self.classify(kind_id).is_some_and(|k| k.has_flag(flag))
    }

    pub(crate) fn logical_ops(&self) -> &'static [&'static str] {
        self.logical_ops
    }

    /// The string-literal or string-test role of `kind_id`, when the profile declares one.
    pub(crate) fn string_role(&self, kind_id: u16) -> Option<StringRole> {
        self.kinds
            .get(usize::from(kind_id))
            .copied()
            .flatten()
            .and_then(|kind| kind.string_role)
    }

    pub(crate) fn string_literals(&self) -> Option<&'static StringLiteralSpec> {
        self.string_literals
    }

    /// The declared call syntax of the node kind `kind`.
    pub(crate) fn call_syntax(&self, kind: &str) -> Option<&CallSyntax> {
        self.call_syntax.iter().find(|call| call.kind == kind)
    }

    /// The declared keyword-argument kind and name field.
    pub(crate) fn keyword_argument(&self) -> Option<(&'static str, &'static str)> {
        self.keyword_argument
    }

    /// The field holding the callee inside a wrapper node of kind `kind` (`None` for any other kind).
    pub(crate) fn callee_wrapper(&self, kind: &str) -> Option<&'static str> {
        self.callee_wrappers
            .iter()
            .find_map(|(wrapper, field)| (*wrapper == kind).then_some(*field))
    }

    /// Whether `kind` in the argument field is one argument rather than a list.
    pub(crate) fn is_lone_argument(&self, kind: &str) -> bool {
        self.lone_arguments.contains(&kind)
    }

    /// The declared raw template tag.
    pub(crate) fn raw_tag(&self) -> Option<&CompiledRawTag> {
        self.raw_tag.as_ref()
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
struct SyntaxGrammarCacheKey {
    grammar: tree_sitter::Language,
    spec_identity: usize,
}

thread_local! {
    static SYNTAX_GRAMMAR_CACHE: RefCell<HashMap<SyntaxGrammarCacheKey, Arc<CompiledSyntaxGrammar>>> = RefCell::new(HashMap::new());
}

fn set_flag(
    compiled: &mut [Option<CompiledSyntaxKind>],
    kind: &dyn Fn(&str) -> anyhow::Result<u16>,
    names: &[&str],
    flag: KindFlag,
) -> anyhow::Result<()> {
    for name in names {
        compiled[usize::from(kind(name)?)]
            .get_or_insert_default()
            .or_flag(flag);
    }
    Ok(())
}

fn compile_metrics(
    compiled: &mut [Option<CompiledSyntaxKind>],
    kind: &dyn Fn(&str) -> anyhow::Result<u16>,
    m: &MetricsGrammarSpec,
) -> anyhow::Result<()> {
    for (names, flag) in [
        (m.nested_decls, KindFlag::NestedDecl),
        (m.statement_containers, KindFlag::StatementContainer),
        (m.control_clauses, KindFlag::ControlClause),
        (m.ignored_stmts, KindFlag::IgnoredStmt),
        (m.case_headers, KindFlag::CaseHeader),
        (m.branch_and_nest, KindFlag::BranchAndNest),
        (m.loop_kinds, KindFlag::Loop),
        (m.if_branches, KindFlag::IfBranch),
        (m.else_clause.as_slice(), KindFlag::ElseClause),
        (m.elif_clause.as_slice(), KindFlag::ElifClause),
        (m.closures, KindFlag::Closure),
        (m.logical_binary, KindFlag::LogicalBinary),
        (m.labeled_jumps, KindFlag::LabeledJump),
        (m.jump_labels, KindFlag::JumpLabel),
        (m.opaque_paths, KindFlag::OpaquePath),
        (m.call_excludes, KindFlag::CallExclude),
        (m.member_excludes, KindFlag::MemberExclude),
        (m.ident_normalize.as_slice(), KindFlag::IdentNormalize),
        (m.string_skeletons, KindFlag::StringSkeleton),
        (m.number_skeletons, KindFlag::NumberSkeleton),
    ] {
        set_flag(compiled, kind, names, flag)?;
    }
    Ok(())
}

fn compile_bindings(
    compiled: &mut [Option<CompiledSyntaxKind>],
    kind: &dyn Fn(&str) -> anyhow::Result<u16>,
    b: &BindingGrammarSpec,
) -> anyhow::Result<()> {
    for &(name, rule) in b.rules {
        compiled[usize::from(kind(name)?)]
            .get_or_insert_default()
            .set_binding_rule(rule);
    }
    for &(name, lhs) in b.lhs {
        compiled[usize::from(kind(name)?)]
            .get_or_insert_default()
            .set_binding_lhs(lhs);
    }
    set_flag(
        compiled,
        kind,
        b.param_list_children,
        KindFlag::ParamListChild,
    )?;
    set_flag(compiled, kind, b.callable_values, KindFlag::CallableValue)?;
    set_flag(
        compiled,
        kind,
        b.class_binding_scopes,
        KindFlag::ClassBindingScope,
    )?;
    for name in b.callable_scopes {
        let id = kind(name)?;
        let entry = compiled[usize::from(id)].get_or_insert_default();
        anyhow::ensure!(
            entry.is_scope(),
            "SyntaxGrammarSpec callable_scopes kind '{name}' must also appear in scopes"
        );
        entry.or_flag(KindFlag::AnonymousCallableScope);
    }
    Ok(())
}

impl SyntaxGrammarSpec {
    pub(crate) fn compile(
        &self,
        grammar: &tree_sitter::Language,
    ) -> anyhow::Result<CompiledSyntaxGrammar> {
        let kind = |name: &str| -> anyhow::Result<u16> {
            let id = grammar.id_for_node_kind(name, true);
            anyhow::ensure!(
                grammar.node_kind_for_id(id) == Some(name) && grammar.node_kind_is_named(id),
                "SyntaxGrammarSpec names unknown named kind '{name}'"
            );
            Ok(id)
        };
        let mut compiled_kinds = vec![None::<CompiledSyntaxKind>; grammar.node_kind_count()];
        let mut register_decl = |name: &str,
                                 category: &'static str,
                                 role: Option<DeclarationRole>|
         -> anyhow::Result<()> {
            anyhow::ensure!(
                !category.is_empty(),
                "SyntaxGrammarSpec declaration category is empty"
            );
            let compiled = compiled_kinds[usize::from(kind(name)?)].get_or_insert_default();
            anyhow::ensure!(
                compiled.declaration.is_none(),
                "SyntaxGrammarSpec repeats declaration kind '{name}'"
            );
            compiled.declaration = Some(category);
            compiled.declaration_role = role;
            Ok(())
        };
        for (name, category) in self.declarations {
            register_decl(name, category, DeclarationRole::parse(category))?;
        }
        for (name, role) in self.declaration_roles {
            register_decl(name, role.as_str(), Some(*role))?;
        }
        for (names, flag) in [
            (self.references, KindFlag::Reference),
            (self.scopes, KindFlag::Scope),
            (self.imports, KindFlag::Import),
            (self.member_access, KindFlag::MemberAccess),
            (self.comments, KindFlag::Comment),
            (self.typed_bindings, KindFlag::TypedBinding),
            (self.assignments, KindFlag::Assignment),
            (self.constructors, KindFlag::Constructor),
            (self.member_calls, KindFlag::MemberCall),
            (self.heritage, KindFlag::Heritage),
            (self.conditionals, KindFlag::Conditional),
            (self.mutations, KindFlag::Mutation),
            (self.module_scopes, KindFlag::ModuleScope),
            (self.non_boundary_scopes, KindFlag::NonBoundaryScope),
            (
                self.route_candidates.unwrap_or(&[]),
                KindFlag::RouteCandidate,
            ),
            (self.module_export_enter, KindFlag::ModuleExportEnter),
            (self.signature_bodies, KindFlag::SignatureBody),
            (self.doc_wrappers, KindFlag::DocWrapper),
            (self.name_parents, KindFlag::NameParent),
            (self.decorator_kinds, KindFlag::Decorator),
            (self.decorator_containers, KindFlag::DecoratorContainer),
            (
                self.decorator_sibling_owner.as_slice(),
                KindFlag::DecoratorSiblingOwner,
            ),
            (self.type_wrappers, KindFlag::TypeWrapper),
            (self.qualified_type_refs, KindFlag::QualifiedTypeRef),
            (self.simple_type_refs, KindFlag::SimpleTypeRef),
            (self.type_query_kind.as_slice(), KindFlag::TypeQuery),
            (self.type_parameter_kind.as_slice(), KindFlag::TypeParameter),
            (self.infer_type_kind.as_slice(), KindFlag::InferType),
            (self.assignment_parents, KindFlag::AssignmentParent),
            (self.search_literal_kinds, KindFlag::SearchLiteral),
        ] {
            set_flag(&mut compiled_kinds, &kind, names, flag)?;
        }
        for name in self.pattern_wrappers.iter().chain(self.expression_wrappers) {
            kind(name)?;
        }
        if let Some(metrics) = self.metrics {
            compile_metrics(&mut compiled_kinds, &kind, metrics)?;
            for op in metrics.logical_ops {
                let id = grammar.id_for_node_kind(op, false);
                anyhow::ensure!(
                    grammar.node_kind_for_id(id) == Some(op) && !grammar.node_kind_is_named(id),
                    "SyntaxGrammarSpec names unknown anonymous logical operator '{op}'"
                );
            }
        }
        if let Some(bindings) = self.bindings {
            compile_bindings(&mut compiled_kinds, &kind, bindings)?;
        }
        for (name, form) in self.import_forms {
            let compiled = compiled_kinds[usize::from(kind(name)?)].get_or_insert_default();
            compiled.flags |= KindFlag::Import as u64;
            compiled.import_kind = Some(*form);
        }
        for (name, form) in self.call_forms {
            let compiled = compiled_kinds[usize::from(kind(name)?)].get_or_insert_default();
            compiled.flags |= KindFlag::Reference as u64;
            compiled.call_form = Some(*form);
            if *form == CallForm::Constructor {
                compiled.flags |= KindFlag::Constructor as u64;
            } else if *form == CallForm::Member {
                compiled.flags |= KindFlag::MemberCall as u64;
            }
        }
        for call in self.call_syntax {
            kind(call.kind)?;
        }
        let integrity = (self.test_facts.iter().flat_map(|t| t.kinds()))
            .chain(self.suppressions.iter().flat_map(|s| s.kinds()))
            .chain(self.special_case.iter().flat_map(|s| s.kinds()))
            .chain(self.stub_equality.iter().flat_map(|s| s.kinds()))
            .chain(self.error_handling.iter().flat_map(|e| e.kinds()))
            .chain(self.value_position.iter().flat_map(|v| v.kinds()));
        for name in integrity {
            kind(name)?;
        }
        if let Some(vp) = self.value_position {
            vp.validate_fields(grammar)?;
        }
        for (name, visibility) in self.visibility_modifiers {
            let compiled = compiled_kinds[usize::from(kind(name)?)].get_or_insert_default();
            compiled.visibility = Some(*visibility);
        }
        let has_value_flow_selectors = !self.typed_bindings.is_empty()
            || !self.assignments.is_empty()
            || !self.constructors.is_empty()
            || !self.member_calls.is_empty()
            || !self.conditionals.is_empty()
            || self
                .call_forms
                .iter()
                .any(|(_, form)| matches!(form, CallForm::Constructor | CallForm::Member));
        let raw_tag = match self.string_literals {
            Some(literals) => {
                set_flag(
                    &mut compiled_kinds,
                    &kind,
                    literals.kinds,
                    KindFlag::StringSkeleton,
                )?;
                let mut assign_role =
                    |id: u16, role: StringRole, name: &str| -> anyhow::Result<()> {
                        let compiled = compiled_kinds[usize::from(id)].get_or_insert_default();
                        anyhow::ensure!(
                            compiled.string_role.is_none(),
                            "SyntaxGrammarSpec repeats string kind '{name}'"
                        );
                        compiled.string_role = Some(role);
                        Ok(())
                    };
                literals.compile(grammar, &kind, &mut assign_role)?
            }
            None => None,
        };
        Ok(CompiledSyntaxGrammar {
            kinds: compiled_kinds,
            has_value_flow_selectors,
            type_scopes_are_boundaries: self.type_scopes_are_boundaries,
            filter_route_candidates: self.route_candidates.is_some(),
            logical_ops: self.metrics.map_or(&[], |m| m.logical_ops),
            string_literals: self.string_literals,
            raw_tag,
            call_syntax: self.call_syntax,
            keyword_argument: self.keyword_argument,
            callee_wrappers: self.callee_wrappers,
            lone_arguments: self.lone_arguments,
            test_facts: self.test_facts,
            suppressions: self.suppressions,
            stub_equality: self.stub_equality,
            error_handling: self.error_handling,
            value_position: self.value_position,
            loop_callbacks: self.metrics.map_or(&[][..], |m| m.loop_callbacks),
        })
    }

    /// Reuses the immutable kind-id table for this exact static spec and grammar.
    pub(crate) fn compile_cached(
        &'static self,
        grammar: &tree_sitter::Language,
    ) -> anyhow::Result<Arc<CompiledSyntaxGrammar>> {
        let key = SyntaxGrammarCacheKey {
            grammar: grammar.clone(),
            spec_identity: self as *const Self as usize,
        };
        if let Some(compiled) = SYNTAX_GRAMMAR_CACHE.with(|cache| cache.borrow().get(&key).cloned())
        {
            return Ok(compiled);
        }

        let compiled = Arc::new(self.compile(grammar)?);
        Ok(SYNTAX_GRAMMAR_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 128 {
                cache.clear();
            }
            cache.entry(key).or_insert_with(|| compiled.clone()).clone()
        }))
    }
}
