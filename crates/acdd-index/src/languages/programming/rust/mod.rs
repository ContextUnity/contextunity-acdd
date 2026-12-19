use crate::ast::declarations::symbol_name;
use crate::ast::relations;
use crate::ast::scope_analysis::ScopeAnalysis;
use crate::ast::syntax::{text, ScopeBindings, Syntax};
use crate::languages::context::{FileContext, LanguageContext};
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::types::{
    call, workspace_path, AstSearchCapabilities, AstSearchProbe, ImportPath, LanguageFamily,
    LanguageFileState, RustFileState, SymbolMetadata, SyntaxContext, SyntaxGrammarSpec,
    TestVocabulary,
};
use crate::models::details::AttributeRoles;
use crate::models::{Facts, ReceiverHint, Reference};
use std::path::Path;

pub(super) const RUST_TYPE_SYNTAX: crate::languages::types::TypeSyntax =
    crate::languages::types::TypeSyntax {
        separator: "::",
        generics: &[('<', '>')],
        references: true,
        slice: true,
        relative_roots: &[
            ("crate", crate::languages::types::RelativeRoot::Package),
            ("self", crate::languages::types::RelativeRoot::Current),
            ("super", crate::languages::types::RelativeRoot::Parent),
        ],
        module_root_files: &["mod.rs"],
        package_root_files: &["lib.rs", "main.rs"],
        sibling_module_extension: Some("rs"),
        ..crate::languages::types::DOTTED
    };

mod callable_args;
mod cargo;
pub(crate) mod cli_registration;
pub(crate) mod grammar;
mod items;
pub(crate) mod macros;
pub(in crate::languages) mod mutations;
mod params;
pub(crate) mod patterns;
mod registrations;
mod string_forms;
pub(crate) mod value_flow;
pub(crate) mod visibility;
use callable_args::{
    collect_declared_callables, emit_callable_arg, extract_combinator_callback_args,
};
pub use cargo::is_registered_rust_type;
use cargo::{
    cargo_manifest_metadata, normalize_bare_or_crate_import, normalize_crate_relative_import,
    normalize_self_relative_import, normalize_super_relative_import, rust_std_members,
};
use items::{
    method_owner, relate_function_item, relate_impl_item, relate_macro_definition, relate_mod_item,
    relate_nominal_item, relate_type_item, set_owner_flag, static_module_path,
};
use macros::tokens::extract_macro_invocation_paths;
use patterns::collect_use;
use visibility::DeclaredVisibility;

fn language() -> tree_sitter::Language {
    tree_sitter_rust::language()
}

fn kind(kind: &str) -> Option<&'static str> {
    match kind {
        "function_item" => Some("function"),
        "function_signature_item" => Some("function"),
        "struct_item" => Some("struct"),
        "enum_item" => Some("enum"),
        "trait_item" => Some("trait"),
        "type_item" | "associated_type" => Some("type"),
        "const_item" | "static_item" | "enum_variant" => Some("constant"),
        "impl_item" => Some("impl"),
        "mod_item" => Some("module_declaration"),
        "macro_definition" => Some("macro"),
        _ => None,
    }
}

fn has_cfg_test(node: Syntax<'_>, source: &str) -> bool {
    let mut current = Some(node);
    while let Some(declaration) = current {
        let mut sibling = declaration.prev_named_sibling();
        while let Some(attribute) = sibling.filter(|sibling| sibling.kind() == "attribute_item") {
            if macros::attributes::is_cfg_test_attribute(text(attribute, source)) {
                return true;
            }
            sibling = attribute.prev_named_sibling();
        }
        current = declaration.parent();
    }
    false
}

/// The nominal type an `impl` block names, without generic arguments.
fn impl_type_name<'a>(node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    if node.kind() != "impl_item" {
        return None;
    }
    let mut nominal = node.child_by_field_name("type")?;
    while nominal.kind() == "generic_type" {
        let Some(base) = nominal.child_by_field_name("type") else {
            break;
        };
        nominal = base;
    }
    let raw = text(nominal, source).trim();
    let clean = raw.split_once('<').map_or(raw, |(base, _)| base.trim_end());
    (!clean.is_empty()).then_some(clean)
}

fn has_outer_attribute(node: Syntax<'_>, source: &str, prefixes: &[&str]) -> bool {
    let mut previous = node.prev_named_sibling();
    while let Some(attribute) = previous.filter(|node| node.kind() == "attribute_item") {
        let raw: String = text(attribute, source)
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if prefixes.iter().any(|prefix| {
            raw.strip_prefix(prefix)
                .is_some_and(|suffix| suffix.starts_with(']') || suffix.starts_with('('))
        }) {
            return true;
        }
        previous = attribute.prev_named_sibling();
    }
    false
}

fn is_primitive_type(name: &str) -> bool {
    matches!(
        name,
        "str"
            | "bool"
            | "char"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "f32"
            | "f64"
    )
}

fn call_result_hint(node: Syntax<'_>, source: &str) -> Option<(ReceiverHint, bool)> {
    let function = node.child_by_field_name("function")?;
    let function = if function.kind() == "generic_function" {
        function.child_by_field_name("function")?
    } else {
        function
    };
    if function.kind() != "field_expression" {
        return None;
    }
    let receiver = function.child_by_field_name("value")?;
    let member = function.child_by_field_name("field")?;
    if member.kind() != "field_identifier" {
        return None;
    }
    let value = value_flow::value(receiver, source);
    let clear_dynamic = matches!(
        value,
        crate::semantic::types::model::ValueExpr::Annotated { .. }
            | crate::semantic::types::model::ValueExpr::Construct { .. }
            | crate::semantic::types::model::ValueExpr::Call { site: Some(_), .. }
    ) || matches!(&value, crate::semantic::types::model::ValueExpr::Alias { name } if name.contains("::"))
        || matches!(&value, crate::semantic::types::model::ValueExpr::Call { callee, site: None } if callee.contains("::"))
        || matches!(
            &value,
            crate::semantic::types::model::ValueExpr::RustProject {
                operation: crate::semantic::types::model::RustProjection::RangeSlice
                    | crate::semantic::types::model::RustProjection::ElementIndex
                    | crate::semantic::types::model::RustProjection::Index,
                ..
            }
        );
    let non_opaque = clear_dynamic
        || matches!(
            value,
            crate::semantic::types::model::ValueExpr::Project { .. }
                | crate::semantic::types::model::ValueExpr::RustField { .. }
                | crate::semantic::types::model::ValueExpr::RustProject { .. }
        );
    if non_opaque {
        if let Ok(serialized) = serde_json::to_string(&value) {
            return Some((
                ReceiverHint::CallResult {
                    callee: format!("value:{serialized}"),
                    member: text(member, source).to_owned(),
                },
                clear_dynamic,
            ));
        }
    }
    if receiver.kind() != "call_expression" {
        return None;
    }
    let callee = receiver
        .child_by_field_name("function")
        .and_then(|node| value_flow::callee_name(node, source))?;
    Some((
        ReceiverHint::CallResult {
            callee: callee.into_owned(),
            member: text(member, source).to_owned(),
        },
        false,
    ))
}

fn is_non_prelude_stdlib_receiver(name: &str) -> bool {
    matches!(
        name,
        "Path" | "PathBuf" | "Rc" | "Arc" | "HashMap" | "HashSet" | "BTreeMap" | "BTreeSet"
    )
}

pub(crate) struct Rust;
pub(crate) static RUST: Rust = Rust;

impl LanguageProfile for Rust {
    fn id(&self) -> &'static str {
        "rust"
    }
    fn test_vocabulary(&self) -> Option<&'static TestVocabulary> {
        Some(&grammar::TEST_VOCABULARY)
    }
    fn reserved_words(&self) -> &'static [&'static str] {
        grammar::RESERVED_WORDS
    }
    fn normalize_decorator<'a>(&self, raw: &'a str) -> &'a str {
        macros::attributes::normalize(raw)
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&grammar::RUST_SPEC)
    }
    fn route_extraction_enabled(&self) -> bool {
        false
    }
    fn ast_search_capabilities(&self) -> AstSearchCapabilities {
        AstSearchCapabilities {
            declaration_kinds: &[
                "function_item",
                "struct_item",
                "enum_item",
                "impl_item",
                "trait_item",
            ],
            declaration_body_kinds: &[
                "block",
                "field_declaration_list",
                "enum_variant_list",
                "declaration_list",
            ],
            declaration_completions: &[" {}", "() { __acdd_meta_body(); }"],
            fragment_probe: Some(AstSearchProbe {
                prefix: "fn __acdd_ast_pattern_probe() { ",
                suffix: " }",
            }),
            attribute_kinds: &["attribute_item"],
            valid_examples: &[
                "fn example",
                "fn example() {}",
                "client.fetch($VALUE)",
                "#[derive(Debug)] struct Item {}",
            ],
            diagnostic_hint: "Use a complete Rust item or expression, a bodyless declaration such as 'fn example', or a supported expression or macro fragment.",
        }
    }
    fn manifest_filenames(&self) -> &'static [&'static str] {
        &["Cargo.toml"]
    }
    fn extract_manifest_dependencies(&self, filename: &str, content: &str) -> Vec<String> {
        if filename != "Cargo.toml" {
            return Vec::new();
        }
        cargo_manifest_metadata(content).1
    }
    fn is_prelude_mapper_trait(&self, name: &str, method: &str) -> bool {
        grammar::is_prelude_trait(name, method)
    }
    fn is_standard_mapper_path(&self, path: &str, method: &str) -> bool {
        grammar::is_standard_path(path, method)
    }
    fn type_syntax(&self) -> &'static crate::languages::types::TypeSyntax {
        &RUST_TYPE_SYNTAX
    }
    fn is_stdlib(&self, module: &str) -> bool {
        matches!(
            module.split("::").next(),
            Some("std" | "core" | "alloc" | "proc_macro")
        )
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["rs"]
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        language()
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("rust")
    }
    fn symbol_kind(&self, k: &str) -> Option<&'static str> {
        kind(k)
    }
    fn symbol(&self, node: Syntax<'_>) -> Option<&'static str> {
        if matches!(node.kind(), "function_item" | "function_signature_item")
            && method_owner(node).is_some()
        {
            Some("method")
        } else {
            self.symbol_kind(node.kind())
        }
    }
    fn node_prefix(&self, kind: &str) -> &'static str {
        if kind == "type" {
            "type"
        } else if kind == "macro" {
            "macro"
        } else {
            "rs"
        }
    }
    fn module_name(&self, path: &str) -> String {
        cargo::rust_module_name(path)
    }
    fn symbol_name<'a>(&self, node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
        impl_type_name(node, source).or_else(|| symbol_name(node, source, &[]))
    }
    fn declared_name<'a>(
        &self,
        node: Syntax<'_>,
        source: &'a str,
        scope: (&str, &str, &[String]),
    ) -> Option<&'a str> {
        impl_type_name(node, source)
            .map(|ty| visibility::local_type_name(ty, scope))
            .or_else(|| symbol_name(node, source, &[]))
    }
    fn value_binding_applies(&self, reference: &Reference) -> bool {
        if reference.kind == "implements" {
            return false;
        }
        let head = reference
            .expression
            .split_once('.')
            .map_or(reference.expression.as_str(), |(before_dot, _)| before_dot);
        !head.contains("::")
    }
    fn prepare_with_context(
        &self,
        root: Syntax<'_>,
        source: &str,
        rules: &std::sync::Arc<LanguageContext>,
    ) -> FileContext {
        registrations::prepare(root, source, rules);
        macros::prepare(root, source);
        value_flow::clear_file_macro_facts();
        FileContext {
            rules: std::sync::Arc::clone(rules),
            state: LanguageFileState::Rust(RustFileState {
                declared_callables: collect_declared_callables(root, source),
            }),
            ..FileContext::default()
        }
    }
    fn finish(&self, facts: &mut Facts) {
        registrations::clear(facts);
        macros::clear();
        value_flow::clear_file_macro_facts();
    }
    fn module_exports_with_bindings(
        &self,
        root: Syntax<'_>,
        source: &str,
        _bindings: &ScopeBindings,
    ) -> Option<Vec<crate::semantic::types::model::ExportBinding>> {
        let container = if root.kind() == "mod_item" {
            if has_cfg_test(root, source) {
                return Some(Vec::new());
            }
            let Some(body) = root.child_by_field_name("body") else {
                return Some(Vec::new());
            };
            body
        } else {
            root
        };
        let mut exports = Vec::new();
        let mut cursor = container.walk();
        for declaration in container
            .named_children(&mut cursor)
            .filter(|node| matches!(node.kind(), "use_declaration" | "mod_item"))
        {
            if has_cfg_test(declaration, source) {
                continue;
            }
            if declaration.kind() == "mod_item" {
                let is_inline = declaration.child_by_field_name("body").is_some();
                if DeclaredVisibility::exported(declaration, source)
                    && !declaration.has_error()
                    && (is_inline || static_module_path(declaration, source).is_some())
                {
                    if let Some(name) = declaration.child_by_field_name("name") {
                        let name = text(name, source).to_owned();
                        exports.push(crate::semantic::types::model::ExportBinding {
                            local: Some(name.clone()),
                            name,
                            module: None,
                            type_only: false,
                            star: false,
                        });
                    }
                }
                continue;
            }
            if !DeclaredVisibility::exported(declaration, source) {
                continue;
            }
            let Some(argument) = declaration.child_by_field_name("argument") else {
                continue;
            };
            let mut imports = Vec::new();
            collect_use(argument, source, "", &mut imports);
            exports.extend(imports.into_iter().map(|(target, name)| {
                let star = name == "*";
                let local = (!star).then(|| name.clone());
                crate::semantic::types::model::ExportBinding {
                    name,
                    local,
                    module: Some(target),
                    type_only: false,
                    star,
                }
            }));
        }
        Some(exports)
    }
    fn value_flow(
        &self,
        node: Syntax<'_>,
        source: &str,
    ) -> crate::semantic::types::model::ValueFlowFacts {
        value_flow::extract(node, source)
    }
    fn scope_analysis<'source, 'tree>(
        &self,
        node: Syntax<'tree>,
        source: &'source str,
        _file: &FileContext,
    ) -> Option<ScopeAnalysis<'source, 'tree>> {
        Some(ScopeAnalysis::rust(node, source))
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() == "extern_crate_declaration" {
            let raw = text(ctx.node, ctx.source).trim_end_matches(';');
            let tokens: Vec<&str> = raw.split_whitespace().collect();
            let crate_name = tokens
                .windows(2)
                .find_map(|w| (w[0] == "crate").then_some(w[1]))
                .unwrap_or_default()
                .to_owned();
            let alias = tokens
                .windows(2)
                .find_map(|w| (w[0] == "as").then_some(w[1]))
                .map(ToOwned::to_owned);
            if !crate_name.is_empty() {
                let bound_name = alias.unwrap_or_else(|| crate_name.clone());
                ctx.import(
                    facts,
                    crate_name.clone(),
                    Some(bound_name),
                    Some(crate_name),
                );
            }
            return;
        }
        if ctx.node.kind() != "use_declaration" {
            return;
        }
        if has_cfg_test(ctx.node, ctx.source)
            && facts
                .nodes
                .iter()
                .find(|node| node.id == ctx.owner)
                .is_some_and(|owner| {
                    matches!(
                        owner.kind,
                        crate::models::tags::NodeKind::Module
                            | crate::models::tags::NodeKind::ModuleDeclaration
                    ) && !owner.is_test
                })
        {
            return;
        }
        if let Some(owner) = facts.nodes.iter_mut().find(|node| node.id == ctx.owner) {
            if let Some(scope) = DeclaredVisibility::of(ctx.node, ctx.source)
                .restricted_scope(&owner.qualname, &owner.path)
            {
                if let Some(argument) = ctx.node.child_by_field_name("argument") {
                    let mut imports = Vec::new();
                    collect_use(argument, ctx.source, "", &mut imports);
                    let mut exports = visibility::RestrictedExport::of_module(owner);
                    exports.extend(imports.into_iter().map(|(target, name)| {
                        visibility::RestrictedExport {
                            module: (name == "*").then_some(target),
                            name,
                            scope: scope.clone(),
                        }
                    }));
                    *owner.detail_entry_mut(
                        crate::models::details::NodeDetailKey::RUST_RESTRICTED_EXPORTS,
                    ) = serde_json::to_value(exports).expect("Rust export visibility serializes");
                }
            }
        }
        if let Some(argument) = ctx.node.child_by_field_name("argument") {
            let mut imports = Vec::new();
            collect_use(argument, ctx.source, "", &mut imports);
            for (name, alias) in imports {
                ctx.import(facts, name.clone(), Some(alias), Some(name));
            }
        }
    }
    fn external_import(&self, module: &str) -> Option<&'static str> {
        match module.split("::").next()? {
            "std" | "core" | "alloc" => Some("Rust standard library"),
            "rusqlite" | "tree_sitter" | "tree-sitter" | "serde" | "serde_json" | "tokio"
            | "anyhow" | "rayon" | "clap" | "tracing" | "tempfile" | "regex" | "thiserror"
            | "parking_lot" | "crossbeam" | "log" | "hashbrown" | "indexmap" | "sha2" | "hex"
            | "ignore" | "walkdir" | "pulldown_cmark" | "chrono" | "dirs" | "libc" | "schemars"
            | "serde_yaml" | "toml" => Some("Cargo ecosystem pack"),
            _ => None,
        }
    }
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        crate::languages::sql::extract_literal(ctx, facts);
        match ctx.kind() {
            "call_expression" => extract_call_expression(ctx, facts),
            "macro_invocation" => {
                crate::languages::sql::extract_macro_type(ctx, facts);
                macros::project_macro_invocation(ctx, facts);
                if let Some(tree) = ctx
                    .node
                    .named_children(&mut ctx.node.walk())
                    .find(|c| c.kind() == "token_tree")
                {
                    extract_macro_invocation_paths(tree, ctx.source, ctx.owner, facts);
                }
                let previous = facts.references.len();
                call(ctx, facts, false);
                if let Some(reference) = facts.references.get_mut(previous) {
                    reference.set_receiver_hint(ReceiverHint::CallResult {
                        callee: "macro_invocation".to_string(),
                        member: String::new(),
                    });
                }
            }
            "scoped_identifier" => extract_scoped_identifier_reference(ctx, facts),
            "struct_expression" => extract_struct_expression_calls(ctx, facts),
            "array_expression" => {
                let mut cursor = ctx.node.walk();
                for child in ctx.node.named_children(&mut cursor) {
                    emit_callable_arg(child, ctx, facts, false);
                }
            }
            _ => {}
        }
    }
    fn builtin(&self, symbol: &str) -> bool {
        let (receiver, member) = if let Some((r, m)) = symbol.split_once("::") {
            (r, m)
        } else if let Some((r, m)) = symbol.split_once('.') {
            (r, m)
        } else {
            (symbol, "")
        };
        if receiver == "Self" || is_non_prelude_stdlib_receiver(receiver) {
            return false;
        }
        if !member.is_empty() {
            return self.builtin_member(receiver, member);
        }
        if self.builtin_type(symbol) && !is_non_prelude_stdlib_receiver(symbol) {
            return true;
        }
        if is_primitive_type(symbol)
            || matches!(
                symbol,
                "Ok" | "Err"
                    | "Some"
                    | "None"
                    | "drop"
                    | "Drop"
                    | "Fn"
                    | "FnMut"
                    | "FnOnce"
                    | "Send"
                    | "Sync"
                    | "Sized"
                    | "Unpin"
                    | "Copy"
                    | "PartialEq"
                    | "Eq"
                    | "PartialOrd"
                    | "Ord"
                    | "Hash"
                    | "IntoIterator"
                    | "DoubleEndedIterator"
                    | "ExactSizeIterator"
                    | "FromIterator"
                    | "Extend"
                    | "TryFrom"
                    | "TryInto"
                    | "Borrow"
                    | "BorrowMut"
            )
        {
            return true;
        }
        false
    }
    fn builtin_type(&self, name: &str) -> bool {
        is_primitive_type(name) || rust_std_members().contains_key(name)
    }

    fn builtin_member(&self, receiver: &str, member: &str) -> bool {
        if receiver == "str"
            && matches!(
                member,
                "len"
                    | "is_empty"
                    | "as_bytes"
                    | "chars"
                    | "char_indices"
                    | "bytes"
                    | "trim"
                    | "trim_start"
                    | "trim_end"
                    | "split"
                    | "split_once"
                    | "rsplit_once"
                    | "split_whitespace"
                    | "contains"
                    | "starts_with"
                    | "ends_with"
                    | "is_ascii"
                    | "eq_ignore_ascii_case"
            )
        {
            return true;
        }
        if receiver == "Slice" && matches!(member, "iter" | "into_iter") {
            return true;
        }
        rust_std_members()
            .get(receiver)
            .is_some_and(|members| members.contains(member))
    }
    fn builtin_generic(&self, receiver: &str) -> bool {
        matches!(receiver, "Vec" | "Option" | "Result" | "Box")
            || is_non_prelude_stdlib_receiver(receiver)
    }

    fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath> {
        self.normalize_import_with_root(None, owner, module)
    }

    fn normalize_import_with_root(
        &self,
        root: Option<&Path>,
        owner: &str,
        module: &str,
    ) -> Option<ImportPath> {
        let (workspace, local) = workspace_path(owner);
        let root = root.filter(|root| root.is_absolute() && workspace.is_empty());
        let (namespace, relative) = if module == "crate" || module.starts_with("crate::") {
            normalize_crate_relative_import(local, module)
        } else if module == "self" || module.starts_with("self::") {
            normalize_self_relative_import(local, module)
        } else if module == "super" || module.starts_with("super::") {
            normalize_super_relative_import(local, module)?
        } else {
            normalize_bare_or_crate_import(
                |first| self.is_stdlib(first) || self.external_import(first).is_some(),
                root,
                local,
                module,
            )
        };
        Some(ImportPath {
            namespace,
            relative,
            symbol_path: true,
        })
    }
    fn extract_relations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        match ctx.node.kind() {
            "mod_item" => relate_mod_item(ctx, facts),
            "impl_item" => relate_impl_item(ctx, facts),
            "function_item" | "function_signature_item" => relate_function_item(ctx, facts),
            "macro_definition" => relate_macro_definition(ctx, facts),
            "enum_variant" => set_owner_flag(facts, ctx.owner, "rust_enum_variant"),
            "type_item" => relate_type_item(ctx, facts),
            "struct_item" | "enum_item" => relate_nominal_item(ctx, facts),
            _ => {}
        }
    }
    fn collection_callbacks(&self) -> &'static [&'static str] {
        grammar::COLLECTION_CALLBACKS
    }
    fn attribute_roles(&self, decorators: &[String], _bases: Option<&str>) -> AttributeRoles {
        macros::attributes::roles(decorators)
    }
    fn metadata(
        &self,
        node: Syntax<'_>,
        source: &str,
        _name: &str,
        _file: &FileContext,
    ) -> SymbolMetadata {
        let mut decorators = Vec::new();
        macros::derives::for_each_preceding_attribute(node, |sibling| {
            decorators.push(text(sibling, source).chars().take(512).collect());
        });
        decorators.reverse();
        // The declared type, kept where an async fn's flow return is `Unknown`.
        let return_node = node.child_by_field_name("return_type");
        let return_annotation = return_node.map(|ty| text(ty, source).to_owned());
        let return_type = return_node.map(|ty| value_flow::type_expr(ty, source));
        let (params, param_types) =
            if matches!(node.kind(), "function_item" | "function_signature_item") {
                params::parameters(node, source)
            } else {
                Default::default()
            };
        let syntax = grammar::RUST_SPEC.compile_cached(&node.language()).ok();
        let param_bindings =
            crate::ast::bindings::callable_param_bindings(node, source, syntax.as_deref());
        if node.kind() == "enum_variant" {
            let enum_public = node
                .parent()
                .and_then(|list| list.parent())
                .filter(|parent| parent.kind() == "enum_item")
                .is_some_and(|enum_node| DeclaredVisibility::exported(enum_node, source));
            return SymbolMetadata {
                param_types,
                decorators,
                is_static: Some(true),
                is_public: Some(enum_public),
                ..Default::default()
            };
        }
        let Some(owner) = method_owner(node) else {
            return SymbolMetadata {
                return_type,
                return_annotation,
                params,
                param_bindings,
                param_types,
                decorators,
                is_async: value_flow::is_async(node, source),
                is_public: Some(DeclaredVisibility::exported(node, source)),
                restricted_visibility: DeclaredVisibility::of(node, source).restriction(),
                ..Default::default()
            };
        };
        let is_callable = matches!(node.kind(), "function_item" | "function_signature_item");
        let receiver_type = if owner.kind() == "impl_item" {
            owner
                .child_by_field_name("type")
                .map(|receiver| text(receiver, source).trim().to_owned())
        } else {
            Some("Self".into())
        };
        let has_receiver = is_callable && params::has_receiver(node);
        let is_public = if owner.kind() == "trait_item" {
            DeclaredVisibility::exported(owner, source)
        } else {
            DeclaredVisibility::exported(node, source)
        };
        SymbolMetadata {
            return_type,
            return_annotation,
            params,
            param_bindings,
            param_types,
            decorators,
            is_async: is_callable && value_flow::is_async(node, source),
            receiver_name: has_receiver.then(|| "self".into()),
            receiver_type,
            is_method: is_callable.then_some(true),
            is_static: Some(!has_receiver),
            is_public: Some(is_public),
            restricted_visibility: DeclaredVisibility::of(node, source).restriction(),
            ..Default::default()
        }
    }
    fn extract_mutations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        let span = relations::RelationSpan::from_ctx(ctx);
        if ctx.kind() == "field_declaration" {
            if let Some(name) = ctx.node.child_by_field_name("name") {
                if let Some(owner) = facts.nodes.iter().find(|owner| owner.id == ctx.owner) {
                    let qualified = format!("{}.{}", owner.qualname, text(name, ctx.source));
                    if let Some(field) = facts.nodes.iter_mut().find(|field| {
                        field.kind == crate::models::tags::NodeKind::Field
                            && field.qualname == qualified
                    }) {
                        field.replace_details(serde_json::json!({
                            "signature": text(ctx.node, ctx.source),
                            "rust_declared_field": true,
                        }));
                        DeclaredVisibility::of(ctx.node, ctx.source).record_on(field);
                    }
                }
            }
        }
        relations::member_access(
            span,
            facts,
            ctx.syntax.expect("Rust syntax spec"),
            &["field_expression"],
            &[],
        );
    }
    fn test_attribute(&self, node: Syntax<'_>, source: &str) -> bool {
        macros::attributes::is_test_attribute(node, source)
    }
    fn entrypoint_role(
        &self,
        node: Syntax<'_>,
        source: &str,
        name: &str,
        _file: &FileContext,
    ) -> Option<crate::models::tags::EntrypointBase> {
        if node.kind() != "function_item" || method_owner(node).is_some() {
            return None;
        }
        let root = node
            .parent()
            .is_some_and(|parent| parent.kind() == "source_file");
        let async_main = has_outer_attribute(node, source, &["#[tokio::main", "#[async_std::main"]);
        if (root && name == "main") || async_main {
            Some(crate::models::tags::EntrypointCategory::Main.into())
        } else {
            None
        }
    }
    fn test_role(
        &self,
        node: Syntax<'_>,
        source: &str,
        _file: &FileContext,
    ) -> Option<acdd_core::contracts::facts::TestRole> {
        if !matches!(node.kind(), "function_item" | "function_signature_item") {
            return None;
        }
        if self.test_attribute(node, source) {
            Some(acdd_core::contracts::facts::TestRole::TestCase)
        } else if has_cfg_test(node, source) {
            Some(acdd_core::contracts::facts::TestRole::TestHelper)
        } else {
            None
        }
    }
}

fn extract_struct_expression_calls(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if let Some(name) = ctx.node.child_by_field_name("name") {
        let text = relations::type_name(name, ctx.source, grammar::RUST_SPEC.type_wrappers);
        let clean = text.split('<').next().unwrap_or(text).trim();
        relations::reference(facts, ctx.owner, clean, "references", ctx.line());
    }
    let Some(body) = ctx.node.child_by_field_name("body") else {
        return;
    };
    let mut cursor = body.walk();
    for child in body.named_children(&mut cursor) {
        // `S { f: val }` carries the value; shorthand `S { f }` is itself the value.
        let value = match child.kind() {
            "field_initializer" => child.child_by_field_name("value"),
            "shorthand_field_initializer" => child.named_child(0),
            _ => None,
        };
        if let Some(value) = value {
            emit_callable_arg(value, ctx, facts, false);
        }
    }
}

fn extract_call_expression(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    registrations::emission::extract_route_builder_calls(ctx, facts);
    let Some(callee) = ctx
        .node
        .child_by_field_name("function")
        .and_then(|function| value_flow::callee_name(function, ctx.source))
    else {
        let hint = call_result_hint(ctx.node, ctx.source);
        let previous = facts.references.len();
        call(ctx, facts, false);
        if let (Some((hint, clear_dynamic)), Some(reference)) =
            (hint, facts.references.get_mut(previous))
        {
            if clear_dynamic {
                reference.dynamic = false;
            }
            reference.receiver_hint = Some(hint);
        }
        if let Some(reference) = facts.references.get(previous) {
            let callee = reference.expression.clone();
            extract_combinator_callback_args(ctx, &callee, facts);
        }
        return;
    };
    let callee = callee.into_owned();
    extract_combinator_callback_args(ctx, &callee, facts);
    let receiver_hint = (callee.contains("::") && callee.contains('.'))
        .then(|| call_result_hint(ctx.node, ctx.source).map(|(hint, _)| hint))
        .flatten();
    facts.push_reference(Reference {
        source: ctx.owner.into(),
        expression: callee,
        kind: "calls".into(),
        line: ctx.line(),
        column: ctx.node.start_position().column,
        alias: None,
        module: None,
        dynamic: false,
        receiver_hint,
    });
}

fn extract_scoped_identifier_reference(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if let Some(parent) = ctx.parent() {
        if matches!(
            parent.kind(),
            "scoped_identifier" | "scoped_type_identifier"
        ) || (parent.kind() == "call_expression"
            && parent
                .child_by_field_name("function")
                .is_some_and(|f| f.id() == ctx.node.id()))
            || (parent.kind() == "generic_function"
                && parent
                    .child_by_field_name("function")
                    .is_some_and(|f| f.id() == ctx.node.id()))
            || (parent.kind() == "struct_expression"
                && parent
                    .child_by_field_name("name")
                    .is_some_and(|n| n.id() == ctx.node.id()))
            || (parent.kind() == "macro_invocation"
                && parent
                    .child_by_field_name("macro")
                    .is_some_and(|m| m.id() == ctx.node.id()))
        {
            return;
        }
    }
    let mut anc = ctx.parent();
    while let Some(node) = anc {
        match node.kind() {
            "use_declaration"
            | "attribute_item"
            | "meta_item"
            | "type_arguments"
            | "visibility_modifier" => return,
            "function_item" | "source_file" | "impl_item" | "trait_item" | "mod_item" => break,
            _ => anc = node.parent(),
        }
    }
    let raw = patterns::path_without_generics(ctx.node, ctx.source);
    let raw = raw.as_str();
    if raw.is_empty()
        || raw.starts_with("Self::")
        || raw.starts_with("std::")
        || raw.starts_with("core::")
        || raw.starts_with("alloc::")
    {
        return;
    }
    relations::reference(facts, ctx.owner, raw, "references", ctx.line());
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&RUST];
