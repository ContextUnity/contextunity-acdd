//! Syntax-extraction profile contract implemented by each compiled language.

use crate::ast::{
    bindings::scope_bindings,
    declarations::symbol_name,
    scope_analysis::ScopeAnalysis,
    syntax::{field, text, ScopeBindings},
};
use crate::languages::{
    context::{
        publish_scope_projections, FileContext, LanguageContext, RuleExtraction, RuleIRHandle,
    },
    dependency_registry::DependencyRegistry,
    routes::RouteContext,
    types::{
        self as languages, module_stem, AstSearchCapabilities, ImportPath, LanguageFamily,
        SymbolMetadata, SyntaxContext, SyntaxGrammarSpec,
    },
};
use crate::models::{Facts, Node, Reference};
use anyhow::Result;
use std::{collections::HashMap as StdHashMap, path::Path, sync::Arc};
use tree_sitter::{Node as Syntax, Parser};

/// Supplies syntax extraction and normalization rules for one language.
///
/// Profiles are shared as `Send + Sync` statics. Default hooks keep extraction
/// bounded to a source file; cross-file resolution belongs to `LanguageLinker`.
pub trait LanguageProfile: Send + Sync {
    /// Returns the stable language identifier used in indexed nodes.
    fn id(&self) -> &'static str;
    /// Lists manifest filenames recognized by this profile.
    fn manifest_filenames(&self) -> &'static [&'static str] {
        &[]
    }
    /// Extracts dependency names from a recognized manifest file.
    fn extract_manifest_dependencies(&self, _filename: &str, _content: &str) -> Vec<String> {
        Vec::new()
    }
    /// Reports whether a module belongs to this language's standard library.
    fn is_stdlib(&self, _module: &str) -> bool {
        false
    }
    /// Declares the annotation vocabulary used to normalise parameter, receiver, and impl-target
    /// types into language-neutral type references at extraction.
    fn type_syntax(&self) -> &'static crate::languages::types::TypeSyntax {
        &crate::languages::types::DOTTED
    }
    /// Whether `method` of prelude trait `name` is a standard conversion mapper.
    fn is_prelude_mapper_trait(&self, _name: &str, _method: &str) -> bool {
        false
    }
    /// Whether `method` of `path`, relative to a standard-library root, is a standard mapper.
    fn is_standard_mapper_path(&self, _path: &str, _method: &str) -> bool {
        false
    }
    /// Returns the namespace family used for cross-profile import matching.
    fn family(&self) -> LanguageFamily {
        LanguageFamily(self.id())
    }
    /// Returns source file extensions accepted by this profile.
    fn extensions(&self) -> &'static [&'static str];
    /// Whether this profile supports Tree-sitter parsing and AST search.
    fn has_grammar(&self) -> bool {
        true
    }
    /// Selects the Tree-sitter grammar for a source path.
    fn grammar(&self, path: &str) -> tree_sitter::Language;
    /// Creates a Tree-sitter parser configured for the source path.
    ///
    /// # Errors
    ///
    /// Returns an error when Tree-sitter rejects the grammar.
    fn create_parser(&self, path: &str) -> Result<Parser> {
        anyhow::ensure!(
            self.has_grammar(),
            "AST search is not supported for {}",
            self.id()
        );
        let mut parser = Parser::new();
        parser.set_language(&self.grammar(path))?;
        Ok(parser)
    }
    /// Maps a grammar node kind to an indexed symbol category.
    fn symbol_kind(&self, kind: &str) -> Option<&'static str>;
    /// Supplies declarative syntax selectors; legacy profiles retain their hooks.
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        None
    }
    /// Returns the syntax grammar spec for a specific tree-sitter grammar (e.g. Vue serving TS/TSX/JS).
    fn syntax_grammar_spec_for_language(
        &self,
        _language: &tree_sitter::Language,
    ) -> Option<&'static SyntaxGrammarSpec> {
        self.syntax_grammar_spec()
    }
    /// Creates incremental language body state consumed by the shared DFS.
    fn scope_analysis<'source, 'tree>(
        &self,
        _node: Syntax<'tree>,
        _source: &'source str,
        _file: &FileContext,
    ) -> Option<ScopeAnalysis<'source, 'tree>> {
        None
    }
    /// Classifies a syntax node as an indexed symbol when applicable.
    fn symbol(&self, node: Syntax<'_>) -> Option<&'static str> {
        self.symbol_kind(node.kind())
    }
    /// Classifies a syntax node using its source text when needed.
    fn symbol_with_source(&self, node: Syntax<'_>, _source: &str) -> Option<&'static str> {
        self.symbol(node)
    }
    /// Returns the identifier prefix for a symbol category.
    fn node_prefix(&self, kind: &str) -> &'static str;
    /// Derives a module name from a workspace-relative path.
    fn module_name(&self, path: &str) -> String {
        module_stem(path).replace('/', ".")
    }
    /// Derives a module name when source content can affect its namespace.
    fn module_name_for_source(&self, path: &str, _source: &str) -> String {
        self.module_name(path)
    }
    /// Reports whether a declaration in one file is visible to a sibling file.
    fn sibling_accessible(&self, _path_a: &str, _path_b: &str) -> bool {
        false
    }
    /// Normalizes an import expression against its owning source path.
    fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath>;
    /// Normalizes an import when workspace root context is available.
    fn normalize_import_with_root(
        &self,
        _root: Option<&Path>,
        owner: &str,
        module: &str,
    ) -> Option<ImportPath> {
        self.normalize_import(owner, module)
    }
    /// Classifies declarations using the prepared effective rule context.
    fn symbol_with_context(
        &self,
        node: Syntax<'_>,
        source: &str,
        _file: &FileContext,
    ) -> Option<&'static str> {
        self.symbol_with_source(node, source)
    }
    /// Classifies declarations using precomputed node kind and DFS ancestors.
    fn symbol_with_ancestors(
        &self,
        node: Syntax<'_>,
        _node_kind: &str,
        _ancestors: &[Syntax<'_>],
        source: &str,
        file: &FileContext,
    ) -> Option<&'static str> {
        self.symbol_with_context(node, source, file)
    }
    /// Classifies a module as an external dependency when known.
    fn external_import(&self, _module: &str) -> Option<&'static str> {
        None
    }
    /// Reports whether a name is a language builtin.
    fn builtin(&self, _name: &str) -> bool {
        false
    }
    /// Reports whether a name is a builtin type.
    fn builtin_type(&self, _name: &str) -> bool {
        false
    }
    /// Reports whether a member is builtin on a receiver type.
    fn builtin_member(&self, _receiver: &str, _member: &str) -> bool {
        false
    }
    /// Reports whether a receiver names a builtin generic type.
    fn builtin_generic(&self, _receiver: &str) -> bool {
        false
    }
    /// Extracts a language-specific body docstring without consulting comment syntax.
    fn body_doc_comment(&self, _node: Syntax<'_>, _source: &str) -> Option<String> {
        None
    }
    /// Extracts a symbol name borrowed from the source text.
    fn symbol_name<'a>(&self, node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
        let name_parents = self
            .syntax_grammar_spec()
            .map_or(&[][..], |s| s.name_parents);
        symbol_name(node, source, name_parents)
    }
    /// The name a declaration contributes to qualified names, written in the file at `path`
    /// inside `module` and its lexical scopes: one declaration has one name however it is spelled.
    fn declared_name<'a>(
        &self,
        node: Syntax<'_>,
        source: &'a str,
        _scope: (&str, &str, &[String]),
    ) -> Option<&'a str> {
        self.symbol_name(node, source)
    }
    /// Initializes per-file extraction state before walking the syntax tree.
    fn prepare(&self, _root: Syntax<'_>, _source: &str) -> FileContext {
        FileContext::default()
    }
    /// Initializes grammar-owned state with the effective validated rule context.
    fn prepare_with_context(
        &self,
        root: Syntax<'_>,
        source: &str,
        rules: &Arc<LanguageContext>,
    ) -> FileContext {
        let mut file = self.prepare(root, source);
        file.rules = Arc::clone(rules);
        file
    }
    /// Derives module exports after the shared walk has collected root bindings.
    fn module_exports_with_bindings(
        &self,
        _root: Syntax<'_>,
        _source: &str,
        _bindings: &ScopeBindings,
    ) -> Option<Vec<crate::semantic::types::model::ExportBinding>> {
        None
    }
    /// Projects bounded semantic metadata for an indexed declaration.
    fn metadata(
        &self,
        _node: Syntax<'_>,
        _source: &str,
        _name: &str,
        _file: &FileContext,
    ) -> SymbolMetadata {
        SymbolMetadata::exported()
    }
    /// Projects declaration metadata using precomputed node kind and DFS ancestors.
    fn metadata_with_ancestors(
        &self,
        node: Syntax<'_>,
        _node_kind: &str,
        _ancestors: &[Syntax<'_>],
        source: &str,
        name: &str,
        file: &FileContext,
    ) -> SymbolMetadata {
        self.metadata(node, source, name, file)
    }
    /// Projects supported test declarations into stable semantic roles.
    fn test_role(
        &self,
        _node: Syntax<'_>,
        _source: &str,
        _file: &FileContext,
    ) -> Option<acdd_core::contracts::facts::TestRole> {
        None
    }
    /// Returns a proven source-local entrypoint category for this declaration.
    fn entrypoint_role(
        &self,
        _node: Syntax<'_>,
        _source: &str,
        _name: &str,
        _file: &FileContext,
    ) -> Option<crate::models::tags::EntrypointBase> {
        None
    }
    /// Applies canonical module export facts to declaration visibility metadata.
    fn finalize_file_visibility(
        &self,
        _root: Syntax<'_>,
        _source: &str,
        _facts: &mut Facts,
        _exports: &[crate::semantic::types::model::ExportBinding],
    ) {
    }
    /// Analyzes one declaration, allowing profiles to share local intermediate facts.
    fn declaration(
        &self,
        node: Syntax<'_>,
        source: &str,
        name: &str,
        file: &FileContext,
    ) -> (
        SymbolMetadata,
        crate::semantic::types::model::ValueFlowFacts,
    ) {
        (
            self.metadata(node, source, name, file),
            self.value_flow_with_context(node, source, file),
        )
    }
    /// Reports whether a syntax node marks a test declaration.
    fn test_attribute(&self, _node: Syntax<'_>, _source: &str) -> bool {
        false
    }
    /// Reports whether this grammar needs class-scoped binding extraction.
    fn class_scope(&self) -> bool {
        false
    }
    /// Extracts local scope bindings from a syntax node.
    fn bindings(&self, node: Syntax<'_>, source: &str) -> ScopeBindings {
        let syntax = self
            .syntax_grammar_spec_for_language(&node.language())
            .and_then(|s| s.compile_cached(&node.language()).ok());
        scope_bindings(node, source, syntax)
    }
    /// Extracts bounded local value-flow facts from a syntax node.
    fn value_flow(
        &self,
        _node: Syntax<'_>,
        _source: &str,
    ) -> crate::semantic::types::model::ValueFlowFacts {
        crate::semantic::types::model::ValueFlowFacts::default()
    }
    /// Extracts local value-flow facts using information prepared for the file.
    fn value_flow_with_context(
        &self,
        node: Syntax<'_>,
        source: &str,
        _file: &FileContext,
    ) -> crate::semantic::types::model::ValueFlowFacts {
        self.value_flow(node, source)
    }
    /// Reports whether a reference can use local value-flow bindings.
    fn value_binding_applies(&self, _reference: &Reference) -> bool {
        true
    }
    /// Reports whether a name denotes the receiver of its owning method.
    fn receiver(&self, name: &str, _owner: &Node) -> bool {
        name == "self" || name == "this" || name == "cls"
    }
    /// Declares the assertion, skip-marker, and comment vocabulary of this language's test sources; languages
    /// without one are not measured by the weakened-assertion lint.
    fn test_vocabulary(&self) -> Option<&'static languages::TestVocabulary> {
        None
    }
    /// Names of collection methods whose first argument is a per-element callback.
    fn collection_callbacks(&self) -> &'static [&'static str] {
        &[]
    }
    /// Reserved words, keywords, and built-in value names of this language (for anchor filtering,
    /// local-identifier normalization, and type-reference filtering).
    fn reserved_words(&self) -> &'static [&'static str] {
        &[]
    }
    /// Strips this language's decorator or attribute wrapper delimiters without losing inner arguments.
    fn normalize_decorator<'a>(&self, raw: &'a str) -> &'a str {
        raw.trim()
    }
    /// Derives attribute roles (test-only scope, wire schema, tool entrypoint, macro-use) from a declaration's
    /// decorators and base list; languages without such roles keep the empty default.
    fn attribute_roles(
        &self,
        _decorators: &[String],
        _bases: Option<&str>,
    ) -> crate::models::details::AttributeRoles {
        crate::models::details::AttributeRoles::default()
    }
    /// Appends import references found at the current syntax node.
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if self.syntax_grammar_spec().is_some() {
            let expression = field(ctx.node, ctx.source, "module_name")
                .or_else(|| field(ctx.node, ctx.source, "source"))
                .unwrap_or_else(|| text(ctx.node, ctx.source));
            ctx.import(facts, expression.to_owned(), None, None);
        }
    }
    /// Appends structural relations found at the current syntax node.
    fn extract_relations(&self, _ctx: &SyntaxContext<'_, '_>, _facts: &mut Facts) {}
    /// Appends call references found at the current syntax node.
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if self.syntax_grammar_spec().is_some() {
            let expression = field(ctx.node, ctx.source, "function")
                .unwrap_or_else(|| text(ctx.node, ctx.source));
            facts.push_reference(Reference {
                source: ctx.owner.into(),
                expression: expression.into(),
                kind: "calls".into(),
                line: ctx.line(),
                column: ctx.node.start_position().column,
                alias: None,
                module: None,
                dynamic: false,
                receiver_hint: None,
            });
        }
    }
    /// Appends mutation references found at the current syntax node.
    fn extract_mutations(&self, _ctx: &SyntaxContext<'_, '_>, _facts: &mut Facts) {}
    /// Reports whether this profile extracts route facts and needs per-file route context.
    fn route_extraction_enabled(&self) -> bool {
        true
    }
    /// Appends route relationships found at the current syntax node.
    fn extract_routes(
        &self,
        _ctx: &SyntaxContext<'_, '_>,
        _facts: &mut Facts,
        _symbols: &StdHashMap<usize, String>,
    ) {
    }
    /// Extracts manifest-backed routes using rule and prefix context prepared once per file.
    fn extract_routes_with_context(
        &self,
        ctx: &SyntaxContext<'_, '_>,
        facts: &mut Facts,
        symbols: &StdHashMap<usize, String>,
        rules: &LanguageContext,
        routes: &RouteContext,
    ) {
        if self.typed_scope_projections() {
            self.extract_routes_with_rule_ir(ctx, facts, symbols, rules, &rules.rule_ir, routes);
        } else {
            self.extract_routes(ctx, facts, symbols);
        }
    }
    /// Appends routes using a grammar-bound manifest dispatch table.
    #[doc(hidden)]
    fn extract_routes_with_rule_ir(
        &self,
        ctx: &SyntaxContext<'_, '_>,
        facts: &mut Facts,
        symbols: &StdHashMap<usize, String>,
        rules: &LanguageContext,
        rule_ir: &RuleIRHandle,
        routes: &RouteContext,
    ) {
        if self.typed_scope_projections() {
            let mut projections = StdHashMap::new();
            self.extract_routes_with_typed_projections(
                ctx,
                facts,
                symbols,
                &RuleExtraction {
                    rules,
                    rule_ir,
                    routes,
                },
                &mut projections,
            );
            publish_scope_projections(facts, projections);
        } else {
            self.extract_routes_with_context(ctx, facts, symbols, rules, routes);
        }
    }
    #[doc(hidden)]
    fn typed_scope_projections(&self) -> bool {
        false
    }
    #[doc(hidden)]
    fn extract_routes_with_typed_projections(
        &self,
        ctx: &SyntaxContext<'_, '_>,
        facts: &mut Facts,
        symbols: &StdHashMap<usize, String>,
        extraction: &RuleExtraction<'_>,
        _projections: &mut StdHashMap<String, crate::semantic::types::model::ValueFlowFacts>,
    ) {
        let RuleExtraction {
            rules,
            rule_ir,
            routes,
        } = *extraction;
        self.extract_routes_with_rule_ir(ctx, facts, symbols, rules, rule_ir, routes);
    }
    /// Finalizes extracted facts after the syntax walk.
    fn finish(&self, _facts: &mut Facts) {}
    /// Describes AST search syntax supported by this profile.
    fn ast_search_capabilities(&self) -> AstSearchCapabilities {
        AstSearchCapabilities::default()
    }
    /// Reports whether a syntax kind only wraps a searchable pattern or expression.
    fn pattern_wrapper(&self, kind: &str) -> bool {
        self.syntax_grammar_spec().is_some_and(|spec| {
            spec.pattern_wrappers.contains(&kind) || spec.expression_wrappers.contains(&kind)
        })
    }
    /// Extracts symbols and references from a source file into bounded facts.
    ///
    /// # Errors
    ///
    /// Returns an error if the grammar cannot parse or extract the file.
    fn extract_file(
        &self,
        _path: &str,
        _source: &str,
        _module: &str,
        _facts: &mut Facts,
    ) -> Result<()> {
        anyhow::bail!(
            "grammar-backed profile '{}' must be extracted via ast::parse_file",
            self.id()
        )
    }
}

/// The crate-private vocabulary behind a profile's shared `mutates` emitter; the profile's
/// [`SyntaxGrammarSpec::mutations`] kinds route syntax nodes to it.
pub(crate) fn mutation_shape(
    profile: &dyn LanguageProfile,
) -> Option<&'static crate::ast::mutation::MutationShape> {
    match profile.id() {
        #[cfg(feature = "lang-python")]
        "python" => Some(&crate::languages::programming::python::mutations::SHAPE),
        #[cfg(feature = "lang-rust")]
        "rust" => Some(&crate::languages::programming::rust::mutations::SHAPE),
        #[cfg(feature = "lang-typescript")]
        "typescript" | "javascript" => {
            Some(&crate::languages::programming::typescript::mutations::SHAPE)
        }
        _ => None,
    }
}

/// Request parameters passed to tree extraction callbacks from embedded profiles.
pub(crate) struct TreeExtractArgs<'a, 'tree> {
    pub(crate) profile: &'a dyn LanguageProfile,
    pub(crate) root: Syntax<'tree>,
    pub(crate) path: &'a str,
    pub(crate) source: &'a str,
    pub(crate) module: &'a str,
    pub(crate) owner: &'a str,
    pub(crate) language_context: &'a Arc<LanguageContext>,
    pub(crate) file_role: acdd_core::contracts::facts::FileRole,
}

/// Function pointer invoked by embedded-language profiles to extract a parsed syntax island.
pub(crate) type TreeExtractor = fn(
    TreeExtractArgs<'_, '_>,
    &mut Facts,
    Option<&mut crate::typed_facts::FlowStore>,
) -> ScopeBindings;

impl DependencyRegistry {
    /// Classifies an external module without workspace-origin context.
    pub fn classification(
        &self,
        profile: &dyn LanguageProfile,
        module: &str,
    ) -> Option<&'static str> {
        if module.is_empty() {
            return None;
        }
        if profile.is_stdlib(module) {
            return Some("standard library");
        }
        let declared = self
            .packages
            .get(&profile.family())
            .is_some_and(|packages| {
                if packages.contains(module) {
                    return true;
                }
                module.char_indices().any(|(index, character)| {
                    matches!(character, '.' | '/' | ':') && packages.contains(&module[..index])
                })
            });
        Some(if declared {
            "external dependency (manifest)"
        } else {
            "external dependency"
        })
    }

    /// Classifies an import using the nearest declaring manifest in its workspace.
    pub fn classification_for_path(
        &self,
        profile: &dyn LanguageProfile,
        module: &str,
        path: &str,
    ) -> Option<String> {
        let classification = self.classification(profile, module)?;
        if classification != "external dependency (manifest)" {
            return Some(classification.to_owned());
        }
        let workspace = languages::workspace_path(path).0;
        let mut directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
        loop {
            if let Some(origins) = self
                .scoped_origins
                .get(&profile.family())
                .and_then(|scopes| scopes.get(directory))
            {
                let origin = origins.get(module).or_else(|| {
                    module.char_indices().rev().find_map(|(index, character)| {
                        matches!(character, '.' | '/' | ':')
                            .then(|| origins.get(&module[..index]))
                            .flatten()
                    })
                });
                if let Some(origin) = origin {
                    return Some(format!("external dependency (manifest: {origin})"));
                }
            }
            if directory.is_empty() || (!workspace.is_empty() && directory == workspace) {
                return Some("external dependency".to_owned());
            }
            directory = directory.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
    }
}
