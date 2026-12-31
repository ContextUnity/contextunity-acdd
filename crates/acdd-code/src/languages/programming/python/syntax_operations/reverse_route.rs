use super::super::lexical::lexical_binding_owner;
use super::prepared_state::PREPARED_SYNTAX_CONTEXT;
use crate::ast::syntax::{field, text};
use crate::models::Facts;
use crate::semantic::types::primitives::SourcePosition;
use tree_sitter::Node;
fn has_prepared_reverse_alias(alias: &str) -> bool {
    PREPARED_SYNTAX_CONTEXT.with(|context| {
        context
            .borrow()
            .as_ref()
            .is_some_and(|prepared| prepared.named_route_candidates.contains_key(alias))
    })
}

pub(super) fn lexical_import_owner<'a>(
    node: Node<'a>,
    source: &str,
    alias: &str,
) -> Option<Node<'a>> {
    lexical_binding_owner(node, source, alias).filter(|scope| scope.kind() == "module")
}

fn imported_module(
    root: Node<'_>,
    source: &str,
    binding: &str,
    module_expression: &str,
    before: usize,
    expected_module: &str,
) -> bool {
    let implicit_dotted_imports = root
        .named_children(&mut root.walk())
        .filter(|statement| statement.kind() == "import_statement")
        .map(|statement| {
            let mut imports = statement.walk();
            statement
                .children_by_field_name("name", &mut imports)
                .filter(|name| {
                    let spelling = text(*name, source);
                    let imported = field(*name, source, "name")
                        .or_else(|| spelling.split_once(" as ").map(|(imported, _)| imported))
                        .unwrap_or(spelling);
                    let alias = field(*name, source, "alias")
                        .or_else(|| spelling.split_once(" as ").map(|(_, alias)| alias.trim()));
                    alias.is_none()
                        && imported.contains('.')
                        && imported.split('.').next() == Some(binding)
                })
                .count()
        })
        .sum::<usize>();
    if super::super::template_loaders::binding_count(root, source, binding)
        + implicit_dotted_imports
        != 1
    {
        return false;
    }
    let mut cursor = root.walk();
    let matches = root.named_children(&mut cursor).any(|statement| {
        if statement.end_byte() >= before {
            return false;
        }
        match statement.kind() {
            "import_statement" => {
                let mut imports = statement.walk();
                let matches = statement
                    .children_by_field_name("name", &mut imports)
                    .any(|name| {
                        let spelling = text(name, source);
                        let imported = field(name, source, "name")
                            .or_else(|| spelling.split_once(" as ").map(|(imported, _)| imported))
                            .unwrap_or(spelling);
                        let alias = field(name, source, "alias")
                            .or_else(|| spelling.split_once(" as ").map(|(_, alias)| alias.trim()));
                        let bound =
                            alias.unwrap_or_else(|| imported.split('.').next().unwrap_or(""));
                        let canonical_expression = if let Some(alias) = alias {
                            imported == expected_module && module_expression == alias
                        } else {
                            imported == expected_module && module_expression == expected_module
                        };
                        bound == binding && canonical_expression
                    });
                matches
            }
            "import_from_statement"
                if field(statement, source, "module_name")
                    == expected_module.rsplit_once('.').map(|(module, _)| module) =>
            {
                let mut imports = statement.walk();
                let matches = statement
                    .children_by_field_name("name", &mut imports)
                    .any(|name| {
                        let imported =
                            field(name, source, "name").unwrap_or_else(|| text(name, source));
                        let alias = field(name, source, "alias").unwrap_or(imported);
                        Some(imported) == expected_module.rsplit_once('.').map(|(_, export)| export)
                            && alias == binding
                            && module_expression == alias
                    });
                matches
            }
            _ => false,
        }
    });
    matches
}

pub(in super::super) fn extract_reverse_route(
    node: Node<'_>,
    source: &str,
    owner: &str,
    offset: usize,
    facts: &mut Facts,
) {
    PREPARED_SYNTAX_CONTEXT.with(|context| {
        let context = context.borrow();
        let Some(context) = context.as_ref() else {
            return;
        };
        let Some(callee) = node.child_by_field_name("function") else {
            return;
        };
        let indices = if callee.kind() == "identifier" {
            let Some(indices) = context.named_route_candidates.get(text(callee, source)) else {
                return;
            };
            indices
        } else if callee.kind() == "attribute" {
            let Some(member) = callee.child_by_field_name("attribute") else {
                return;
            };
            let Some(indices) = context
                .language_context
                .prepared_projections("python")
                .and_then(|prepared| prepared.named_route_members.get(text(member, source)))
            else {
                return;
            };
            indices
        } else {
            return;
        };
        for (_, rule) in crate::languages::manifests::semantic::indexed_rules(
            &context.language_context.syntax_rules,
            indices.iter().copied(),
        ) {
            crate::languages::manifests::semantic::rule_operations::execute_named_route_rule(
                rule,
                owner,
                SourcePosition {
                    line: node.start_position().row + offset + 1,
                    column: node.start_position().column,
                },
                |module, export, argument| named_route_key(node, source, module, export, argument),
                facts,
            );
        }
    });
}

fn named_route_key(
    node: Node<'_>,
    source: &str,
    module: &str,
    export: &str,
    argument: usize,
) -> Option<String> {
    if node.kind() != "call" {
        return None;
    }
    let (direct_alias, module_expression) = reverse_call_candidate(node, source, export)?;
    let arguments = node.child_by_field_name("arguments")?;
    let mut cursor = arguments.walk();
    let first = arguments
        .named_children(&mut cursor)
        .filter(|argument| argument.kind() != "comment")
        .nth(argument)?;
    if matches!(
        first.kind(),
        "keyword_argument" | "list_splat" | "dictionary_splat"
    ) {
        return None;
    }
    let name = super::super::template_loaders::literal(first, source)?;
    let root = direct_alias
        .and_then(|alias| lexical_import_owner(node, source, alias))
        .or_else(|| {
            let expression = module_expression?;
            let binding = expression.split('.').next()?;
            lexical_import_owner(node, source, binding)
        });
    let root = root?;
    let imported = direct_alias.is_some_and(|alias| {
        super::super::template_loaders::imported(
            root,
            source,
            alias,
            module,
            export,
            node.start_byte(),
        )
    });
    let module_imported = module_expression.is_some_and(|expression| {
        let binding = expression.split('.').next().unwrap_or("");
        imported_module(root, source, binding, expression, node.start_byte(), module)
    });
    if !imported && !module_imported {
        return None;
    }
    Some(name.to_owned())
}

pub(super) fn reverse_call_candidate<'source>(
    node: Node<'_>,
    source: &'source str,
    export: &str,
) -> Option<(Option<&'source str>, Option<&'source str>)> {
    let callee = node.child_by_field_name("function")?;
    match callee.kind() {
        "identifier" => {
            let name = text(callee, source);
            (name == export || has_prepared_reverse_alias(name)).then_some((Some(name), None))
        }
        "attribute" => {
            if !callee
                .child_by_field_name("attribute")
                .is_some_and(|attribute| text(attribute, source) == export)
            {
                return None;
            }
            let object = callee.child_by_field_name("object")?;
            Some((None, Some(text(object, source))))
        }
        _ => None,
    }
}
