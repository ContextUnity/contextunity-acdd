use crate::models::string_test_facts::StringTestForm;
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
    /// Statement kinds that are documentation when they hold only a literal.
    pub doc_statements: &'static [&'static str],
    /// Transparent grouping kinds seen through to the literal of a documentation statement.
    pub doc_groups: &'static [&'static str],
    /// Attribute kind and name whose whole subtree is documentation, such as `#[doc = "..."]`.
    pub doc_attribute: Option<(&'static str, &'static str)>,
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
            (self.doc_statements, StringRole::DocStatement),
            (self.doc_groups, StringRole::DocGroup),
            (self.content, StringRole::Content),
            (self.escapes, StringRole::Escape),
            (self.interpolations, StringRole::Interpolation),
        ] {
            for name in names {
                assign(kind(name)?, role, name)?;
            }
        }
        if let Some((attribute, name)) = self.doc_attribute {
            anyhow::ensure!(
                !name.is_empty(),
                "SyntaxGrammarSpec doc attribute name is empty"
            );
            assign(kind(attribute)?, StringRole::DocAttribute(name), attribute)?;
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

/// A profile's string-test calls, comparison operators, and optional match/switch arm form.
#[derive(Clone, Copy, Debug)]
pub struct StringTestSpec {
    /// Call syntax kind of a method call.
    pub call: &'static str,
    /// Field holding the callee of a call.
    pub callee_field: &'static str,
    /// Field holding the argument list of a call.
    pub args_field: &'static str,
    /// Member-access syntax kind of a method callee.
    pub member: &'static str,
    /// Field of the member access holding the method name.
    pub member_name_field: &'static str,
    /// Method names testing the receiver against their first literal argument.
    pub methods: &'static [(&'static str, StringTestForm)],
    /// Comparison syntax kinds whose operator token may test a string against a literal operand.
    pub comparisons: &'static [&'static str],
    /// Operator tokens of string tests.
    pub operators: &'static [(&'static str, StringTestForm)],
    /// Match/switch arm kind and the field holding its pattern; a literal pattern is an equality test.
    pub arm: Option<(&'static str, &'static str)>,
    /// Match/switch kind enclosing an arm and the field holding the tested subject.
    pub arm_subject: Option<(&'static str, &'static str)>,
    /// Error-to-text conversions and error bindings marking tests of rendered error text.
    pub errors: Option<&'static ErrorTextSpec>,
}

impl StringTestSpec {
    fn compile(
        &self,
        grammar: &tree_sitter::Language,
        kind: &dyn Fn(&str) -> anyhow::Result<u16>,
        assign: &mut dyn FnMut(u16, StringRole, &str) -> anyhow::Result<()>,
    ) -> anyhow::Result<CompiledStringTests> {
        let field = |name: &str| field_id(grammar, name);
        assign(kind(self.call)?, StringRole::Call, self.call)?;
        assign(kind(self.member)?, StringRole::Member, self.member)?;
        for name in self.comparisons {
            assign(kind(name)?, StringRole::Comparison, name)?;
        }
        for (name, form) in self.operators {
            let id = anonymous_kind(grammar, name)?;
            assign(id, StringRole::Operator(*form), name)?;
        }
        let arm_pattern = match self.arm {
            Some((arm, pattern)) => {
                assign(kind(arm)?, StringRole::Arm, arm)?;
                Some(field(pattern)?)
            }
            None => None,
        };
        Ok(CompiledStringTests {
            callee: field(self.callee_field)?,
            args: field(self.args_field)?,
            member_name: field(self.member_name_field)?,
            arm_pattern,
            arm_subject: self
                .arm_subject
                .map(|(owner, subject)| Ok::<_, anyhow::Error>((kind(owner)?, field(subject)?)))
                .transpose()?,
            methods: self.methods,
            errors: self
                .errors
                .map(|errors| errors.compile(grammar, kind))
                .transpose()?,
        })
    }
}

/// The id of the anonymous token `name`, failing closed when the grammar has no such token.
fn anonymous_kind(grammar: &tree_sitter::Language, name: &str) -> anyhow::Result<u16> {
    let id = grammar.id_for_node_kind(name, false);
    anyhow::ensure!(
        grammar.node_kind_for_id(id) == Some(name) && !grammar.node_kind_is_named(id),
        "SyntaxGrammarSpec names unknown anonymous token '{name}'"
    );
    Ok(id)
}

fn field_id(grammar: &tree_sitter::Language, name: &str) -> anyhow::Result<u16> {
    grammar
        .field_id_for_name(name)
        .map(std::num::NonZeroU16::get)
        .ok_or_else(|| anyhow::anyhow!("SyntaxGrammarSpec names unknown field '{name}'"))
}

/// A syntax form binding an error value to a name, such as `catch (e)` or `except E as e`.
#[derive(Clone, Copy, Debug)]
pub struct ErrorBindingSpec {
    /// Syntax kind of the binding form.
    pub kind: &'static str,
    /// Syntax kind the form must sit in, when the form alone is not specific to errors.
    pub parent: Option<&'static str>,
    /// Field and text the form must carry, such as the `Err` constructor of a pattern.
    pub tag: Option<(&'static str, &'static str)>,
    /// Syntax kind of the bound name.
    pub name_kind: &'static str,
    /// Anonymous token directly before the bound name.
    pub after: &'static str,
}

/// A profile's error-to-text conversions and error-binding forms; a string test whose receiver renders a bound
/// error as text is marked as testing error text.
#[derive(Clone, Copy, Debug)]
pub struct ErrorTextSpec {
    /// Syntax kind of a bare name.
    pub name_kind: &'static str,
    /// Transparent grouping kinds, such as a parenthesized expression, seen through to the rendered error.
    pub groups: &'static [&'static str],
    /// Forms binding an error value.
    pub bindings: &'static [ErrorBindingSpec],
    /// Method names rendering their receiver as text: `error.to_string()`.
    pub methods: &'static [&'static str],
    /// Function names rendering their first argument as text: `str(error)`.
    pub functions: &'static [&'static str],
    /// Property names holding the text of their receiver: `error.message`.
    pub properties: &'static [&'static str],
}

impl ErrorTextSpec {
    fn compile(
        &'static self,
        grammar: &tree_sitter::Language,
        kind: &dyn Fn(&str) -> anyhow::Result<u16>,
    ) -> anyhow::Result<CompiledErrorText> {
        let bindings = self.bindings.iter().map(|binding| {
            let tag = binding
                .tag
                .map(|(field, text)| Ok::<_, anyhow::Error>((field_id(grammar, field)?, text)))
                .transpose()?;
            Ok(CompiledErrorBinding {
                kind: kind(binding.kind)?,
                parent: binding.parent.map(kind).transpose()?,
                tag,
                name: kind(binding.name_kind)?,
                after: anonymous_kind(grammar, binding.after)?,
            })
        });
        let groups = self.groups.iter().map(|group| kind(group));
        Ok(CompiledErrorText {
            name: kind(self.name_kind)?,
            groups: groups.collect::<anyhow::Result<_>>()?,
            bindings: bindings.collect::<anyhow::Result<_>>()?,
            spec: self,
        })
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
    /// String-test forms recorded as per-callable string-test facts.
    pub string_tests: Option<&'static StringTestSpec>,
    /// Syntax tokens (path separators, attribute openers) that a literal in shared code must not repeat.
    pub syntax_tokens: &'static [&'static str],
}

impl SyntaxGrammarSpec {
    /// Empty declarative grammar spec suitable for struct update syntax in `static` items.
    pub const DEFAULT: Self = Self {
        declarations: &[],
        declaration_roles: &[],
        references: &[],
        call_forms: &[],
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
        string_tests: None,
        syntax_tokens: &[],
    };
}

pub(crate) struct CompiledSyntaxGrammar {
    kinds: Vec<Option<CompiledSyntaxKind>>,
    has_value_flow_selectors: bool,
    string_literals: Option<&'static StringLiteralSpec>,
    raw_tag: Option<CompiledRawTag>,
    string_tests: Option<CompiledStringTests>,
}

/// [`ErrorTextSpec`] with validated kind and field ids.
pub(crate) struct CompiledErrorText {
    pub(crate) name: u16,
    pub(crate) groups: Vec<u16>,
    pub(crate) bindings: Vec<CompiledErrorBinding>,
    pub(crate) spec: &'static ErrorTextSpec,
}

pub(crate) struct CompiledErrorBinding {
    pub(crate) kind: u16,
    pub(crate) parent: Option<u16>,
    pub(crate) tag: Option<(u16, &'static str)>,
    pub(crate) name: u16,
    pub(crate) after: u16,
}

/// Role of a syntax kind in string literals and string tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StringRole {
    Literal,
    Concat,
    DocStatement,
    DocGroup,
    DocAttribute(&'static str),
    Content,
    Escape,
    Interpolation,
    Call,
    Member,
    Comparison,
    Operator(StringTestForm),
    Arm,
}

/// [`StringTestSpec`] with validated field ids.
pub(crate) struct CompiledStringTests {
    pub(crate) callee: u16,
    pub(crate) args: u16,
    pub(crate) member_name: u16,
    pub(crate) arm_pattern: Option<u16>,
    pub(crate) arm_subject: Option<(u16, u16)>,
    pub(crate) methods: &'static [(&'static str, StringTestForm)],
    pub(crate) errors: Option<CompiledErrorText>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct CompiledSyntaxKind {
    declaration: Option<&'static str>,
    declaration_role: Option<DeclarationRole>,
    import_kind: Option<ImportKind>,
    call_form: Option<CallForm>,
    visibility: Option<Visibility>,
    string_role: Option<StringRole>,
    flags: u16,
}

impl CompiledSyntaxKind {
    const REFERENCE: u16 = 1 << 0;
    const SCOPE: u16 = 1 << 1;
    const IMPORT: u16 = 1 << 2;
    const MEMBER_ACCESS: u16 = 1 << 3;
    const COMMENT: u16 = 1 << 4;
    const TYPED_BINDING: u16 = 1 << 5;
    const CONSTRUCTOR: u16 = 1 << 6;
    const MEMBER_CALL: u16 = 1 << 7;
    const HERITAGE: u16 = 1 << 8;
    const CONDITIONAL: u16 = 1 << 9;
    const ASSIGNMENT: u16 = 1 << 10;
    const MUTATION: u16 = 1 << 11;

    fn has(self, flag: u16) -> bool {
        self.flags & flag != 0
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

    pub(crate) fn is_reference(self) -> bool {
        self.has(Self::REFERENCE)
    }

    pub(crate) fn is_scope(self) -> bool {
        self.has(Self::SCOPE)
    }

    pub(crate) fn is_import(self) -> bool {
        self.has(Self::IMPORT)
    }

    pub(crate) fn is_member_access(self) -> bool {
        self.has(Self::MEMBER_ACCESS)
    }

    pub(crate) fn is_comment(self) -> bool {
        self.has(Self::COMMENT)
    }

    pub(crate) fn is_typed_binding(self) -> bool {
        self.has(Self::TYPED_BINDING)
    }

    pub(crate) fn is_assignment(self) -> bool {
        self.has(Self::ASSIGNMENT)
    }

    pub(crate) fn is_constructor(self) -> bool {
        self.has(Self::CONSTRUCTOR)
    }

    pub(crate) fn is_member_call(self) -> bool {
        self.has(Self::MEMBER_CALL)
    }

    #[cfg(test)]
    pub(crate) fn is_heritage(self) -> bool {
        self.has(Self::HERITAGE)
    }

    pub(crate) fn is_conditional(self) -> bool {
        self.has(Self::CONDITIONAL)
    }

    pub(crate) fn is_mutation(self) -> bool {
        self.has(Self::MUTATION)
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

    /// The declared raw template tag.
    pub(crate) fn raw_tag(&self) -> Option<&CompiledRawTag> {
        self.raw_tag.as_ref()
    }

    pub(crate) fn string_tests(&self) -> Option<&CompiledStringTests> {
        self.string_tests.as_ref()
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
            (self.references, CompiledSyntaxKind::REFERENCE),
            (self.scopes, CompiledSyntaxKind::SCOPE),
            (self.imports, CompiledSyntaxKind::IMPORT),
            (self.member_access, CompiledSyntaxKind::MEMBER_ACCESS),
            (self.comments, CompiledSyntaxKind::COMMENT),
            (self.typed_bindings, CompiledSyntaxKind::TYPED_BINDING),
            (self.assignments, CompiledSyntaxKind::ASSIGNMENT),
            (self.constructors, CompiledSyntaxKind::CONSTRUCTOR),
            (self.member_calls, CompiledSyntaxKind::MEMBER_CALL),
            (self.heritage, CompiledSyntaxKind::HERITAGE),
            (self.conditionals, CompiledSyntaxKind::CONDITIONAL),
            (self.mutations, CompiledSyntaxKind::MUTATION),
        ] {
            for name in names {
                compiled_kinds[usize::from(kind(name)?)]
                    .get_or_insert_default()
                    .flags |= flag;
            }
        }
        for (name, form) in self.import_forms {
            let compiled = compiled_kinds[usize::from(kind(name)?)].get_or_insert_default();
            compiled.flags |= CompiledSyntaxKind::IMPORT;
            compiled.import_kind = Some(*form);
        }
        for (name, form) in self.call_forms {
            let compiled = compiled_kinds[usize::from(kind(name)?)].get_or_insert_default();
            compiled.flags |= CompiledSyntaxKind::REFERENCE;
            compiled.call_form = Some(*form);
            if *form == CallForm::Constructor {
                compiled.flags |= CompiledSyntaxKind::CONSTRUCTOR;
            } else if *form == CallForm::Member {
                compiled.flags |= CompiledSyntaxKind::MEMBER_CALL;
            }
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
        let mut assign_role = |id: u16, role: StringRole, name: &str| -> anyhow::Result<()> {
            let compiled = compiled_kinds[usize::from(id)].get_or_insert_default();
            anyhow::ensure!(
                compiled.string_role.is_none(),
                "SyntaxGrammarSpec repeats string kind '{name}'"
            );
            compiled.string_role = Some(role);
            Ok(())
        };
        let raw_tag = match self.string_literals {
            Some(literals) => literals.compile(grammar, &kind, &mut assign_role)?,
            None => None,
        };
        anyhow::ensure!(
            self.string_tests.is_none() || self.string_literals.is_some(),
            "SyntaxGrammarSpec declares string tests without string literals"
        );
        let string_tests = self
            .string_tests
            .map(|tests| tests.compile(grammar, &kind, &mut assign_role))
            .transpose()?;
        Ok(CompiledSyntaxGrammar {
            kinds: compiled_kinds,
            has_value_flow_selectors,
            string_literals: self.string_literals,
            raw_tag,
            string_tests,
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
