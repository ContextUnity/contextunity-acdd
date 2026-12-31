use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
};
pub(crate) use tree_sitter::Node as Syntax;
mod context;
mod grammar;
mod signature_facts;
mod syntax_roles;
pub use context::*;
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
mod value_position;
pub use integrity_facts::*;
pub use path_any::{
    dotted_any, head_any, last_any, path_separators, split_last_any, syntax_for_file,
    syntax_for_language,
};
pub use relative_roots::{token_relative_any, token_relative_globs};
pub use root_files::{is_root_file, root_file_stems};
pub use type_syntax::{RelativeRoot, TypeSyntax};
pub(crate) use type_syntax::{DOTTED, MAX_VALUE_FLOW_TYPE_DEPTH, NO_PATH};
pub use value_position::*;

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
    /// Marks optional interface/type members (such as TypeScript `?` signatures).
    pub is_optional: bool,
    /// Marks interfaces with unmodeled call, construct, or index signatures.
    pub has_unmodeled_signatures: bool,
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
