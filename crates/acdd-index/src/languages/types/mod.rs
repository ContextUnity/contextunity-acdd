use crate::ast::syntax::{bounded_expression, field, text};
use crate::models::{Facts, Reference};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};
pub(crate) use tree_sitter::Node as Syntax;
mod grammar;
mod signature_facts;
mod syntax_roles;
pub use grammar::*;
pub use signature_facts::{Pick, SignatureSpec};
pub(crate) use signature_facts::{SectionMarks, SignatureFacts};
pub(crate) use syntax_roles::KindFlag;
pub use syntax_roles::{BindingGrammarSpec, BindingLhsRule, BindingRule, MetricsGrammarSpec};
mod integrity_facts;
mod path_any;
mod path_syntax;
mod relative_roots;
mod root_files;
mod type_syntax;
pub use integrity_facts::*;
pub use path_any::{
    dotted_any, head_any, last_any, path_separators, split_last_any, syntax_for_file,
    syntax_for_language,
};
pub use relative_roots::{token_relative_any, token_relative_globs};
pub use root_files::{is_root_file, root_file_stems};
pub use type_syntax::{RelativeRoot, TypeSyntax};
pub(crate) use type_syntax::{DOTTED, MAX_VALUE_FLOW_TYPE_DEPTH, NO_PATH};

/// Supported language ecosystems for modular dependency manifest parsing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Ecosystem {
    Rust,
    JavaScript,
    Python,
    Go,
    Jvm,
    Php,
    CSharp,
    Ruby,
    CCpp,
}

impl Ecosystem {
    /// Resolves a canonical `LanguageFamily` name into its governing `Ecosystem`.
    pub(crate) fn from_family(family: &str) -> Option<Self> {
        match family {
            "rust" => Some(Self::Rust),
            "javascript" => Some(Self::JavaScript),
            "python" => Some(Self::Python),
            "go" => Some(Self::Go),
            "java" | "kotlin" => Some(Self::Jvm),
            "php" => Some(Self::Php),
            "csharp" => Some(Self::CSharp),
            "ruby" => Some(Self::Ruby),
            "c" | "cpp" => Some(Self::CCpp),
            _ => None,
        }
    }

    /// Returns all `LanguageFamily` identities governed by this ecosystem's manifests.
    pub(crate) const fn families(self) -> &'static [LanguageFamily] {
        match self {
            Self::Rust => &[LanguageFamily("rust")],
            Self::JavaScript => &[LanguageFamily("javascript")],
            Self::Python => &[LanguageFamily("python")],
            Self::Go => &[LanguageFamily("go")],
            Self::Jvm => &[LanguageFamily("java"), LanguageFamily("kotlin")],
            Self::Php => &[LanguageFamily("php")],
            Self::CSharp => &[LanguageFamily("csharp")],
            Self::Ruby => &[LanguageFamily("ruby")],
            Self::CCpp => &[LanguageFamily("c"), LanguageFamily("cpp")],
        }
    }
}

fn profile_available(id: &str) -> bool {
    let provider = if id == "javascript" { "typescript" } else { id };
    matches!(
        provider,
        "bash"
            | "c"
            | "cpp"
            | "csharp"
            | "css"
            | "go"
            | "html"
            | "java"
            | "json"
            | "kotlin"
            | "php"
            | "proto"
            | "python"
            | "ruby"
            | "rust"
            | "sql"
            | "toml"
            | "typescript"
            | "vue"
            | "yaml"
    )
}

impl LanguageFamily {
    /// Import family of a known language profile id, compiled or not.
    pub(crate) fn of_language(id: &str) -> Option<Self> {
        if !profile_available(id) {
            return None;
        }
        Some(match id {
            "html" | "vue" | "javascript" | "typescript" => LanguageFamily("javascript"),
            "cpp" => LanguageFamily("cpp"),
            "c" => LanguageFamily("c"),
            "bash" => LanguageFamily("bash"),
            "csharp" => LanguageFamily("csharp"),
            "css" => LanguageFamily("css"),
            "go" => LanguageFamily("go"),
            "java" => LanguageFamily("java"),
            "json" => LanguageFamily("json"),
            "kotlin" => LanguageFamily("kotlin"),
            "php" => LanguageFamily("php"),
            "proto" => LanguageFamily("proto"),
            "python" => LanguageFamily("python"),
            "ruby" => LanguageFamily("ruby"),
            "rust" => LanguageFamily("rust"),
            "sql" => LanguageFamily("sql"),
            "toml" => LanguageFamily("toml"),
            "yaml" => LanguageFamily("yaml"),
            _ => return None,
        })
    }

    /// Families of the language profiles compiled into this build.
    pub(crate) fn compiled() -> impl Iterator<Item = &'static str> {
        let candidates: &[Option<&'static str>] = &[
            #[cfg(feature = "lang-bash")]
            Some("bash"),
            #[cfg(feature = "lang-c")]
            Some("c"),
            #[cfg(feature = "lang-cpp")]
            Some("cpp"),
            #[cfg(feature = "lang-csharp")]
            Some("csharp"),
            #[cfg(feature = "lang-css")]
            Some("css"),
            #[cfg(feature = "lang-go")]
            Some("go"),
            #[cfg(feature = "lang-java")]
            Some("java"),
            #[cfg(feature = "lang-json")]
            Some("json"),
            #[cfg(feature = "lang-kotlin")]
            Some("kotlin"),
            #[cfg(feature = "lang-php")]
            Some("php"),
            #[cfg(feature = "lang-proto")]
            Some("proto"),
            #[cfg(feature = "lang-python")]
            Some("python"),
            #[cfg(feature = "lang-ruby")]
            Some("ruby"),
            #[cfg(feature = "lang-rust")]
            Some("rust"),
            Some("sql"),
            #[cfg(feature = "lang-toml")]
            Some("toml"),
            #[cfg(any(
                feature = "lang-typescript",
                feature = "lang-html",
                feature = "lang-vue"
            ))]
            Some("javascript"),
            #[cfg(feature = "lang-yaml")]
            Some("yaml"),
        ];
        candidates.iter().copied().flatten()
    }
}

struct ThreadLocalParsers {
    builtin: [Vec<tree_sitter::Parser>; 6],
    other: HashMap<&'static str, Vec<tree_sitter::Parser>>,
}

impl ThreadLocalParsers {
    fn new() -> Self {
        Self {
            builtin: std::array::from_fn(|_| Vec::new()),
            other: HashMap::new(),
        }
    }

    fn builtin_index(key: &str) -> Option<usize> {
        Some(match key {
            "python" => 0,
            "rust" => 1,
            "html" => 2,
            "javascript" => 3,
            "typescript-tsx" => 4,
            "typescript" => 5,
            _ => return None,
        })
    }

    fn take(&mut self, key: &'static str) -> Option<tree_sitter::Parser> {
        if let Some(index) = Self::builtin_index(key) {
            self.builtin[index].pop()
        } else {
            self.other.get_mut(key).and_then(Vec::pop)
        }
    }

    fn give_back(&mut self, key: &'static str, parser: tree_sitter::Parser) {
        if let Some(index) = Self::builtin_index(key) {
            self.builtin[index].push(parser);
        } else {
            self.other.entry(key).or_default().push(parser);
        }
    }
}

thread_local! {
    static THREAD_LOCAL_PARSERS: RefCell<ThreadLocalParsers> =
        RefCell::new(ThreadLocalParsers::new());
}

/// Executes a closure with a warm, thread-local Tree-sitter parser configured for the grammar.
pub(crate) fn with_warm_parser<R>(
    lang_key: &'static str,
    grammar: tree_sitter::Language,
    f: impl FnOnce(&mut tree_sitter::Parser) -> R,
) -> anyhow::Result<R> {
    let parser = THREAD_LOCAL_PARSERS.with(|cell| -> anyhow::Result<tree_sitter::Parser> {
        let mut pool = cell.borrow_mut();
        let mut p = pool
            .take(lang_key)
            .map_or_else(tree_sitter::Parser::new, |mut p| {
                p.reset();
                p
            });
        p.set_language(&grammar)?;
        Ok(p)
    })?;

    struct ReturnGuard {
        lang_key: &'static str,
        parser: Option<tree_sitter::Parser>,
    }
    impl Drop for ReturnGuard {
        fn drop(&mut self) {
            if let Some(p) = self.parser.take() {
                THREAD_LOCAL_PARSERS.with(|cell| {
                    if let Ok(mut pool) = cell.try_borrow_mut() {
                        pool.give_back(self.lang_key, p);
                    }
                });
            }
        }
    }

    let mut guard = ReturnGuard {
        lang_key,
        parser: Some(parser),
    };

    Ok(f(guard.parser.as_mut().expect("parser present")))
}

pub(crate) fn source_start(node: Syntax<'_>) -> crate::semantic::types::primitives::SourcePosition {
    let position = node.start_position();
    crate::semantic::types::primitives::SourcePosition {
        line: position.row + 1,
        column: position.column,
    }
}

pub(crate) fn source_end(node: Syntax<'_>) -> crate::semantic::types::primitives::SourcePosition {
    let position = node.end_position();
    crate::semantic::types::primitives::SourcePosition {
        line: position.row + 1,
        column: position.column,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
/// Import namespace shared by language profiles that can resolve one another.
pub struct LanguageFamily(pub &'static str);

/// Normalized module namespace and import interpretation for the linker.
pub struct ImportPath {
    /// Canonical namespace used for module lookup.
    pub namespace: String,
    /// Whether the import is relative to its owning module.
    pub relative: bool,
    /// Whether the namespace includes an imported symbol suffix.
    pub symbol_path: bool,
}
impl ImportPath {
    /// Creates an absolute module import with no symbol suffix.
    pub fn absolute(namespace: String) -> Self {
        Self {
            namespace,
            relative: false,
            symbol_path: false,
        }
    }

    /// Creates a symbol-path import of `module`.
    #[cfg(any(feature = "lang-java", feature = "lang-kotlin"))]
    pub(crate) fn symbol(module: &str) -> Self {
        Self {
            namespace: module.to_owned(),
            relative: false,
            symbol_path: true,
        }
    }

    /// Creates a relative import of the file `target` as seen from `owner`.
    #[cfg(any(feature = "lang-bash", feature = "lang-css", feature = "lang-json"))]
    pub(crate) fn relative_file(owner: &str, target: &str) -> Option<Self> {
        Some(Self {
            namespace: relative_namespace(owner, module_stem(target))?,
            relative: true,
            symbol_path: false,
        })
    }

    /// Interprets `module` as an import rooted at the workspace crate named `crate_name`.
    pub fn root_crate_import(crate_name: &str, module: &str) -> Option<Self> {
        let (head, tail) = module.split_once("::").unwrap_or((module, ""));
        if head != crate_name {
            return None;
        }
        Some(Self {
            namespace: if tail.is_empty() || tail == "*" {
                "src".into()
            } else {
                format!("src.{}", tail.replace("::", "."))
            },
            relative: true,
            symbol_path: true,
        })
    }
}

/// Typed per-file extraction state for Python profiles.
#[derive(Default)]
pub struct PythonFileState {
    /// Whether the file mentions `TYPE_CHECKING` and needs `if TYPE_CHECKING:` ancestor checks.
    pub has_type_checking: bool,
    /// Module-level `TYPE_CHECKING` alias imports and subsequent rebindings.
    pub type_checking_aliases: HashMap<String, Vec<(usize, bool)>>,
}

/// Typed per-file extraction state for TypeScript and JavaScript profiles.
#[derive(Default)]
pub struct TypeScriptFileState {
    /// Names exported as defaults.
    pub default_exports: HashSet<String>,
    /// Local bindings imported from `node:test` or configured test runners as executable test cases.
    pub test_case_imports: HashSet<String>,
    /// Local bindings imported from `node:test` as test fixtures.
    pub test_fixture_imports: HashSet<String>,
    /// Scope identifiers where a local binding shadows CommonJS `require`.
    pub shadowed_require_scopes: Arc<HashSet<usize>>,
    /// Scope identifiers where a source binding shadows the standard Array type.
    pub shadowed_array_type_scopes: Arc<HashSet<usize>>,
    /// Lexical scopes where a binding or assignment masks a DOM global.
    pub shadowed_dom_global_scopes: Arc<HashMap<usize, HashSet<String>>>,
    /// Exact DOM receiver parameter annotations indexed by function syntax node.
    pub dom_listener_receivers: Arc<HashMap<usize, HashMap<String, String>>>,
    /// Direct class field DOM annotations; duplicate or unknown fields have no type.
    pub dom_listener_class_fields: Arc<HashMap<usize, HashMap<String, Option<String>>>>,
    /// Source positions of lexical receiver writes within each enclosing scope.
    pub dom_listener_local_writes: Arc<HashMap<usize, HashMap<String, Vec<usize>>>>,
    /// Exact direct lexical declarations used to bound DOM receiver factory flow.
    pub dom_listener_local_declarations:
        Arc<HashMap<usize, HashMap<String, DomListenerLocalDeclaration>>>,
    /// Parameter and catch bindings that shadow DOM receiver names in their scope.
    pub dom_listener_parameter_bindings: Arc<HashMap<usize, HashSet<String>>>,
    /// Function scopes and names whose parameters are reassigned or rebound.
    pub rebound_function_parameters: Arc<HashMap<usize, HashSet<String>>>,
    /// Object literals that own the callables they declare, by syntax node.
    pub value_namespaces: Arc<HashSet<usize>>,
}

/// Typed per-file extraction state for Rust profiles.
#[derive(Default)]
pub struct RustFileState {
    /// File-declared and imported function names available as function values.
    pub declared_callables: HashSet<String>,
}

/// Typed language-owned extraction state stored on [`FileContext`].
#[derive(Default)]
pub enum LanguageFileState {
    /// Profile requires no language-specific per-file state.
    #[default]
    None,
    /// Python-specific per-file extraction state.
    Python(PythonFileState),
    /// Rust-specific per-file extraction state.
    Rust(RustFileState),
    /// TypeScript/JavaScript-specific per-file extraction state.
    TypeScript(TypeScriptFileState),
}

impl LanguageFileState {
    /// Borrows Python state when active.
    pub fn python(&self) -> Option<&PythonFileState> {
        match self {
            Self::Python(state) => Some(state),
            _ => None,
        }
    }

    /// Borrows Rust state when active.
    pub fn rust(&self) -> Option<&RustFileState> {
        match self {
            Self::Rust(state) => Some(state),
            _ => None,
        }
    }

    /// Borrows TypeScript/JavaScript state when active.
    pub fn typescript(&self) -> Option<&TypeScriptFileState> {
        match self {
            Self::TypeScript(state) => Some(state),
            _ => None,
        }
    }

    /// Ensures and mutably borrows TypeScript/JavaScript state.
    pub fn typescript_mut(&mut self) -> &mut TypeScriptFileState {
        if !matches!(self, Self::TypeScript(_)) {
            *self = Self::TypeScript(TypeScriptFileState::default());
        }
        match self {
            Self::TypeScript(state) => state,
            _ => unreachable!(),
        }
    }
}

#[derive(Clone, Debug, Default)]
/// A bounded expression shape retained for DOM listener receiver inference.
pub enum DomListenerReceiverExpression {
    /// An identifier read at a source position.
    Identifier {
        /// Identifier spelling.
        name: String,
        /// Byte offset of the identifier read.
        position: usize,
    },
    /// A field on lexical `this`.
    ThisField {
        /// Field spelling.
        name: String,
        /// Syntax identifier of the containing class.
        class_scope: usize,
        /// Whether the containing method is static.
        static_method: bool,
    },
    /// A call to a member on a recursively described receiver.
    MemberCall {
        /// Receiver expression for the member call.
        receiver: Box<DomListenerReceiverExpression>,
        /// Member spelling.
        method: String,
        /// Exact type argument spellings, if supplied.
        type_arguments: Vec<String>,
        /// Whether the call has one or more explicit arguments.
        has_arguments: bool,
    },
    /// A parenthesized receiver expression.
    Parenthesized(Box<DomListenerReceiverExpression>),
    /// Any syntax outside the bounded receiver expression grammar.
    #[default]
    Unsupported,
}

#[derive(Clone, Debug, Default)]
/// A lexical binding summary used by DOM listener receiver inference.
pub struct DomListenerLocalDeclaration {
    /// Number of same-name declarations in the lexical block.
    pub declaration_count: usize,
    /// Whether the unique declaration uses `const`.
    pub is_const: bool,
    /// End byte of the declaration statement.
    pub statement_end: usize,
    /// Bounded initializer shape for the unique declaration, when present.
    pub initializer: Option<DomListenerReceiverExpression>,
    /// Ancestor scope identifiers at the declaration site.
    pub scope_chain: Arc<Vec<usize>>,
}

#[derive(serde::Serialize)]
/// Export that refers to another module or member and resolves during linking.
pub struct LazyExport {
    /// Exported name in the current module.
    pub name: String,
    /// Module that supplies the binding.
    pub module: String,
    /// Named member, or the module itself when absent.
    pub member: Option<String>,
    /// Whether the module path is relative to the current module.
    pub relative_to_module: bool,
}

#[derive(Default)]
/// Compact semantic metadata projected into an indexed symbol.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent syntax facts per symbol"
)]
pub struct SymbolMetadata {
    /// Extracted return type expression, when annotated or inferred by syntax rules.
    pub return_type: Option<crate::semantic::types::primitives::TypeExpr>,
    /// Return annotation as declared, without the grammar's introducer or forward-reference quotes.
    pub return_annotation: Option<String>,
    /// Parameter annotations keyed by parameter identifier.
    pub param_types: BTreeMap<String, String>,
    /// Ordered parameter identifiers excluding the receiver; empty when the language has none.
    pub params: Vec<String>,
    /// Identifiers the parameters bind, read from the AST (never property keys or default values); empty when
    /// the profile publishes none.
    pub param_bindings: Vec<String>,
    /// Explicit receiver parameter identifier (such as `self` or `cls`).
    pub receiver_name: Option<String>,
    /// Normalized decorator or attribute expressions attached to the symbol.
    pub decorators: Vec<String>,
    /// Serialized base-class or interface list declared on a nominal type.
    pub bases: Option<String>,
    /// Target type name for external or out-of-line receiver methods.
    pub receiver: Option<String>,
    /// Optional manifest provenance for rule-caused object ownership.
    pub object_ownership: Option<crate::semantic::types::framework_facts::ObjectOwnershipFact>,
    /// Normalized type annotation carried by a receiver or `impl` target.
    pub receiver_type: Option<String>,
    /// Marks callable items extracted as receiver-bound methods.
    pub is_method: Option<bool>,
    /// Marks members declared static or associated rather than instance-bound.
    pub is_static: Option<bool>,
    /// Marks default-exported JavaScript, TypeScript, or Vue declarations.
    pub default_export: bool,
    /// Marks asynchronous functions or methods.
    pub is_async: bool,
    /// Marks declaration-only overload signatures paired with an implementation.
    pub is_overload: bool,
    /// Marks declaration-only stubs (such as `.pyi` or `.d.ts` entries).
    pub is_stub: bool,
    /// Whether a declaration is guarded by source control flow in its owner scope.
    pub is_conditional: bool,
    /// Whether the declaration is public under this language's visibility rules.
    pub is_public: Option<bool>,
    /// Normalized restricted-visibility scope (such as Rust `pub(crate)` -> `crate`), when declared.
    pub restricted_visibility: Option<String>,
}

impl SymbolMetadata {
    /// Metadata for declarations of a language with no visibility model: everything is exported.
    pub fn exported() -> Self {
        Self {
            is_public: Some(true),
            ..Self::default()
        }
    }
}

/// Borrowed syntax and source context passed to extraction hooks.
#[derive(Clone, Copy)]
pub struct SyntaxContext<'a, 'tree> {
    /// Current tree-sitter CST node being inspected.
    pub node: Syntax<'tree>,
    /// Full source text of the indexed file.
    pub source: &'a str,
    /// Owning enclosing symbol identifier or qualified scope name.
    pub owner: &'a str,
    /// Byte offset applied to extracted source coordinates.
    pub offset: usize,
    /// Borrowed typed per-language file state.
    pub file_state: &'a LanguageFileState,
    pub(crate) node_kind: Option<&'static str>,
    pub(crate) ancestors: Option<&'a [Syntax<'tree>]>,
    pub(crate) owner_receiver: Option<&'a str>,
    pub(crate) syntax: Option<&'a grammar::CompiledSyntaxGrammar>,
}
impl<'a, 'tree> SyntaxContext<'a, 'tree> {
    #[inline]
    pub(crate) fn new(
        node: Syntax<'tree>,
        source: &'a str,
        owner: &'a str,
        offset: usize,
        file_state: &'a LanguageFileState,
    ) -> Self {
        Self {
            node,
            source,
            owner,
            offset,
            file_state,
            node_kind: None,
            ancestors: None,
            owner_receiver: None,
            syntax: None,
        }
    }

    #[inline]
    pub(crate) fn with_traversal(
        node: Syntax<'tree>,
        source: &'a str,
        owner: &'a str,
        offset: usize,
        file_state: &'a LanguageFileState,
        node_kind: &'static str,
        ancestors: &'a [Syntax<'tree>],
    ) -> Self {
        Self {
            node_kind: Some(node_kind),
            ancestors: Some(ancestors),
            ..Self::new(node, source, owner, offset, file_state)
        }
    }

    #[inline]
    pub(crate) fn with_owner_receiver(mut self, owner_receiver: Option<&'a str>) -> Self {
        self.owner_receiver = owner_receiver;
        self
    }

    #[inline]
    pub(crate) fn with_syntax(
        mut self,
        syntax: Option<&'a grammar::CompiledSyntaxGrammar>,
    ) -> Self {
        self.syntax = syntax;
        self
    }

    #[inline]
    pub(crate) fn kind(&self) -> &'static str {
        self.node_kind.unwrap_or_else(|| self.node.kind())
    }

    #[inline]
    pub(crate) fn ancestor(&self, depth: usize) -> Option<Syntax<'tree>> {
        if depth == 0 {
            return Some(self.node);
        }
        match self.ancestors {
            Some(ancestors) => ancestors
                .len()
                .checked_sub(depth)
                .and_then(|idx| ancestors.get(idx).copied()),
            None => {
                let mut cur = Some(self.node);
                for _ in 0..depth {
                    cur = cur?.parent();
                }
                cur
            }
        }
    }

    #[inline]
    pub(crate) fn parent(&self) -> Option<Syntax<'tree>> {
        self.ancestor(1)
    }

    /// Returns the one-based source line after applying the file offset.
    pub fn line(&self) -> usize {
        self.node.start_position().row + self.offset + 1
    }
    /// Appends an import reference at this syntax node to the file facts.
    pub fn import(
        &self,
        facts: &mut Facts,
        expression: String,
        alias: Option<String>,
        module: Option<String>,
    ) {
        facts.push_reference(Reference {
            source: self.owner.into(),
            dynamic: false,
            expression,
            kind: "imports".into(),
            line: self.line(),
            column: self.node.start_position().column,
            alias,
            module,
            receiver_hint: None,
        });
    }

    #[cfg(any(
        feature = "lang-bash",
        feature = "lang-cpp",
        feature = "lang-csharp",
        feature = "lang-css",
        feature = "lang-java",
        feature = "lang-json",
        feature = "lang-kotlin",
        feature = "lang-php",
        feature = "lang-ruby"
    ))]
    fn push_reference(&self, facts: &mut Facts, kind: &str, expression: String, dynamic: bool) {
        facts.push_reference(Reference {
            source: self.owner.into(),
            expression,
            kind: kind.into(),
            line: self.line(),
            column: self.node.start_position().column,
            alias: None,
            module: None,
            dynamic,
            receiver_hint: None,
        });
    }

    /// Appends a static `references` reference to `expression`.
    #[cfg(any(feature = "lang-css", feature = "lang-json"))]
    pub(crate) fn static_reference(&self, facts: &mut Facts, expression: &str) {
        self.push_reference(facts, "references", expression.to_owned(), false);
    }

    /// Appends a bounded `calls` reference with the caller-decided dynamism.
    #[cfg(any(
        feature = "lang-bash",
        feature = "lang-cpp",
        feature = "lang-csharp",
        feature = "lang-java",
        feature = "lang-kotlin",
        feature = "lang-php",
        feature = "lang-ruby"
    ))]
    pub(crate) fn raw_call_reference(&self, facts: &mut Facts, expression: &str, dynamic: bool) {
        self.push_reference(facts, "calls", bounded_expression(expression), dynamic);
    }

    /// Appends a `calls` reference, marking non-identifier callees dynamic.
    #[cfg(any(
        feature = "lang-cpp",
        feature = "lang-csharp",
        feature = "lang-java",
        feature = "lang-kotlin",
        feature = "lang-php",
        feature = "lang-ruby"
    ))]
    pub(crate) fn call_reference(&self, facts: &mut Facts, expression: &str, dynamic: bool) {
        let is_dynamic = dynamic
            || !expression
                .chars()
                .all(|c| c.is_alphanumeric() || "_.:$".contains(c));
        self.raw_call_reference(facts, expression, is_dynamic);
    }

    /// Callee text of a constructor expression, without generic arguments or call syntax.
    #[cfg(any(
        feature = "lang-cpp",
        feature = "lang-csharp",
        feature = "lang-java",
        feature = "lang-kotlin"
    ))]
    pub(crate) fn base_constructor_target(raw: &str) -> &str {
        let trimmed = raw.trim();
        trimmed
            .split(['<', '(', ';'])
            .next()
            .map(str::trim)
            .filter(|head| !head.is_empty())
            .unwrap_or(trimmed)
    }

    #[cfg(any(
        feature = "lang-cpp",
        feature = "lang-csharp",
        feature = "lang-java",
        feature = "lang-kotlin"
    ))]
    pub(crate) fn constructor_call_reference(&self, facts: &mut Facts, ty: Syntax<'_>) {
        self.call_reference(
            facts,
            Self::base_constructor_target(text(ty, self.source)),
            false,
        );
    }

    /// Extracts a constructor reference for `creation` nodes (from their `type` field) and a plain
    /// call reference for `invocation` nodes.
    #[cfg(any(feature = "lang-cpp", feature = "lang-csharp"))]
    pub(crate) fn creation_and_invocation_calls(
        &self,
        facts: &mut Facts,
        (creation, invocation): (&str, &str),
    ) {
        if self.node.kind() == creation {
            if let Some(ty) = self.node.child_by_field_name("type") {
                self.constructor_call_reference(facts, ty);
            }
        } else if self.node.kind() == invocation {
            call(self, facts, false);
        }
    }

    #[cfg(any(feature = "lang-java", feature = "lang-ruby"))]
    pub(crate) fn member_call(
        &self,
        facts: &mut Facts,
        name: Syntax<'_>,
        receiver: Option<Syntax<'_>>,
    ) {
        let expression = match receiver {
            Some(receiver) => format!(
                "{}.{}",
                text(receiver, self.source),
                text(name, self.source)
            ),
            None => text(name, self.source).into(),
        };
        self.call_reference(facts, &expression, false);
    }

    /// Appends an import of `module`, which is also the imported module name.
    #[cfg(any(
        feature = "lang-c",
        feature = "lang-cpp",
        feature = "lang-csharp",
        feature = "lang-java",
        feature = "lang-kotlin",
        feature = "lang-php",
        feature = "lang-ruby"
    ))]
    pub(crate) fn import_module(&self, facts: &mut Facts, module: &str, alias: Option<String>) {
        self.import(facts, module.into(), alias, Some(module.into()));
    }

    #[cfg(any(
        feature = "lang-cpp",
        feature = "lang-csharp",
        feature = "lang-java",
        feature = "lang-php",
        feature = "lang-ruby"
    ))]
    pub(crate) fn type_references(
        &self,
        facts: &mut Facts,
        container: Syntax<'_>,
        kind: &str,
        ignored: &[&str],
        type_wrappers: &[&str],
    ) {
        let mut cursor = container.walk();
        for node in container
            .named_children(&mut cursor)
            .filter(|n| !ignored.contains(&n.kind()))
        {
            crate::ast::relations::reference(
                facts,
                self.owner,
                crate::ast::relations::type_name(node, self.source, type_wrappers),
                kind,
                self.line(),
            );
        }
    }
}

/// AST pattern-search capabilities declared by a language profile.
#[derive(Clone, Copy, Debug)]
pub struct AstSearchCapabilities {
    /// Grammar node kinds that may omit their bodies in declaration patterns.
    pub declaration_kinds: &'static [&'static str],
    /// Grammar node kinds treated as declaration bodies when the pattern omits them.
    pub declaration_body_kinds: &'static [&'static str],
    /// Suffixes the shared adapter may append to complete a bodyless declaration.
    pub declaration_completions: &'static [&'static str],
    /// Optional isolated syntax wrapper for root-rejected fragment forms.
    pub fragment_probe: Option<AstSearchProbe>,
    /// Grammar node kinds used for profile-specific attribute patterns.
    pub attribute_kinds: &'static [&'static str],
    /// Valid patterns included with unsupported-pattern diagnostics.
    pub valid_examples: &'static [&'static str],
    /// Actionable guidance included with unsupported-pattern diagnostics.
    pub diagnostic_hint: &'static str,
}

impl Default for AstSearchCapabilities {
    fn default() -> Self {
        Self {
            declaration_kinds: &[],
            declaration_body_kinds: &[],
            declaration_completions: &[],
            fragment_probe: None,
            attribute_kinds: &[],
            valid_examples: &["name"],
            diagnostic_hint: "Use complete syntax accepted by this language profile, or one of its declared fragment forms.",
        }
    }
}

/// Synthetic wrapper used to parse an isolated AST fragment.
#[derive(Clone, Copy, Debug)]
pub struct AstSearchProbe {
    /// Text inserted before the user pattern.
    pub prefix: &'static str,
    /// Text inserted after the user pattern.
    pub suffix: &'static str,
}

/// Returns the workspace-relative path with its file extension removed.
pub(crate) fn module_stem(path: &str) -> &str {
    let file_start = path.rfind('/').map_or(0, |index| index + 1);
    path[file_start..]
        .rsplit_once('.')
        .map_or(path, |(stem, _)| &path[..file_start + stem.len()])
}

pub(crate) fn parse_package_declaration(source: &str, block_comments: bool) -> Option<&str> {
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("package")
            .filter(|rest| rest.starts_with(char::is_whitespace))
        {
            let rest = rest.split_once("//").map_or(rest, |(before, _)| before);
            let rest = if block_comments {
                rest.split_once("/*").map_or(rest, |(before, _)| before)
            } else {
                rest
            };
            let pkg = rest.trim().trim_end_matches(';').trim();
            if !pkg.is_empty() {
                return Some(pkg);
            }
        }
    }
    None
}

pub use acdd_core::config::workspace_path;

/// Resolves a relative import path (`./`, `../`) against the importing module directory.
pub(crate) fn relative_namespace(owner: &str, module: &str) -> Option<String> {
    let (_, owner) = workspace_path(owner);
    let dir = owner.rsplit_once('/').map_or("", |(p, _)| p);
    acdd_core::path_policy::resolve_relative_path(dir, module).map(|path| path.replace('/', "."))
}
/// Extracts a function or macro call reference from the current syntax node.
pub(crate) fn call(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts, dynamic_imports: bool) {
    let Some(callee) =
        field(ctx.node, ctx.source, "function").or_else(|| field(ctx.node, ctx.source, "macro"))
    else {
        return;
    };
    let dynamic = dynamic_imports && matches!(callee, "import" | "require");
    let import_path = if dynamic {
        ctx.node
            .child_by_field_name("arguments")
            .and_then(|n| n.named_child(0))
            .filter(|n| n.kind() == "string")
            .map(|n| text(n, ctx.source).trim_matches(['\'', '"']).to_owned())
    } else {
        None
    };
    facts.push_reference(Reference {
        source: ctx.owner.into(),
        dynamic: !callee
            .chars()
            .all(|c| c.is_alphanumeric() || "_.:!".contains(c)),
        expression: import_path
            .clone()
            .unwrap_or_else(|| bounded_expression(callee)),
        kind: if dynamic { "imports" } else { "calls" }.into(),
        line: ctx.line(),
        column: ctx.node.start_position().column,
        alias: None,
        module: import_path,
        receiver_hint: None,
    });
}

/// Parts of a parameter type annotation that an external-type lookup keys on.
pub(crate) struct ParameterAnnotation<'a, 'p> {
    /// Annotation text as written.
    pub raw: &'a str,
    /// Leading path segment as written.
    pub raw_head: &'a str,
    /// Normalized leading segment.
    pub head: &'p str,
    /// Whether the annotation names a qualified member that may be imported lazily.
    pub try_qualified: bool,
}
