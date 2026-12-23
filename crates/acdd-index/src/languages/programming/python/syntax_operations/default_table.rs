use super::prepared_state::{ModelIndex, PREPARED_SYNTAX_CONTEXT};
use crate::ast::syntax::{field, text};
use crate::languages::context::LanguageContext;
use crate::languages::routes::RouteContext;
use crate::languages::types::SyntaxContext;
use crate::models::Facts;
use crate::semantic::types::primitives::SourcePosition;
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

pub(in super::super) fn extract_default_table(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    context: &LanguageContext,
    lexical: &RouteContext,
) {
    let Some(bases) = ctx.node.child_by_field_name("superclasses") else {
        return;
    };
    let mut root = ctx
        .ancestors
        .and_then(|ancestors| ancestors.first().copied())
        .unwrap_or(ctx.node);
    while let Some(parent) = root.parent() {
        root = parent;
    }
    let prepared = PREPARED_SYNTAX_CONTEXT.with(|state| {
        let mut state = state.borrow_mut();
        let state = state.as_mut()?;
        if state.model_index.is_none() {
            state.model_index = Some(ModelIndex::build(facts, state.model_factories.clone()));
        }
        let index = state.model_index.as_mut()?;
        let node = index.owners.get(ctx.owner)?.clone();
        let mut cursor = bases.walk();
        let resolved: Vec<_> = bases
            .named_children(&mut cursor)
            .flat_map(|base| {
                resolve_model_base(
                    text(base, ctx.source),
                    ctx.line(),
                    root.id(),
                    &node.path,
                    index,
                    lexical,
                    &mut HashSet::new(),
                )
            })
            .collect();
        Some((
            node.path,
            node.name,
            resolved,
            index.explicit.contains(ctx.owner),
        ))
    });
    let Some((node_path, node_name, resolved, has_explicit)) = prepared else {
        return;
    };
    use crate::languages::manifests::semantic::SemanticOperation;
    for effective in context.semantic_rules.iter().filter(|rule| rule.active) {
        let SemanticOperation::ClassAttributeToTable {
            language,
            attribute,
            container,
            bases,
        } = &effective.rule.operation
        else {
            continue;
        };
        if language != "python"
            || bases.is_empty()
            || !bases.iter().any(|base| resolved.contains(base))
        {
            continue;
        }
        let found = PREPARED_SYNTAX_CONTEXT.with(|state| {
            state.borrow().as_ref().and_then(|state| {
                state
                    .model_attributes
                    .get(&(ctx.owner.to_owned(), container.clone(), attribute.clone()))
                    .cloned()
            })
        });
        let name = match found {
            Some(Some(name)) if !name.is_empty() => Some(name),
            Some(_) => None,
            None if context.semantic_rules.iter().any(|rule| rule.active && rule.pack == effective.pack && matches!(&rule.rule.operation, SemanticOperation::ClassDefaultTable { bases, .. } if bases.iter().any(|base| resolved.contains(base)))) => std::path::Path::new(&node_path).parent().and_then(|path| path.file_name()).and_then(|name| name.to_str()).map(|app| format!("{}_{}", app.to_lowercase(), node_name.to_lowercase())),
            None => None,
        };
        if let Some(name) = name {
            facts.push_reference(crate::models::Reference {
                source: ctx.owner.into(),
                expression: name,
                kind: "defines_table".into(),
                line: ctx.line(),
                column: ctx.node.start_position().column,
                alias: None,
                module: None,
                dynamic: false,
                receiver_hint: None,
                in_loop: false,
            });
        }
    }
    for rule in context.semantic_rules.iter().filter(|rule| rule.active) {
        let SemanticOperation::ClassDefaultTable { language, bases } = &rule.rule.operation else {
            continue;
        };
        let has_explicit_rule = context.semantic_rules.iter().any(|other| other.active && other.pack == rule.pack && matches!(&other.rule.operation, SemanticOperation::ClassAttributeToTable { bases, .. } if !bases.is_empty()));
        if language != "python"
            || has_explicit_rule
            || !bases.iter().any(|base| resolved.contains(base))
            || has_explicit
        {
            continue;
        }
        if let Some(app) = std::path::Path::new(&node_path)
            .parent()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
        {
            facts.push_reference(crate::models::Reference {
                source: ctx.owner.into(),
                expression: format!("{}_{}", app.to_lowercase(), node_name.to_lowercase()),
                kind: "defines_table".into(),
                line: ctx.line(),
                column: ctx.node.start_position().column,
                alias: None,
                module: None,
                dynamic: false,
                receiver_hint: None,
                in_loop: false,
            });
        }
    }
}

fn resolve_model_base(
    name: &str,
    before: usize,
    root: usize,
    path: &str,
    index: &mut ModelIndex,
    lexical: &RouteContext,
    visiting: &mut HashSet<String>,
) -> Vec<String> {
    if visiting.len() >= 16 {
        return Vec::new();
    }
    let (head, tail) = name
        .split_once('.')
        .map_or((name, ""), |(head, tail)| (head, tail));
    if lexical.lexical_write_count(root, head) != 1 {
        return Vec::new();
    }
    let mut imports = index
        .imports
        .get(head)
        .into_iter()
        .flatten()
        .filter(|(_, _, line)| *line < before);
    if let Some((module, expression, _)) = imports.next() {
        if imports.next().is_some() {
            return Vec::new();
        }
        let prefix = if expression == module {
            module.clone()
        } else {
            format!("{module}.{expression}")
        };
        return vec![if tail.is_empty() {
            prefix
        } else {
            format!("{prefix}.{tail}")
        }];
    }
    if !tail.is_empty() {
        return Vec::new();
    }
    let factories = index.factories.get(head).cloned().unwrap_or_default();
    if factories.len() == 1 && factories[0].1 < before {
        return resolve_model_base(
            &factories[0].0,
            factories[0].1,
            root,
            path,
            index,
            lexical,
            visiting,
        );
    }
    let classes: Vec<_> = index
        .classes
        .get(head)
        .into_iter()
        .flatten()
        .filter(|class| class.path == path && class.line < before)
        .cloned()
        .collect();
    if classes.len() != 1 {
        return Vec::new();
    }
    let class = &classes[0];
    if let Some(cached) = index.cache.get(&class.id) {
        return cached.clone();
    }
    if !visiting.insert(class.id.clone()) {
        return Vec::new();
    }
    let parents = index.parents.get(&class.id).cloned().unwrap_or_default();
    let resolved: Vec<String> = parents
        .iter()
        .flat_map(|parent| {
            resolve_model_base(parent, class.line, root, path, index, lexical, visiting)
        })
        .collect();
    visiting.remove(&class.id);
    index.remember(class.id.clone(), resolved.clone());
    resolved
}

fn static_symbol(node: Node<'_>, source: &str) -> Option<String> {
    match node.kind() {
        "identifier" => Some(text(node, source).to_owned()),
        "attribute" => {
            let object = static_symbol(node.child_by_field_name("object")?, source)?;
            let member = node.child_by_field_name("attribute")?;
            (member.kind() == "identifier").then(|| format!("{object}.{}", text(member, source)))
        }
        _ => None,
    }
}

pub(in super::super) fn record_model_factory(ctx: &SyntaxContext<'_, '_>) {
    if !ctx
        .parent()
        .is_some_and(|node| node.kind() == "expression_statement")
    {
        return;
    }
    if !ctx.ancestor(2).is_some_and(|node| node.kind() == "module") {
        return;
    }
    let Some(left) = ctx
        .node
        .child_by_field_name("left")
        .filter(|node| node.kind() == "identifier")
    else {
        return;
    };
    let Some(callee) = ctx
        .node
        .child_by_field_name("right")
        .filter(|node| node.kind() == "call")
        .and_then(|node| node.child_by_field_name("function"))
        .and_then(|node| static_symbol(node, ctx.source))
    else {
        return;
    };
    PREPARED_SYNTAX_CONTEXT.with(|state| {
        if let Some(state) = state.borrow_mut().as_mut() {
            state
                .model_factories
                .entry(text(left, ctx.source).to_owned())
                .or_default()
                .push((callee, ctx.line()));
        }
    });
}

pub(in super::super) fn record_model_attribute(
    ctx: &SyntaxContext<'_, '_>,
    symbols: &HashMap<usize, String>,
    context: &LanguageContext,
) {
    let Some(left) = ctx
        .node
        .child_by_field_name("left")
        .filter(|node| node.kind() == "identifier")
    else {
        return;
    };
    let attribute = text(left, ctx.source);
    if !context
        .prepared_projections("python")
        .is_some_and(|rules| rules.class_attributes.contains_key(attribute))
    {
        return;
    }
    let Some(class) = ctx
        .ancestor(1)
        .filter(|node| node.kind() == "expression_statement")
        .and_then(|_| ctx.ancestor(2).filter(|node| node.kind() == "block"))
        .and_then(|_| {
            ctx.ancestor(3)
                .filter(|node| node.kind() == "class_definition")
        })
    else {
        return;
    };
    let parent_class = ctx
        .ancestor(4)
        .filter(|node| node.kind() == "block")
        .and_then(|_| {
            ctx.ancestor(5)
                .filter(|node| node.kind() == "class_definition")
        });
    let (owner, container) = if let Some(parent) = parent_class {
        let Some(owner) = symbols.get(&parent.id()) else {
            return;
        };
        let Some(name) = field(class, ctx.source, "name") else {
            return;
        };
        (owner.clone(), Some(name.to_owned()))
    } else {
        let Some(owner) = symbols.get(&class.id()) else {
            return;
        };
        (owner.clone(), None)
    };
    let value = ctx
        .node
        .child_by_field_name("right")
        .and_then(|value| super::super::template_loaders::literal(value, ctx.source))
        .map(str::to_owned);
    PREPARED_SYNTAX_CONTEXT.with(|state| {
        if let Some(state) = state.borrow_mut().as_mut() {
            state
                .model_attributes
                .insert((owner, container, attribute.to_owned()), value);
        }
    });
}

pub(in super::super) fn extract_class_attribute(
    node: Node<'_>,
    source: &str,
    owner: &str,
    offset: usize,
    facts: &mut Facts,
    context: &LanguageContext,
) {
    if !matches!(node.kind(), "assignment" | "annotated_assignment") {
        return;
    }
    let (Some(left), Some(value)) = (
        node.child_by_field_name("left"),
        node.child_by_field_name("right"),
    ) else {
        return;
    };
    if left.kind() != "identifier" {
        return;
    }
    let attribute = text(left, source);
    let Some(indices) = context
        .prepared_projections("python")
        .and_then(|prepared| prepared.class_attributes.get(attribute))
    else {
        return;
    };
    let statement = if node
        .parent()
        .is_some_and(|parent| parent.kind() == "expression_statement")
    {
        node.parent().expect("checked parent")
    } else {
        node
    };
    let is_class_body = statement
        .parent()
        .filter(|block| block.kind() == "block")
        .and_then(|block| block.parent())
        .is_some_and(|class| class.kind() == "class_definition");
    if !is_class_body {
        return;
    }
    let position = node.start_position();
    for (_, effective) in crate::languages::manifests::semantic::indexed_rules(
        &context.semantic_rules,
        indices.iter().copied(),
    ) {
        if matches!(&effective.rule.operation, crate::languages::manifests::semantic::SemanticOperation::ClassAttributeToTable { bases, .. } if !bases.is_empty())
        {
            continue;
        }
        crate::languages::manifests::semantic::execute_class_attribute_rule(
            crate::languages::manifests::semantic::ClassAttributeRequest {
                effective,
                language: "python",
                attribute,
                owner,
                position: SourcePosition {
                    line: position.row + offset + 1,
                    column: position.column,
                },
                expression: text(value, source),
            },
            &crate::languages::manifests::semantic::ClassAttributeResolvers {
                literal: &|| {
                    super::super::template_loaders::literal(value, source).map(str::to_owned)
                },
                symbol: &|| static_symbol(value, source),
            },
            facts,
        );
    }
}
