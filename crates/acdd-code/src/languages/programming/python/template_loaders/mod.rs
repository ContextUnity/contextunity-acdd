mod bindings;
mod static_path;

pub(super) use bindings::{binding_count, binding_counts, imported, literal};
use bindings::{single_argument, statement, unshadowed_in_function};
pub(crate) use bindings::{type_parameter_names, BindingWriteCollector, BindingWrites};

use crate::ast::syntax::{field, text};
use crate::languages::manifests::syntax::SyntaxRule;
use crate::languages::types::SyntaxContext;
use crate::models::{Facts, Node as IndexedNode};
use static_path::{static_path, StaticPath};
use std::path::Path;
use tree_sitter::Node;

fn loader_context(mut node: Node<'_>) -> Option<(Node<'_>, Option<Node<'_>>)> {
    let mut function = None;
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "function_definition" => {
                if function.replace(parent).is_some() {
                    return None;
                }
            }
            "class_definition" | "lambda" => return None,
            _ => {}
        }
        node = parent;
    }
    if node.kind() != "module" {
        return None;
    }
    if let Some(function) = function {
        let wrapper = function.parent()?;
        let wrapper = if wrapper.kind() == "decorated_definition" {
            wrapper
        } else {
            function
        };
        if wrapper.parent()?.kind() != "module" {
            return None;
        }
    }
    Some((node, function))
}

fn local_loader<'tree>(
    function: Node<'tree>,
    source: &str,
    name: &str,
    before: usize,
) -> Option<Node<'tree>> {
    let body = function.child_by_field_name("body")?;
    if binding_count(body, source, name) != 1 {
        return None;
    }
    let mut parameters = function.child_by_field_name("parameters")?.walk();
    if function
        .child_by_field_name("parameters")?
        .named_children(&mut parameters)
        .any(|parameter| {
            parameter.kind() == "identifier" && text(parameter, source) == name
                || parameter.named_child(0).is_some_and(|child| {
                    child.kind() == "identifier" && text(child, source) == name
                })
        })
    {
        return None;
    }
    let mut cursor = body.walk();
    let assignment = body
        .named_children(&mut cursor)
        .map(statement)
        .find(|item| {
            item.kind() == "assignment"
                && item.end_byte() < before
                && item
                    .child_by_field_name("left")
                    .is_some_and(|left| left.kind() == "identifier" && text(left, source) == name)
        })
        .and_then(|assignment| assignment.child_by_field_name("right"));
    assignment
}

pub(super) fn extract(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    mut for_each_rule: impl FnMut(&str, &mut dyn FnMut(&SyntaxRule)),
) {
    let Some(function) = ctx
        .node
        .child_by_field_name("function")
        .filter(|node| node.kind() == "identifier")
    else {
        return;
    };
    for_each_rule(text(function, ctx.source), &mut |rule| {
        extract_configured(ctx, facts, rule);
    });
}

fn resolve_loader_root_path(
    argument: Node<'_>,
    ctx: &SyntaxContext<'_, '_>,
    root: Node<'_>,
    local_function: Option<Node<'_>>,
    module_path: &str,
    loader_rule: (&str, &str, &str),
) -> Option<String> {
    let (provider_module, loader_export, loader_keyword) = loader_rule;
    if argument.kind() != "keyword_argument"
        || field(argument, ctx.source, "name") != Some(loader_keyword)
    {
        return None;
    }
    let loader = argument.child_by_field_name("value")?;
    let loader = if loader.kind() == "identifier" {
        local_loader(
            local_function?,
            ctx.source,
            text(loader, ctx.source),
            ctx.node.start_byte(),
        )?
    } else {
        loader
    };
    if loader.kind() != "call" {
        return None;
    }
    let provider = loader.child_by_field_name("function")?;
    if provider.kind() != "identifier"
        || !imported(
            root,
            ctx.source,
            text(provider, ctx.source),
            provider_module,
            loader_export,
            loader.start_byte(),
        )
        || !unshadowed_in_function(local_function, ctx.source, text(provider, ctx.source))
    {
        return None;
    }
    static_path(
        single_argument(loader)?,
        root,
        local_function,
        ctx.source,
        module_path,
        16,
    )
    .map(StaticPath::into_string)
}

fn extract_configured(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    syntax_rule: &crate::languages::manifests::syntax::SyntaxRule,
) {
    let crate::languages::manifests::syntax::SyntaxOperation::TemplateLoader {
        module: provider_module,
        environment,
        loader: loader_export,
        loader_keyword,
        ..
    } = &syntax_rule.operation
    else {
        return;
    };
    let (pack, rule) = (&syntax_rule.pack, &syntax_rule.id);
    let Some(function) = ctx
        .node
        .child_by_field_name("function")
        .filter(|node| node.kind() == "identifier")
    else {
        return;
    };
    let Some(arguments) = ctx.node.child_by_field_name("arguments") else {
        return;
    };
    let mut candidate_cursor = arguments.walk();
    let has_loader = arguments
        .named_children(&mut candidate_cursor)
        .any(|argument| {
            argument.kind() == "keyword_argument"
                && field(argument, ctx.source, "name") == Some(loader_keyword.as_str())
        });
    if !has_loader {
        return;
    }
    let Some((root, local_function)) = loader_context(ctx.node) else {
        return;
    };
    if let Some(function_scope) = local_function {
        let Some(body) = function_scope.child_by_field_name("body") else {
            return;
        };
        if ctx
            .parent()
            .is_none_or(|ret| ret.kind() != "return_statement")
            || ctx.ancestor(2) != Some(body)
        {
            return;
        }
    }
    if !imported(
        root,
        ctx.source,
        text(function, ctx.source),
        provider_module,
        environment,
        ctx.node.start_byte(),
    ) || !unshadowed_in_function(local_function, ctx.source, text(function, ctx.source))
    {
        return;
    }
    let Some(module) = facts.nodes.iter().find(|node| {
        node.kind == crate::models::tags::NodeKind::Module
            && node.language == crate::models::tags::LanguageId::Python
    }) else {
        return;
    };
    let (module_path, module_qualname) = (module.path.clone(), module.qualname.clone());
    let mut cursor = arguments.walk();
    let mut roots = arguments
        .named_children(&mut cursor)
        .filter_map(|argument| {
            resolve_loader_root_path(
                argument,
                ctx,
                root,
                local_function,
                &module_path,
                (provider_module, loader_export, loader_keyword),
            )
        });
    let Some(path) = roots.next() else {
        return;
    };
    if roots.next().is_some() || path.is_empty() || Path::new(&path).is_absolute() {
        return;
    }
    drop(roots);
    facts.push_deferred_node(IndexedNode {
        native_semantic: None,
        id: format!("py:{}:{}:template_loader_root:{}", module_path, ctx.line(), path),
        kind: crate::models::tags::NodeKind::TemplateLoaderRoot,
        name: path.clone(),
        qualname: format!("{module_qualname}.template_loader_root"),
        path: module_path,
        line: ctx.line(),
        end_line: ctx.line(),
        is_test: false,
        language: crate::models::tags::LanguageId::Python,
        generated: false,
        details: serde_json::json!({"provider":provider_module,"pack":pack,"rule":rule,"import_modules":[provider_module,"pathlib"],"value_flow":crate::semantic::types::model::ValueFlowFacts { framework: Some(Box::new(crate::semantic::types::model::FrameworkScopeFacts { facts: vec![crate::semantic::types::model::FrameworkFact::RuleOrigin(crate::semantic::types::framework_facts::ExtractionRuleOrigin { pack: pack.clone(), rule: rule.to_string() })], ..Default::default() })), ..Default::default() }}),
    });
}
