use super::super::common::is_common_module_scope;
use super::super::template_loaders::BindingWrites;
use super::prepared_state::PREPARED_SYNTAX_CONTEXT;
use crate::ast::syntax::text;
use crate::languages::manifests::syntax::SyntaxOperation;
use crate::languages::routes::RouteContext;
use crate::models::Facts;
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;
fn module_router_initializers(
    root: Node<'_>,
    source: &str,
) -> HashMap<String, (usize, usize, String)> {
    let mut initializers = HashMap::new();
    let mut cursor = root.walk();
    for statement in root.named_children(&mut cursor) {
        let assignment = if statement.kind() == "expression_statement" {
            statement.named_child(0).unwrap_or(statement)
        } else {
            statement
        };
        if assignment.kind() != "assignment" {
            continue;
        }
        let Some(router) = assignment
            .child_by_field_name("left")
            .filter(|left| left.kind() == "identifier")
        else {
            continue;
        };
        let Some(constructor) = assignment
            .child_by_field_name("right")
            .filter(|right| right.kind() == "call")
            .and_then(|call| call.child_by_field_name("function"))
            .filter(|callee| callee.kind() == "identifier")
        else {
            continue;
        };
        initializers.insert(
            text(router, source).to_owned(),
            (
                assignment.end_byte(),
                assignment.start_byte(),
                text(constructor, source).to_owned(),
            ),
        );
    }
    initializers
}

fn router_constructor_imported(
    imports: &HashMap<(&str, &str), Vec<(&str, usize)>>,
    alias: &str,
    before: usize,
    module: &str,
    constructors: &[String],
) -> bool {
    constructors.iter().any(|name| {
        alias == name
            && imports.get(&(module, alias)).is_some_and(|entries| {
                entries
                    .iter()
                    .any(|(imported_alias, end)| *imported_alias == alias && *end < before)
            })
    })
}

#[derive(Default)]
pub(super) struct ReceiverRegistrations<'tree> {
    calls: Vec<Node<'tree>>,
    conflicts: HashSet<usize>,
}

pub(super) struct ReceiverModuleProof {
    binding_counts: BindingWrites,
    router_initializers: HashMap<String, (usize, usize, String)>,
}

pub(super) fn collect_receiver_registrations<'tree>(
    root: Node<'tree>,
    source: &str,
    member: &str,
    path_argument: usize,
    name_keyword: &str,
) -> ReceiverRegistrations<'tree> {
    if !source.contains(member) {
        return ReceiverRegistrations::default();
    }
    let mut by_prefix: std::collections::HashMap<(String, String), Vec<usize>> =
        std::collections::HashMap::new();
    let mut by_basename: std::collections::HashMap<(String, String), Vec<usize>> =
        std::collections::HashMap::new();
    let mut registrations = Vec::new();
    collect_module_router_registrations(
        root,
        source,
        &mut by_prefix,
        &mut by_basename,
        &mut registrations,
        (member, path_argument, name_keyword),
    );

    let mut conflicts = HashSet::new();
    for registrations in by_prefix
        .values()
        .chain(by_basename.values())
        .filter(|registrations| registrations.len() > 1)
    {
        conflicts.extend(registrations.iter().copied());
    }

    ReceiverRegistrations {
        calls: registrations,
        conflicts,
    }
}

pub(super) fn prepare_receiver_registrations(
    root: Node<'_>,
    source: &str,
    rule: &SyntaxOperation,
    registrations: &ReceiverRegistrations<'_>,
    imports: &HashMap<(&str, &str), Vec<(&str, usize)>>,
    module_proof: &mut Option<ReceiverModuleProof>,
) -> (HashSet<usize>, HashSet<usize>) {
    let SyntaxOperation::ReceiverRegistration {
        module,
        constructors,
        path_argument,
        handler_argument,
        name_keyword,
        ..
    } = rule
    else {
        return (HashSet::new(), HashSet::new());
    };
    let (path_argument, handler_argument) = (*path_argument, *handler_argument);
    if registrations.calls.is_empty()
        || !constructors.iter().any(|constructor| {
            imports
                .get(&(module, constructor.as_str()))
                .is_some_and(|entries| {
                    entries
                        .iter()
                        .any(|(alias, _)| *alias == constructor.as_str())
                })
        })
    {
        return (HashSet::new(), registrations.conflicts.clone());
    }
    let ReceiverModuleProof {
        binding_counts,
        router_initializers,
    } = module_proof.get_or_insert_with(|| ReceiverModuleProof {
        binding_counts: super::super::template_loaders::binding_counts(root, source),
        router_initializers: module_router_initializers(root, source),
    });
    let mut candidates = HashSet::new();
    for &registration in &registrations.calls {
        let router = text(
            registration
                .child_by_field_name("function")
                .and_then(|callee| callee.child_by_field_name("object"))
                .expect("collected router registration has an identifier object"),
            source,
        );
        if binding_counts.count(router) != 1 {
            continue;
        }
        let Some((assignment_end, assignment_start, constructor)) = router_initializers.get(router)
        else {
            continue;
        };
        if *assignment_end >= registration.start_byte()
            || binding_counts.count(constructor) != 1
            || !router_constructor_imported(
                imports,
                constructor,
                *assignment_start,
                module,
                constructors,
            )
        {
            continue;
        }
        if positional_argument(registration, path_argument)
            .and_then(|value| super::super::template_loaders::literal(value, source))
            .is_none()
            || !positional_argument(registration, handler_argument)
                .is_some_and(|handler| handler.kind() == "identifier")
            || router_basename(registration, source, name_keyword).is_none()
        {
            continue;
        }
        candidates.insert(registration.id());
    }
    (candidates, registrations.conflicts.clone())
}

fn collect_module_router_registrations<'tree>(
    node: Node<'tree>,
    source: &str,
    by_prefix: &mut std::collections::HashMap<(String, String), Vec<usize>>,
    by_basename: &mut std::collections::HashMap<(String, String), Vec<usize>>,
    registrations: &mut Vec<Node<'tree>>,
    registration: (&str, usize, &str),
) {
    let (member, path_argument, name_keyword) = registration;
    if matches!(
        node.kind(),
        "function_definition" | "class_definition" | "lambda"
    ) {
        return;
    }
    if node.kind() == "call"
        && node.child_by_field_name("function").is_some_and(|callee| {
            callee.kind() == "attribute"
                && callee
                    .child_by_field_name("attribute")
                    .is_some_and(|attribute| text(attribute, source) == member)
                && callee
                    .child_by_field_name("object")
                    .is_some_and(|object| object.kind() == "identifier")
        })
    {
        registrations.push(node);
        let callee = node
            .child_by_field_name("function")
            .expect("checked callee");
        let router = callee
            .child_by_field_name("object")
            .map(|object| text(object, source).to_owned())
            .expect("checked router object");
        if let Some(prefix) = positional_argument(node, path_argument)
            .and_then(|value| super::super::template_loaders::literal(value, source))
        {
            by_prefix
                .entry((router.clone(), prefix.to_owned()))
                .or_default()
                .push(node.id());
        }
        if let Some(Some(basename)) = router_basename(node, source, name_keyword) {
            by_basename
                .entry((router, basename))
                .or_default()
                .push(node.id());
        }
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_module_router_registrations(
            child,
            source,
            by_prefix,
            by_basename,
            registrations,
            registration,
        );
    }
}

fn prepared_receiver_handler_is_class(
    symbol_id: Option<&str>,
    handler_name: &str,
    facts: &Facts,
) -> (bool, bool) {
    PREPARED_SYNTAX_CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        let Some(prepared) = context.as_mut() else {
            return (false, false);
        };
        for candidate in facts.nodes.iter().skip(prepared.receiver_fact_node_cursor) {
            if candidate.kind == crate::models::tags::NodeKind::Class {
                prepared.receiver_class_ids.insert(candidate.id.clone());
            }
        }
        prepared.receiver_fact_node_cursor = facts.nodes.len();
        for reference in facts
            .references
            .iter()
            .skip(prepared.receiver_fact_reference_cursor)
        {
            if reference.kind == "imports"
                && reference.alias.as_deref().unwrap_or(&reference.expression)
                    == reference.expression
                && reference
                    .module
                    .as_deref()
                    .is_some_and(|module| !module.is_empty())
            {
                *prepared
                    .receiver_imported_class_counts
                    .entry(reference.expression.clone())
                    .or_default() += 1;
            }
        }
        prepared.receiver_fact_reference_cursor = facts.references.len();
        (
            symbol_id.is_some_and(|symbol_id| prepared.receiver_class_ids.contains(symbol_id)),
            prepared
                .receiver_imported_class_counts
                .get(handler_name)
                .copied()
                == Some(1),
        )
    })
}

fn positional_argument<'tree>(node: Node<'tree>, index: usize) -> Option<Node<'tree>> {
    let arguments = node.child_by_field_name("arguments")?;
    let mut cursor = arguments.walk();
    let result = arguments
        .named_children(&mut cursor)
        .filter(|argument| !matches!(argument.kind(), "comment" | "keyword_argument"))
        .nth(index);
    result
}

fn router_basename(node: Node<'_>, source: &str, name_keyword: &str) -> Option<Option<String>> {
    let arguments = node.child_by_field_name("arguments")?;
    let mut cursor = arguments.walk();
    let keyword = arguments.named_children(&mut cursor).find(|argument| {
        argument.kind() == "keyword_argument"
            && argument
                .child_by_field_name("name")
                .is_some_and(|name| text(name, source) == name_keyword)
    });
    match keyword {
        None => Some(None),
        Some(keyword) => {
            super::super::template_loaders::literal(keyword.child_by_field_name("value")?, source)
                .map(|name| Some(name.to_owned()))
        }
    }
}

pub(in super::super) fn is_receiver_registration(
    node: Node<'_>,
    source: &str,
    symbols: &std::collections::HashMap<usize, String>,
    facts: &Facts,
    guard: &str,
) -> bool {
    if node.kind() != "call" {
        return false;
    }
    let handler_argument = PREPARED_SYNTAX_CONTEXT.with(|context| {
        context.borrow().as_ref().and_then(|context| {
            if context
                .receiver_registration_conflicts
                .get(&node.id())
                .is_some_and(|guards| guards.contains(guard))
            {
                return None;
            }
            context
                .receiver_registration_candidates
                .get(&node.id())
                .and_then(|guards| guards.get(guard))
                .copied()
        })
    });
    let Some(handler_argument) = handler_argument else {
        return false;
    };
    if !is_common_module_scope(node) {
        return false;
    }
    let Some(handler) =
        positional_argument(node, handler_argument).filter(|value| value.kind() == "identifier")
    else {
        return false;
    };
    let handler_name = text(handler, source);
    let (local_class, imported_class) = prepared_receiver_handler_is_class(
        symbols.get(&handler.id()).map(String::as_str),
        handler_name,
        facts,
    );
    local_class || imported_class
}

pub(in super::super) fn has_class_registration_import() -> bool {
    PREPARED_SYNTAX_CONTEXT.with(|state| {
        let state = state.borrow();
        state
            .as_ref()
            .is_some_and(|state| !state.class_registration_imports.is_empty())
    })
}

fn class_inherits_registered_base(
    facts: &Facts,
    lexical: &RouteContext,
    class: &crate::models::Node,
    target: (&str, &str, &str),
    class_registration_imports: &HashSet<(String, String, String)>,
    proven_classes: &HashSet<&str>,
) -> bool {
    let (module_id, import_module, base) = target;
    facts
        .references
        .iter()
        .filter(|reference| reference.kind == "inherits" && reference.source == class.id)
        .any(|parent| {
            let (alias, suffix) = parent
                .expression
                .split_once('.')
                .unwrap_or((&parent.expression, ""));
            if !suffix.is_empty() || lexical.python_module_write_count(alias) != 1 {
                return false;
            }
            if proven_classes.contains(alias) {
                return true;
            }
            facts
                .references
                .iter()
                .filter(|reference| {
                    reference.kind == "imports"
                        && reference.source == module_id
                        && reference.alias.as_deref() == Some(alias)
                        && reference.line < class.line
                        && reference.module.as_deref() == Some(import_module)
                        && reference.expression == base
                        && class_registration_imports.contains(&(
                            import_module.to_owned(),
                            base.to_owned(),
                            alias.to_owned(),
                        ))
                })
                .count()
                == 1
        })
}

fn build_class_method_registration(
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    class: &crate::models::Node,
    method: &crate::models::Node,
    module_id: &str,
    module_qualname: &str,
) -> (crate::models::Node, [crate::models::Edge; 2]) {
    let SyntaxOperation::ClassMethodRegistration { provider, .. } = &rule.operation else {
        unreachable!()
    };
    let id = format!(
        "cli_command_registration:{}:{}:{}:{}:{}",
        method.path, class.line, class.name, rule.pack, rule.id
    );
    let node = crate::models::Node {
        native_semantic: None,
        id: id.clone(),
        kind: crate::models::tags::NodeKind::CliCommandRegistration,
        name: class.name.clone(),
        qualname: format!("{module_qualname}.command.{}", class.name),
        path: method.path.clone(),
        line: class.line,
        end_line: class.line,
        is_test: method.is_test,
        language: crate::models::tags::LanguageId::Python,
        generated: false,
        details: serde_json::json!({"framework":provider,"pack":rule.pack,"rule":rule.id,"handler":method.id,"value_flow":crate::semantic::types::model::ValueFlowFacts { framework: Some(Box::new(crate::semantic::types::model::FrameworkScopeFacts { facts: vec![crate::semantic::types::model::FrameworkFact::RuleOrigin(crate::semantic::types::framework_facts::ExtractionRuleOrigin { pack: rule.pack.clone(), rule: rule.id.to_string() })], ..Default::default() })), ..Default::default() }}),
    };
    let edge = |src: String, dst: String, kind: &str| crate::models::Edge {
        src,
        dst,
        kind: kind.into(),
        path: method.path.clone(),
        line: class.line,
        evidence: "configured class method registration".into(),
        confidence: "exact".into(),
        in_loop: false,
    };
    let edges = [
        edge(module_id.to_owned(), id.clone(), "contains"),
        edge(id, method.id.clone(), "handles"),
    ];
    (node, edges)
}

fn collect_rule_class_registrations<'a>(
    facts: &'a Facts,
    lexical: &RouteContext,
    rule: &'a crate::languages::manifests::syntax::SyntaxRule,
    module_id: &str,
    class_registration_imports: &HashSet<(String, String, String)>,
    registrations: &mut Vec<(
        &'a crate::languages::manifests::syntax::SyntaxRule,
        &'a crate::models::Node,
        &'a crate::models::Node,
    )>,
) {
    let SyntaxOperation::ClassMethodRegistration {
        module: import_module,
        base,
        member,
        ..
    } = &rule.operation
    else {
        return;
    };
    if !class_registration_imports
        .iter()
        .any(|(module, name, _)| module == import_module && name == base)
    {
        return;
    }
    let mut proven_classes = HashSet::new();
    for class in facts.nodes.iter().filter(|node| {
        node.kind == crate::models::tags::NodeKind::Class
            && facts
                .edges
                .iter()
                .any(|edge| edge.kind == "contains" && edge.src == module_id && edge.dst == node.id)
    }) {
        if !class_inherits_registered_base(
            facts,
            lexical,
            class,
            (module_id, import_module, base),
            class_registration_imports,
            &proven_classes,
        ) {
            continue;
        }
        proven_classes.insert(class.name.as_str());
        if lexical.python_class_write_count(class.line, member) != 1 {
            continue;
        }
        for method in facts.nodes.iter().filter(|node| {
            node.kind == crate::models::tags::NodeKind::Method
                && node.name == *member
                && facts.edges.iter().any(|edge| {
                    edge.kind == "contains" && edge.src == class.id && edge.dst == node.id
                })
        }) {
            registrations.push((rule, class, method));
        }
    }
}

pub(crate) fn extract_class_method_registrations(facts: &mut Facts, lexical: &RouteContext) {
    PREPARED_SYNTAX_CONTEXT.with(|context| {
        let context = context.borrow();
        let Some(context) = context.as_ref() else {
            return;
        };
        let Some(module) = facts
            .nodes
            .iter()
            .find(|node| node.kind == crate::models::tags::NodeKind::Module)
        else {
            return;
        };
        let module_id = module.id.clone();
        let module_qualname = module.qualname.clone();
        let mut registrations = Vec::new();
        for rule in &context.language_context.syntax_rules {
            collect_rule_class_registrations(
                facts,
                lexical,
                rule,
                &module_id,
                &context.class_registration_imports,
                &mut registrations,
            );
        }
        let additions: Vec<_> = registrations
            .into_iter()
            .map(|(rule, class, method)| {
                build_class_method_registration(rule, class, method, &module_id, &module_qualname)
            })
            .collect();
        for (node, edges) in additions {
            facts.push_deferred_node(node);
            facts.extend_edges(edges);
        }
    });
}
