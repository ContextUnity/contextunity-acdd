//! Single-pass AST parsing and tree extraction helpers.

use super::syntax::ScopeBindings;
use super::visitor;
use crate::languages::{
    context::{FileContext, LanguageContext},
    dependency_registry::DependencyRegistry,
    profile::language_profile::{LanguageProfile, TreeExtractor},
    routes, types,
};
use crate::models::{tags::NodeKind, Facts};
use crate::typed_facts::{FlowStore, TypedFacts};
use acdd_core::contracts::facts::FileRole;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::sync::Arc;
use tree_sitter::{Node as Syntax, Tree};

pub(crate) use crate::languages::profile::language_profile::TreeExtractArgs as TreeExtractContext;

pub(crate) fn compact_node_details(facts: &mut Facts, path: &str) {
    let mut declarations_per_line = HashMap::new();
    for node in facts
        .nodes
        .iter()
        .filter(|node| node.path == path && node.kind != NodeKind::Module)
    {
        *declarations_per_line.entry(node.line).or_insert(0usize) += 1;
    }
    for node in facts.nodes.iter_mut().filter(|node| node.path == path) {
        let shares_line = declarations_per_line
            .get(&node.line)
            .is_some_and(|count| *count > 1);
        node.compact_details(shares_line);
    }
}

pub(crate) fn clear_direct_module_markers(facts: &mut Facts) {
    for node in facts.nodes_mut() {
        node.take_detail("entrypoint_direct_module");
    }
}

pub(crate) fn extract_tree(
    profile: &dyn LanguageProfile,
    root: Syntax<'_>,
    path: &str,
    source: &str,
    module: &str,
    facts: &mut Facts,
) {
    let registry = DependencyRegistry::bundled_framework_rules();
    let language_context = registry.language_context_for_path(path);
    extract_tree_with_language_context(
        TreeExtractContext {
            profile,
            root,
            path,
            source,
            module,
            owner: &format!("module:{path}"),
            language_context: &language_context,
            file_role: acdd_core::file_roles::classify_path(path),
        },
        facts,
        None,
    );
    if profile.id() == "python" {
        clear_direct_module_markers(facts);
    }
    facts.semantic.mark_complete();
    compact_node_details(facts, path);
}

pub(crate) fn extract_tree_with_language_context(
    ctx: TreeExtractContext<'_, '_>,
    facts: &mut Facts,
    flows: Option<&mut FlowStore>,
) -> ScopeBindings {
    let rule_ir = ctx
        .language_context
        .rule_ir
        .bind(&ctx.root.language(), ctx.language_context);
    let route_context = if ctx.profile.route_extraction_enabled() {
        let syntax = ctx
            .profile
            .syntax_grammar_spec_for_language(&ctx.root.language())
            .and_then(|spec| spec.compile_cached(&ctx.root.language()).ok());
        routes::RouteContext::prepare(ctx.root, ctx.source, ctx.language_context, syntax)
    } else {
        routes::RouteContext::default()
    };
    visitor::model::SinglePassExtractor {
        source: ctx.source,
        path: ctx.path,
        profile: ctx.profile,
        language_context: ctx.language_context,
        rule_ir,
        route_context,
        file: FileContext {
            file_role: ctx.file_role,
            ..ctx
                .profile
                .prepare_with_context(ctx.root, ctx.source, ctx.language_context)
        },
        module: ctx.module,
        offset: 0,
        symbols: HashMap::new(),
        ids: facts.nodes.iter().map(|n| n.id.clone()).collect(),
        flows,
    }
    .visit(ctx.root, &mut Vec::new(), ctx.owner, facts)
}

fn parser_slot(profile_id: &'static str, path: &str) -> &'static str {
    match profile_id {
        "python" => "python",
        "rust" => "rust",
        "html" => "html",
        "javascript" => "javascript",
        "vue" | "typescript" if path.ends_with(".tsx") => "typescript-tsx",
        "vue" | "typescript"
            if path.ends_with(".js")
                || path.ends_with(".jsx")
                || path.ends_with(".mjs")
                || path.ends_with(".cjs") =>
        {
            "javascript"
        }
        "vue" | "typescript" => "typescript",
        active_profile => active_profile,
    }
}

fn validate_profile(profile: &dyn LanguageProfile) -> Result<()> {
    anyhow::ensure!(
        crate::models::tags::LanguageId::parse(profile.id()).is_some(),
        "unsupported language profile: {}",
        profile.id()
    );
    Ok(())
}

pub(super) fn parse_tree(profile: &dyn LanguageProfile, path: &str, source: &str) -> Result<Tree> {
    validate_profile(profile)?;
    let grammar = profile.grammar(path);
    if let Some(spec) = profile.syntax_grammar_spec_for_language(&grammar) {
        spec.compile_cached(&grammar)?;
    }
    types::with_warm_parser(parser_slot(profile.id(), path), grammar, |parser| {
        parser.parse(source, None)
    })?
    .context("Tree-sitter parse cancelled")
}

/// Locates sorted UTF-8 byte ranges for syntax nodes matching `kind`, `start` (1-based line), and
/// `name`, naming each candidate through [`LanguageProfile::declared_name`] in its own module and
/// enclosing declaration scopes exactly as extraction stored it.
pub(crate) fn find_symbol_byte_ranges(
    profile: &dyn LanguageProfile,
    path: &str,
    text: &str,
    kind: &str,
    start: usize,
    name: &str,
) -> Result<Vec<std::ops::Range<usize>>> {
    let mut parser = profile.create_parser(path)?;
    parser.set_timeout_micros(2_000_000);
    let tree = parser
        .parse(text, None)
        .context("source preview parse exceeds time budget")?;
    let module = profile.module_name_for_source(path, text);
    // Each entry carries the depth of its enclosing declaration scopes: DFS order keeps `scopes`
    // below that depth equal to the entry's ancestors.
    let mut stack = vec![(tree.root_node(), 0)];
    let mut scopes = Vec::new();
    let mut matches = Vec::new();
    while let Some((syntax, depth)) = stack.pop() {
        if syntax.start_position().row + 1 > start || syntax.end_position().row + 1 < start {
            continue;
        }
        scopes.truncate(depth);
        if let Some(symbol) = profile.symbol_with_source(syntax, text) {
            let candidate = profile
                .declared_name(syntax, text, (path, &module, &scopes))
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    let line = syntax.start_position().row + 1;
                    format!("anonymous@{}:{}", line, syntax.start_position().column + 1)
                });
            if syntax.start_position().row + 1 == start && symbol == kind && candidate == name {
                matches.push(syntax.byte_range());
            }
            scopes.push(candidate);
        }
        let mut cursor = syntax.walk();
        stack.extend(
            syntax
                .named_children(&mut cursor)
                .map(|child| (child, scopes.len())),
        );
    }
    matches.sort_by_key(|range| range.start);
    Ok(matches)
}

/// Parses one source file into indexed facts.
pub fn parse_file(
    profile: &dyn LanguageProfile,
    path: &str,
    source: &str,
    module: &str,
    facts: &mut Facts,
) -> Result<()> {
    validate_profile(profile)?;
    match profile.id() {
        #[cfg(feature = "lang-html")]
        "html" => parse_embedded_file(
            path,
            source,
            module,
            facts,
            crate::languages::markup::html::extract_typed_with_context,
        ),
        #[cfg(feature = "lang-vue")]
        "vue" if source.contains("<script") || source.contains("<template") => parse_embedded_file(
            path,
            source,
            module,
            facts,
            crate::languages::markup::vue::extract_typed,
        ),
        _ if !profile.has_grammar() => profile.extract_file(path, source, module, facts),
        _ => {
            let tree = parse_tree(profile, path, source)?;
            extract_tree(profile, tree.root_node(), path, source, module, facts);
            Ok(())
        }
    }
}

#[cfg(any(feature = "lang-html", feature = "lang-vue"))]
type EmbeddedExtractor = fn(
    &str,
    &str,
    &str,
    &mut TypedFacts,
    &Arc<LanguageContext>,
    FileRole,
    TreeExtractor,
) -> Result<()>;

#[cfg(any(feature = "lang-html", feature = "lang-vue"))]
fn parse_embedded_file(
    path: &str,
    source: &str,
    module: &str,
    facts: &mut Facts,
    extract_fn: EmbeddedExtractor,
) -> Result<()> {
    let registry = DependencyRegistry::bundled_framework_rules();
    let rules = registry.language_context_for_path(path);
    let mut typed = TypedFacts {
        facts: std::mem::take(facts),
        flows: FlowStore::default(),
    };
    extract_fn(
        path,
        source,
        module,
        &mut typed,
        &rules,
        acdd_core::file_roles::classify_path(path),
        extract_tree_with_language_context,
    )?;
    typed.facts.semantic.mark_complete();
    compact_node_details(&mut typed.facts, path);
    *facts = typed.into_public();
    Ok(())
}

pub(crate) fn parse_file_typed(
    profile: &dyn LanguageProfile,
    path: &str,
    source: &str,
    module: &str,
    typed: &mut TypedFacts,
    language_context: &Arc<LanguageContext>,
    file_role: FileRole,
) -> Result<()> {
    let tree = parse_tree(profile, path, source)?;
    let (facts, flows) = typed.parts_mut();
    extract_tree_with_language_context(
        TreeExtractContext {
            profile,
            root: tree.root_node(),
            path,
            source,
            module,
            owner: &format!("module:{path}"),
            language_context,
            file_role,
        },
        facts,
        Some(flows),
    );
    typed.project_named_selectors();
    Ok(())
}
