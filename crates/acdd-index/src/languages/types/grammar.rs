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
    };
}

pub(crate) struct CompiledSyntaxGrammar {
    kinds: Vec<Option<CompiledSyntaxKind>>,
    has_value_flow_selectors: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct CompiledSyntaxKind {
    declaration: Option<&'static str>,
    declaration_role: Option<DeclarationRole>,
    import_kind: Option<ImportKind>,
    call_form: Option<CallForm>,
    visibility: Option<Visibility>,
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
        Ok(CompiledSyntaxGrammar {
            kinds: compiled_kinds,
            has_value_flow_selectors,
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
