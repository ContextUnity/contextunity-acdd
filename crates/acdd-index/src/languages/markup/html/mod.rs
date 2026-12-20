use crate::ast::syntax::{text, Syntax};
use crate::languages::context::LanguageContext;
use crate::languages::manifests;
use crate::languages::profile::{
    imports::ImportLinker,
    language_profile::{LanguageProfile, TreeExtractArgs, TreeExtractor},
    references::ReferenceLinker,
    type_resolution::TypeLinker,
    value_flow::ValueFlowLinker,
    LanguageLinker, GENERIC_LINKER,
};
use crate::languages::template::{TemplateMasker, TemplateTagKind};
use crate::languages::types::{
    module_stem, with_warm_parser, AstSearchCapabilities, ImportPath, LanguageFamily, SyntaxContext,
};
use crate::models::Facts;
use acdd_core::contracts::facts::FileRole;
use anyhow::{Context, Result};
use std::path::Path;
use std::sync::Arc;

mod common;
mod javascript;
mod request_attributes;
mod template_tags;
use common::{
    attribute_value, find_attribute, for_each_tag_attribute, is_html_entity, source_node,
    NodeFields,
};
use request_attributes::{extract_request_attributes, request_url_status};
use serde_json::{json, Value};
pub(crate) use template_tags::valid_template_name;
use template_tags::{
    directory_matches_path, emit_template_expression, emit_template_filters,
    process_statement_template_tag, select_tag_dialect, StatementTagMeta,
};

struct Html;
static HTML: Html = Html;
pub(crate) struct HtmlLinker;
pub(crate) static HTML_LINKER: HtmlLinker = HtmlLinker;

impl ImportLinker for HtmlLinker {
    fn reference_extension_factory<'a>(
        &self,
        input: &crate::linker::traits::ReferenceWorkspace<'a>,
    ) -> Option<Box<dyn crate::linker::traits::ReferenceExtensionFactory<'a> + 'a>> {
        Some(Box::new(
            crate::linker::html::reference_phase::WorkspaceReferences::new(input),
        ))
    }
    fn allows_multi_file_modules(&self) -> bool {
        true
    }
    fn module_namespaces(
        &self,
        profile: &dyn LanguageProfile,
        node: &crate::models::Node,
        dependencies: &crate::languages::dependency_registry::DependencyRegistry,
        out: &mut Vec<String>,
    ) {
        GENERIC_LINKER.module_namespaces(profile, node, dependencies, out);
    }
    fn resolve_import<'ctx, 'a, 'input>(
        &self,
        context: &mut crate::languages::import_context::ImportContext<'ctx, 'a, 'input>,
    ) -> crate::languages::profile::imports::ImportResolution<'a> {
        GENERIC_LINKER.resolve_import(context)
    }

    fn import_edge_owner<'a>(
        &self,
        owner: &'a crate::models::Node,
        by_id: &hashbrown::HashMap<crate::interner::SymbolId, &'a crate::models::Node>,
        interner: &crate::interner::LinkerInterner<'a>,
        path: &str,
    ) -> Option<&'a str> {
        use crate::models::{
            details::NodeDetailKey,
            tags::{LanguageId, NodeKind},
        };
        let delegates = owner.language == LanguageId::Html
            || (owner.kind == NodeKind::TemplateScope
                && owner.detail_entry(NodeDetailKey::EMBEDDED_LANGUAGE)
                    == LanguageId::Javascript.as_str());
        delegates
            .then(|| {
                owner
                    .detail_entry(NodeDetailKey::HTML_IMPORT_OWNER)
                    .as_str()
            })
            .flatten()
            .filter(|id| {
                interner.lookup_node(by_id, id).is_some_and(|n| {
                    n.kind == NodeKind::Module && n.language == LanguageId::Html && n.path == path
                })
            })
    }
    fn required_configuration_facts(
        &self,
        facts: &std::collections::BTreeMap<String, crate::typed_facts::TypedFacts>,
        catalog: &[(&str, &str)],
        dependencies: &crate::languages::dependency_registry::DependencyRegistry,
    ) -> std::collections::BTreeSet<String> {
        crate::linker::html::templates::required_full_facts(facts, catalog, dependencies)
    }
}

impl ReferenceLinker for HtmlLinker {
    #[cfg(feature = "lang-typescript")]
    fn object_ownership<'a>(
        &self,
        node: &crate::models::Node,
        flows: Option<
            &hashbrown::HashMap<crate::interner::SymbolId, &'a crate::typed_facts::FlowState>,
        >,
        interner: &crate::interner::LinkerInterner<'_>,
        rules: &[crate::languages::manifests::syntax::SyntaxRule],
    ) -> Option<&'a crate::semantic::types::framework_facts::ObjectOwnershipFact> {
        crate::linker::typescript::profile_linker::TYPESCRIPT_LINKER
            .object_ownership(node, flows, interner, rules)
    }
    #[cfg(feature = "lang-typescript")]
    fn lexical_this_calls<'a, 'b>(
        &self,
        facts: &'a crate::models::Facts,
        references: &'b [crate::models::Reference],
        flows: Option<
            &hashbrown::HashMap<crate::interner::SymbolId, &'a crate::typed_facts::FlowState>,
        >,
        interner: &crate::interner::LinkerInterner<'_>,
        rules: &[crate::languages::manifests::syntax::SyntaxRule],
    ) -> hashbrown::HashSet<(&'b str, usize, usize, &'b str)> {
        crate::linker::typescript::profile_linker::TYPESCRIPT_LINKER
            .lexical_this_calls(facts, references, flows, interner, rules)
    }
    #[cfg(feature = "lang-typescript")]
    fn returned_object_field_writes<'a, 'b>(
        &self,
        profile: &dyn LanguageProfile,
        references: &'b [crate::models::Reference],
        by_id: &hashbrown::HashMap<crate::interner::SymbolId, &'a crate::models::Node>,
        interner: &crate::interner::LinkerInterner<'_>,
    ) -> hashbrown::HashSet<(&'a str, &'b str)> {
        crate::linker::typescript::profile_linker::TYPESCRIPT_LINKER
            .returned_object_field_writes(profile, references, by_id, interner)
    }
    fn template_lexical_reference(
        &self,
        phase: &mut crate::linker::traits::ReferencePhase<'_, '_>,
        first: &str,
        component: Option<&crate::models::Node>,
    ) -> bool {
        phase.resolve_lexical_binding(first, component, self, "Vue template lexical binding in")
    }
    fn reference_profile<'a>(
        &self,
        profile: &'a dyn LanguageProfile,
        reference: &crate::models::Reference,
        by_id: &hashbrown::HashMap<crate::interner::SymbolId, &crate::models::Node>,
        interner: &crate::interner::LinkerInterner<'_>,
    ) -> &'a dyn LanguageProfile {
        crate::linker::html::scripts::reference_profile(Some(profile), reference, by_id, interner)
            .unwrap_or(profile)
    }
    fn allows_typed_member_read(&self, known_receiver: bool) -> bool {
        !known_receiver
    }
    fn special_reference(&self, phase: &mut crate::linker::traits::ReferencePhase<'_, '_>) -> bool {
        phase.resolve_extension()
    }

    fn template_builtin(
        &self,
        expression: &str,
        rules: &[&crate::languages::manifests::syntax::SyntaxRule],
    ) -> Option<String> {
        expression
            .starts_with("template.")
            .then(|| crate::linker::html::templates::builtin_evidence(expression, rules))
    }

    fn platform_builtin_origin<'a>(
        &self,
        profile: &dyn LanguageProfile,
        first: &str,
        configured: Option<&'a str>,
    ) -> Option<&'a str> {
        crate::linker::javascript::resolution::builtin_origin(first, Some(profile), configured)
    }

    fn script_receiver_syntax(&self) -> bool {
        cfg!(feature = "lang-typescript")
    }

    fn builtin_origin(&self) -> Option<&'static str> {
        Some("JavaScript/Web platform")
    }
    fn is_local_unverified_request(
        &self,
        node: &crate::models::Node,
        flow: &crate::semantic::types::model::ValueFlowFacts,
        path: &str,
        dependencies: &crate::languages::dependency_registry::DependencyRegistry,
    ) -> bool {
        crate::linker::html::relations::is_request(node, flow, path, dependencies)
    }
}

impl TypeLinker for HtmlLinker {
    fn normalize_dom_receiver<'a>(&self, receiver: &'a str) -> &'a str {
        #[cfg(feature = "lang-typescript")]
        {
            crate::languages::programming::typescript::typed_dom_receiver(receiver)
                .unwrap_or(receiver)
        }
        #[cfg(not(feature = "lang-typescript"))]
        {
            receiver
        }
    }
    fn dom_property_type(&self, receiver: &str, member: &str) -> Option<&'static str> {
        #[cfg(feature = "lang-typescript")]
        {
            crate::languages::programming::typescript::typed_dom_property(receiver, member)
        }
        #[cfg(not(feature = "lang-typescript"))]
        {
            let _ = (receiver, member);
            None
        }
    }
}

impl ValueFlowLinker for HtmlLinker {}

impl LanguageLinker for HtmlLinker {}
/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&HTML];

#[cfg_attr(
    feature = "lang-typescript",
    expect(
        clippy::unnecessary_wraps,
        reason = "the Option is the cfg stub contract when lang-typescript is disabled"
    )
)]
fn javascript_profile() -> Option<&'static dyn LanguageProfile> {
    #[cfg(feature = "lang-typescript")]
    {
        Some(&crate::languages::programming::typescript::JAVASCRIPT)
    }
    #[cfg(not(feature = "lang-typescript"))]
    {
        None
    }
}

impl LanguageProfile for Html {
    fn id(&self) -> &'static str {
        "html"
    }
    fn inline_script_language(&self) -> Option<&'static str> {
        Some(crate::models::tags::LanguageId::Javascript.as_str())
    }
    fn diagnostic_scope(&self) -> &'static str {
        if crate::languages::by_id(crate::models::tags::LanguageId::Javascript.as_str()).is_some() {
            "HTML grammar and executable inline JavaScript; styles and template expressions are not checked"
        } else {
            "HTML grammar only; inline JavaScript requires the JavaScript profile"
        }
    }
    fn flags(&self) -> crate::languages::profile::language_profile::ProfileFlags {
        crate::languages::profile::language_profile::ProfileFlags::TEMPLATE_LANGUAGE
    }
    fn template_provider_family(&self) -> Option<LanguageFamily> {
        Some(LanguageFamily("python"))
    }
    fn resolve_template_target(
        &self,
        owner: &str,
        symbol: &str,
        context: &LanguageContext,
    ) -> Option<String> {
        local_template_target(owner, symbol, context)
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("javascript")
    }
    fn manifest_filenames(&self) -> &'static [&'static str] {
        javascript_profile().map_or(&[], |profile| profile.manifest_filenames())
    }
    fn extract_manifest_dependencies(&self, filename: &str, content: &str) -> Vec<String> {
        javascript_profile().map_or_else(Vec::new, |profile| {
            profile.extract_manifest_dependencies(filename, content)
        })
    }
    fn is_stdlib(&self, module: &str) -> bool {
        javascript_profile().is_some_and(|profile| profile.is_stdlib(module))
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["html", "htm", "j2"]
    }
    fn module_name(&self, path: &str) -> String {
        path.replace('/', ".")
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        tree_sitter_html::language()
    }
    fn symbol_kind(&self, _kind: &str) -> Option<&'static str> {
        None
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "html"
    }
    fn syntax_grammar_spec(&self) -> Option<&'static crate::languages::types::SyntaxGrammarSpec> {
        static SPEC: crate::languages::types::SyntaxGrammarSpec =
            crate::languages::types::SyntaxGrammarSpec {
                imports: &["start_tag", "self_closing_tag"],
                pattern_wrappers: &["document"],
                comments: &["comment"],
                ..crate::languages::types::SyntaxGrammarSpec::DEFAULT
            };
        Some(&SPEC)
    }
    fn ast_search_capabilities(&self) -> AstSearchCapabilities {
        AstSearchCapabilities {
            attribute_kinds: &["attribute"],
            valid_examples: &[
                "<main><button disabled></button></main>",
                "<a href=\"#\">link</a>",
            ],
            diagnostic_hint: "Use a complete HTML element or document pattern.",
            ..AstSearchCapabilities::default()
        }
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() != "start_tag" && ctx.node.kind() != "self_closing_tag" {
            return;
        }
        let Some(tag_name) = ctx.node.named_child(0).map(|node| text(node, ctx.source)) else {
            return;
        };
        let attribute = if tag_name.eq_ignore_ascii_case("script") {
            if !javascript_type(attribute_value(ctx.node, ctx.source, "type").unwrap_or("")) {
                return;
            }
            "src"
        } else if tag_name.eq_ignore_ascii_case("link") {
            "href"
        } else {
            return;
        };
        let Some(value) = attribute_value(ctx.node, ctx.source, attribute) else {
            return;
        };
        let value = value.split(['?', '#']).next().unwrap_or("");
        if value.is_empty() || value.contains(":") || value.starts_with("//") {
            return;
        }
        if !matches!(
            Path::new(value)
                .extension()
                .and_then(|extension| extension.to_str()),
            Some("js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts")
        ) {
            return;
        }
        let module = if value.starts_with('.') || value.starts_with('/') {
            value.to_owned()
        } else {
            format!("./{value}")
        };
        ctx.import(facts, module.clone(), None, Some(module));
        if tag_name.eq_ignore_ascii_case("script")
            && !attribute_value(ctx.node, ctx.source, "type")
                .is_some_and(|script_type| script_type.eq_ignore_ascii_case("module"))
            && find_attribute(ctx.node, ctx.source, "async", |_| ()).is_none()
            && find_attribute(ctx.node, ctx.source, "defer", |_| ()).is_none()
            && request_url_status(value, "") == "local_unverified"
        {
            if let Some(reference) = facts.references.last_mut() {
                reference.set_receiver_hint(crate::models::ReceiverHint::HtmlClassicScriptSource);
            }
        }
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
        if module.starts_with('/') {
            return Some(ImportPath {
                namespace: module_stem(module.trim_start_matches('/')).replace('/', "."),
                relative: true,
                symbol_path: false,
            });
        }
        javascript_profile()?.normalize_import_with_root(root, owner, module)
    }
    fn external_import(&self, module: &str) -> Option<&'static str> {
        if module.starts_with("https://") || module.starts_with("http://") {
            Some("remote JavaScript module")
        } else {
            javascript_profile().and_then(|profile| profile.external_import(module))
        }
    }
    fn builtin(&self, name: &str) -> bool {
        javascript_profile().is_some_and(|profile| profile.builtin(name))
    }

    fn finish(&self, facts: &mut Facts) {
        javascript::finish(facts);
    }
}

fn stamp_dialect_rule_origin(
    rule: &manifests::syntax::SyntaxRule,
    first_reference: usize,
    first_node: usize,
    facts: &mut Facts,
) {
    let origin = crate::semantic::types::framework_facts::ExtractionRuleOrigin {
        pack: rule.pack.clone(),
        rule: rule.id.to_string(),
    };
    for reference in &mut facts.references_mut()[first_reference..] {
        if reference.receiver_hint.is_none() {
            reference.receiver_hint = Some(crate::models::ReceiverHint::ConfiguredReference {
                origin: origin.clone(),
            });
        }
    }
    facts.defer_flows_from(first_node);
    for node in &mut facts.nodes_mut()[first_node..] {
        *node.detail_entry_mut(crate::models::details::NodeDetailKey::VALUE_FLOW) =
            json!(crate::semantic::types::model::ValueFlowFacts {
                framework: Some(Box::new(
                    crate::semantic::types::model::FrameworkScopeFacts {
                        facts: vec![crate::semantic::types::model::FrameworkFact::RuleOrigin(
                            origin.clone()
                        )],
                        ..Default::default()
                    }
                )),
                ..Default::default()
            });
    }
}

fn preprocess_template<'a>(
    source: &'a str,
    path: &str,
    module: &str,
    facts: &mut Facts,
    rules: &LanguageContext,
) -> std::borrow::Cow<'a, str> {
    let dialects: Vec<_> = rules
        .syntax_rules
        .iter()
        .filter_map(|rule| {
            let manifests::syntax::SyntaxOperation::TemplateDialect { dialect } = &rule.operation
            else {
                return None;
            };
            Some((rule, dialect))
        })
        .collect();
    let owned: Vec<_> = dialects
        .iter()
        .copied()
        .filter(|(_, dialect)| directory_matches_path(path, &dialect.directory))
        .collect();
    let named_route_rules: Vec<_> = rules
        .syntax_rules
        .iter()
        .filter_map(|rule| {
            let manifests::syntax::SyntaxOperation::TemplateNamedRoute {
                tag: configured,
                expression_prefix,
            } = &rule.operation
            else {
                return None;
            };
            Some((rule, configured, expression_prefix))
        })
        .collect();
    let mut nested_scope = 0usize;
    TemplateMasker::mask(
        source,
        |tag| {
            if !tag.closed || tag.kind == TemplateTagKind::Comment {
                return;
            }
            let first_reference = facts.references.len();
            let first_node = facts.nodes.len();
            let content = tag.content.trim();
            let directive = content.split_whitespace().next().unwrap_or("");
            let dialect = select_tag_dialect(tag.kind, directive, &dialects, &owned);
            if tag.kind == TemplateTagKind::Statement {
                process_statement_template_tag(
                    StatementTagMeta {
                        path,
                        module,
                        content,
                        directive,
                        line: tag.line,
                    },
                    facts,
                    &named_route_rules,
                    dialect,
                    &mut nested_scope,
                );
            } else if dialect.is_some()
                && tag.kind == TemplateTagKind::Interpolation
                && nested_scope == 0
            {
                emit_template_expression(path, content, tag.line, facts);
            }
            if let Some((rule, _)) = dialect {
                emit_template_filters(content, path, tag.line, facts);
                stamp_dialect_rule_origin(rule, first_reference, first_node, facts);
            }
        },
        Some(|slice| !is_html_entity(slice)),
    )
}

/// Resolves a local template target path relative to an owner.
pub(crate) fn local_template_target(
    owner: &str,
    target: &str,
    rules: &LanguageContext,
) -> Option<String> {
    let target = target.strip_prefix("./").unwrap_or(target);
    if target.is_empty()
        || target.contains([':', '\\'])
        || target
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    let mut roots = std::collections::BTreeSet::new();
    for rule in &rules.syntax_rules {
        let manifests::syntax::SyntaxOperation::TemplateDialect { dialect } = &rule.operation
        else {
            continue;
        };
        let prefix = format!("{}/", dialect.directory);
        let middle = format!("/{prefix}");
        if owner.starts_with(&prefix) {
            roots.insert(prefix);
        } else if let Some(index) = owner.rfind(&middle) {
            roots.insert(owner[..index + middle.len()].to_owned());
        }
    }
    if roots.len() > 1 {
        return None;
    }
    let root = roots.into_iter().next();
    let template_root = root
        .as_deref()
        .unwrap_or_else(|| owner.rsplit_once('/').map_or("", |(parent, _)| parent));
    if template_root.is_empty() {
        Some(target.to_owned())
    } else if template_root.ends_with('/') {
        Some(format!("{template_root}{target}"))
    } else {
        Some(format!("{template_root}/{target}"))
    }
}

fn record_tag_activation_signals(
    tag: Syntax<'_>,
    source: &str,
    keys: &manifests::semantic::SyntaxActivationKeys,
    facts: &mut Facts,
) {
    if keys.is_empty() {
        return;
    }
    let Ok(()) = for_each_tag_attribute(tag, |attribute| -> Result<_, std::convert::Infallible> {
        let Some(name_node) = attribute.named_child(0) else {
            return Ok(std::ops::ControlFlow::Continue(()));
        };
        let raw = text(name_node, source);
        let matched = keys
            .exact_attributes
            .iter()
            .find(|exact| raw.eq_ignore_ascii_case(exact.as_str()))
            .or_else(|| {
                keys.attribute_prefixes.iter().find(|prefix| {
                    raw.get(..prefix.len())
                        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_str()))
                })
            });
        if let Some(key) = matched {
            facts.activation_signals.record([key.clone()]);
        }
        Ok(std::ops::ControlFlow::Continue(()))
    });
}

fn executable_script(node: Syntax<'_>, source: &str) -> bool {
    let mut cursor = node.walk();
    let Some(tag) = node
        .named_children(&mut cursor)
        .find(|n| n.kind() == "start_tag")
    else {
        return false;
    };
    let mut cursor = tag.walk();
    for attribute in tag
        .named_children(&mut cursor)
        .filter(|n| n.kind() == "attribute")
    {
        let Some(name) = attribute.named_child(0).map(|n| text(n, source)) else {
            continue;
        };
        if name.eq_ignore_ascii_case("src") {
            return false;
        }
        if name.eq_ignore_ascii_case("type") {
            let value = attribute
                .named_child(1)
                .map(|n| text(n, source))
                .unwrap_or("");
            let value = value.trim_matches(['\'', '"']).trim();
            if !javascript_type(value) {
                return false;
            }
        }
    }
    true
}

fn javascript_type(value: &str) -> bool {
    [
        "",
        "module",
        "text/javascript",
        "application/javascript",
        "text/ecmascript",
        "application/ecmascript",
    ]
    .iter()
    .any(|mime| value.eq_ignore_ascii_case(mime))
}

fn try_extract_script_fragment(path: &str, parse_input: &str, facts: &mut Facts) -> bool {
    let is_script_fragment = (path.contains("_script") || path.contains("script"))
        && !parse_input.contains("<html")
        && !parse_input.contains("<div")
        && !parse_input.contains("<body")
        && !parse_input.contains("<template")
        && !parse_input.contains("<script");
    if !is_script_fragment {
        return false;
    }
    let Some(javascript) = javascript_profile() else {
        return false;
    };
    let mut wrapped = String::with_capacity(parse_input.len() + 8);
    wrapped.push_str("({\n");
    wrapped.push_str(parse_input);
    wrapped.push_str("\n})");
    let Ok(Some(tree)) = with_warm_parser(javascript.id(), javascript.grammar(path), |parser| {
        parser.parse(&wrapped, None)
    }) else {
        return false;
    };
    let owner = format!("module:{path}");
    let file = javascript.prepare(tree.root_node(), &wrapped);
    let mut nodes = vec![tree.root_node()];
    while let Some(node) = nodes.pop() {
        javascript.extract_imports(
            &SyntaxContext::new(node, &wrapped, &owner, 0, &file.state),
            facts,
        );
        let mut cursor = node.walk();
        nodes.extend(node.named_children(&mut cursor));
    }
    true
}

fn record_script_island_scope(
    context: &mut javascript::ScriptExtraction<'_>,
    node: Syntax<'_>,
    body: Syntax<'_>,
    path: &str,
    source: &str,
    module: &str,
) {
    let first_full_line = body.start_position().row
        + if body.start_position().column == 0 {
            1
        } else {
            2
        };
    let last_full_line = body.end_position().row;
    let exclusive_inline = if node.start_position().row == node.end_position().row {
        let line_start = source[..node.start_byte()]
            .rfind('\n')
            .map_or(0, |index| index + 1);
        let line_end = source[node.end_byte()..]
            .find('\n')
            .map_or(source.len(), |index| node.end_byte() + index);
        source[line_start..line_end].trim() == text(node, source).trim()
    } else {
        false
    };
    if first_full_line <= last_full_line || exclusive_inline {
        let island_id = format!("html-js-island:{path}:{}", body.start_byte());
        context.facts.push_node(source_node(
            path,
            "javascript",
            NodeFields {
                id: island_id,
                kind: "island_scope".into(),
                name: "JavaScript script island".into(),
                qualname: format!("{module}.script@{}", body.start_byte()),
                line: if exclusive_inline {
                    node.start_position().row + 1
                } else {
                    first_full_line
                },
                end_line: if exclusive_inline {
                    node.end_position().row + 1
                } else {
                    last_full_line
                },
                details: Value::Null,
            },
        ));
    }
}

fn extract_embedded_scripts(
    context: &mut javascript::ScriptExtraction<'_>,
    root: Syntax<'_>,
    path: &str,
    source: &str,
    module: &str,
    activation_keys: &manifests::semantic::SyntaxActivationKeys,
    html_request_rules: &[&manifests::syntax::SyntaxRule],
) -> Result<()> {
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if matches!(node.kind(), "start_tag" | "self_closing_tag") {
            record_tag_activation_signals(node, source, activation_keys, context.facts);
            for rule in html_request_rules {
                extract_request_attributes(node, source, path, module, context.facts, rule);
            }
            javascript::extract_handlers(context, node)?;
        }
        if node.kind() == "script_element" && executable_script(node, source) {
            let mut cursor = node.walk();
            if let Some(start_tag) = node
                .named_children(&mut cursor)
                .find(|n| n.kind() == "start_tag")
            {
                record_tag_activation_signals(start_tag, source, activation_keys, context.facts);
            }
            let mut cursor = node.walk();
            for body in node
                .named_children(&mut cursor)
                .filter(|n| n.kind() == "raw_text")
            {
                javascript::extract_island(
                    context,
                    javascript::Island {
                        start: body.start_byte(),
                        end: body.end_byte(),
                        position: body.start_position(),
                        kind: javascript::script_kind(node, source),
                        object_literal: false,
                    },
                )?;
                record_script_island_scope(context, node, body, path, source, module);
            }
            continue;
        }
        let mut cursor = node.walk();
        pending.extend(node.named_children(&mut cursor));
    }
    Ok(())
}

fn extract_file_impl(
    path: &str,
    source: &str,
    module: &str,
    typed: &mut crate::typed_facts::TypedFacts,
    rules: &Arc<LanguageContext>,
    file_role: FileRole,
    tree_extract: TreeExtractor,
) -> Result<()> {
    let (facts, mut flows) = (&mut typed.facts, Some(&mut typed.flows));
    let has_template_tags = source.contains("{%")
        || source.contains("{{")
        || source.contains("{#")
        || source.contains('&');
    let parsed_source = if has_template_tags {
        preprocess_template(source, path, module, facts, rules)
    } else {
        std::borrow::Cow::Borrowed(source)
    };
    let parse_input = parsed_source.as_ref();
    if try_extract_script_fragment(path, parse_input, facts) {
        return Ok(());
    }
    let tree = with_warm_parser("html", tree_sitter_html::language(), |parser| {
        parser.parse(parse_input, None)
    })?
    .context("HTML parse cancelled")?;
    let err_count = facts.errors.len();
    tree_extract(
        TreeExtractArgs {
            profile: &HTML,
            root: tree.root_node(),
            path,
            source,
            module,
            owner: &format!("module:{path}"),
            language_context: rules,
            file_role,
        },
        facts,
        flows.as_deref_mut(),
    );
    if has_template_tags {
        facts.errors.truncate(err_count);
    }
    let html_request_rules: Vec<_> = rules
        .syntax_rules
        .iter()
        .filter(|rule| {
            matches!(
                rule.operation,
                manifests::syntax::SyntaxOperation::HtmlRequestAttributes { .. }
            )
        })
        .collect();
    let activation_keys = rules.syntax_activation_keys();
    let javascript_profile = javascript_profile();
    let mut global_scope = None;
    if let Some(profile) = javascript_profile {
        with_warm_parser("javascript", tree_sitter_javascript::language(), |parser| {
            let mut context = javascript::ScriptExtraction {
                profile,
                parser,
                path,
                source,
                module,
                global_scope: &mut global_scope,
                facts,
                flows,
                rules,
                file_role,
                tree_extract,
            };
            extract_embedded_scripts(
                &mut context,
                tree.root_node(),
                path,
                source,
                module,
                activation_keys,
                &html_request_rules,
            )
        })??;
    } else {
        let mut pending = vec![tree.root_node()];
        while let Some(node) = pending.pop() {
            if matches!(node.kind(), "start_tag" | "self_closing_tag") {
                record_tag_activation_signals(node, source, activation_keys, facts);
                for rule in &html_request_rules {
                    extract_request_attributes(node, source, path, module, facts, rule);
                }
            }
            let mut cursor = node.walk();
            pending.extend(node.named_children(&mut cursor));
        }
    }
    // Reuse the already parsed filter occurrences for compact cached-provider
    // selection. These selectors are internal; the original reference remains
    // the sole owner of its edge and coverage row.
    let mut selectors = Vec::new();
    for rule in rules
        .syntax_rules
        .iter()
        .filter(|rule| rule.language == "html")
    {
        let manifests::syntax::SyntaxOperation::NamedBinding {
            domain,
            binding: manifests::projections::NamedBindingForm::TemplateReference { .. },
        } = &rule.operation
        else {
            continue;
        };
        for reference in facts
            .references
            .iter()
            .filter(|reference| reference.kind == "references")
        {
            let Some(key) = reference.expression.strip_prefix("template.filter.") else {
                continue;
            };
            let mut selector = reference.clone();
            selector.expression = key.to_owned();
            selector.kind = "semantic_named_reference".into();
            selector.module = Some(domain.clone());
            selector.receiver_hint = None;
            selectors.push(selector);
        }
    }
    facts.references.extend(selectors);
    Ok(())
}

pub(crate) fn extract_typed_with_context(
    path: &str,
    source: &str,
    module: &str,
    typed: &mut crate::typed_facts::TypedFacts,
    rules: &Arc<LanguageContext>,
    file_role: FileRole,
    tree_extract: TreeExtractor,
) -> Result<()> {
    extract_file_impl(path, source, module, typed, rules, file_role, tree_extract)?;
    javascript::finish_typed(&mut typed.facts, &mut typed.flows);
    typed.project_named_selectors();
    Ok(())
}
