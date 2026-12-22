use crate::ast::syntax::{field, text};
use crate::languages::context::LanguageContext;
use crate::languages::manifests::semantic::indexed_rules;
use crate::languages::manifests::syntax::{SyntaxOperation, SyntaxRule};
use crate::semantic::types::{framework_facts::TemplateContextFact, primitives::SourcePosition};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tree_sitter::Node;

pub(super) mod default_table;
pub(super) mod grammar;
mod prepared_state;
pub(super) mod receiver_registration;
pub(super) mod reverse_route;
pub(super) mod routes;
pub(super) mod visit;
use prepared_state::{PreparedSyntaxContext, PREPARED_SYNTAX_CONTEXT};
use receiver_registration::{collect_receiver_registrations, prepare_receiver_registrations};
use reverse_route::lexical_import_owner;
#[cfg(test)]
use reverse_route::{extract_reverse_route, reverse_call_candidate};

pub(super) fn prepare_file(root: Node<'_>, source: &str, language_context: &Arc<LanguageContext>) {
    let rules = &language_context.syntax_rules;
    let imports = module_imports(root, source);
    let candidates = |indices: &[usize]| imported_rule_candidates(rules, indices, &imports);
    let compiled = language_context.prepared_projections("python");
    let (render_candidates, loader_candidates, named_route_candidates) = compiled
        .map(|prepared| {
            (
                candidates(&prepared.render_rules),
                candidates(&prepared.loader_rules),
                candidates(&prepared.named_route_rules),
            )
        })
        .unwrap_or_default();
    let mut receiver_registration_candidates: HashMap<usize, HashMap<String, usize>> =
        HashMap::new();
    let mut receiver_registration_conflicts: HashMap<usize, HashSet<String>> = HashMap::new();
    if !imports.is_empty() {
        let mut raw_registrations = HashMap::new();
        let mut module_proof = None;
        for rule in rules {
            if let SyntaxOperation::ReceiverRegistration {
                member,
                path_argument,
                handler_argument,
                name_keyword,
                ..
            } = &rule.operation
            {
                let raw = raw_registrations
                    .entry((member.as_str(), *path_argument, name_keyword.as_str()))
                    .or_insert_with(|| {
                        collect_receiver_registrations(
                            root,
                            source,
                            member,
                            *path_argument,
                            name_keyword,
                        )
                    });
                let (candidates, conflicts) = prepare_receiver_registrations(
                    root,
                    source,
                    &rule.operation,
                    raw,
                    &imports,
                    &mut module_proof,
                );
                for candidate in candidates {
                    receiver_registration_candidates
                        .entry(candidate)
                        .or_default()
                        .insert(rule.key(), *handler_argument);
                }
                for id in conflicts {
                    receiver_registration_conflicts
                        .entry(id)
                        .or_default()
                        .insert(rule.key());
                }
            }
        }
    }
    PREPARED_SYNTAX_CONTEXT.with(|context| {
        *context.borrow_mut() = Some(PreparedSyntaxContext {
            language_context: Arc::clone(language_context),
            render_candidates,
            loader_candidates,
            named_route_candidates,
            receiver_registration_candidates,
            receiver_registration_conflicts,
            receiver_fact_node_cursor: 0,
            receiver_fact_reference_cursor: 0,
            receiver_class_ids: HashSet::new(),
            receiver_imported_class_counts: HashMap::new(),
            model_factories: HashMap::new(),
            model_attributes: HashMap::new(),
            model_index: None,
            class_registration_imports: imports
                .iter()
                .filter(|((import_module, name), _)| {
                    rules.iter().any(|rule| {
                        matches!(&rule.operation, SyntaxOperation::ClassMethodRegistration { module, base, .. }
                            if module.as_str() == *import_module && base.as_str() == *name)
                    })
                })
                .flat_map(|((module, name), aliases)| {
                    aliases.iter().map(move |(alias, _)| {
                        (
                            (*module).to_owned(),
                            (*name).to_owned(),
                            (*alias).to_owned(),
                        )
                    })
                })
                .collect(),
        });
    });
}

pub(super) fn with_syntax_rules<R>(visit: impl FnOnce(&[SyntaxRule]) -> R) -> R {
    PREPARED_SYNTAX_CONTEXT.with(|context| {
        let context = context.borrow();
        visit(context.as_ref().map_or(&[], |context| {
            context.language_context.syntax_rules.as_slice()
        }))
    })
}

pub(super) fn for_each_loader_rule(alias: &str, mut visit: impl FnMut(&SyntaxRule)) {
    PREPARED_SYNTAX_CONTEXT.with(|context| {
        let context = context.borrow();
        if let Some(context) = context.as_ref() {
            if let Some(indices) = context.loader_candidates.get(alias) {
                for (_, rule) in crate::languages::manifests::semantic::indexed_rules(
                    &context.language_context.syntax_rules,
                    indices.iter().copied(),
                ) {
                    visit(rule);
                }
            }
        }
    });
}

pub(super) fn for_each_decorated_registration_rule(mut visit: impl FnMut(&SyntaxRule)) {
    PREPARED_SYNTAX_CONTEXT.with(|context| {
        let context = context.borrow();
        if let Some(context) = context.as_ref() {
            let indices = context
                .language_context
                .prepared_projections("python")
                .map_or(&[][..], |prepared| {
                    prepared.decorated_registration_rules.as_slice()
                });
            for (_, rule) in crate::languages::manifests::semantic::indexed_rules(
                &context.language_context.syntax_rules,
                indices.iter().copied(),
            ) {
                visit(rule);
            }
        }
    });
}

pub(super) fn clear_file_context() {
    PREPARED_SYNTAX_CONTEXT.with(|context| *context.borrow_mut() = None);
}

fn imported_rule_candidates(
    rules: &[SyntaxRule],
    indices: &[usize],
    imports: &HashMap<(&str, &str), Vec<(&str, usize)>>,
) -> HashMap<String, Vec<usize>> {
    let mut candidates = HashMap::<String, Vec<usize>>::new();
    for (index, rule) in indexed_rules(rules, indices.iter().copied()) {
        let (module, export) = match &rule.operation {
            SyntaxOperation::RenderContext { module, export, .. }
            | SyntaxOperation::NamedRouteCall { module, export, .. } => (module, export),
            SyntaxOperation::TemplateLoader {
                module,
                environment,
                ..
            } => (module, environment),
            _ => continue,
        };
        for &(alias, _) in imports
            .get(&(module.as_str(), export.as_str()))
            .into_iter()
            .flatten()
        {
            candidates.entry(alias.to_owned()).or_default().push(index);
        }
    }
    candidates
}

fn module_imports<'a>(
    root: Node<'_>,
    source: &'a str,
) -> HashMap<(&'a str, &'a str), Vec<(&'a str, usize)>> {
    let mut imports: HashMap<(&'a str, &'a str), Vec<(&'a str, usize)>> = HashMap::new();
    let mut cursor = root.walk();
    for statement in root
        .named_children(&mut cursor)
        .filter(|statement| statement.kind() == "import_from_statement")
    {
        let Some(module) = field(statement, source, "module_name") else {
            continue;
        };
        let mut import_cursor = statement.walk();
        for name in statement.children_by_field_name("name", &mut import_cursor) {
            let imported = field(name, source, "name").unwrap_or_else(|| text(name, source));
            let alias = field(name, source, "alias").unwrap_or(imported);
            let entries = imports.entry((module, imported)).or_default();
            if let Some(existing) = entries
                .iter_mut()
                .find(|(existing_alias, _)| *existing_alias == alias)
            {
                existing.1 = existing.1.min(statement.end_byte());
            } else {
                entries.push((alias, statement.end_byte()));
            }
        }
    }
    imports
}

#[cfg(test)]
fn is_prepared_receiver_registration_candidate(call_id: usize) -> bool {
    PREPARED_SYNTAX_CONTEXT.with(|context| {
        context.borrow().as_ref().is_some_and(|prepared| {
            prepared
                .receiver_registration_candidates
                .contains_key(&call_id)
        })
    })
}

#[cfg(test)]
fn is_prepared_receiver_registration_conflict(call_id: usize) -> bool {
    PREPARED_SYNTAX_CONTEXT.with(|context| {
        context.borrow().as_ref().is_some_and(|prepared| {
            prepared
                .receiver_registration_conflicts
                .contains_key(&call_id)
        })
    })
}

pub(super) fn extract_template_context(
    node: Node<'_>,
    source: &str,
) -> Option<TemplateContextFact> {
    PREPARED_SYNTAX_CONTEXT
        .with(|context| extract_prepared(node, source, context.borrow().as_ref()?))
}

fn extract_prepared(
    node: Node<'_>,
    source: &str,
    prepared: &PreparedSyntaxContext,
) -> Option<TemplateContextFact> {
    if node.kind() != "call" {
        return None;
    }
    let callee = node.child_by_field_name("function")?;
    if callee.kind() != "identifier" {
        return None;
    }
    let alias = text(callee, source);
    let arguments = node.child_by_field_name("arguments")?;
    let candidates = prepared.render_candidates.get(alias)?;
    let root = std::cell::OnceCell::new();
    crate::languages::manifests::semantic::syntax_execution::project_context_key(
        crate::languages::manifests::semantic::syntax_execution::ContextKeyRequest {
            rules: &prepared.language_context.syntax_rules,
            candidates,
            argument_count: arguments.named_child_count(),
            alias,
            position: SourcePosition {
                line: node.start_position().row + 1,
                column: node.start_position().column,
            },
        },
        &crate::languages::manifests::semantic::syntax_execution::ContextKeyResolvers {
            context_shape: &|index| {
                arguments.named_child(index).is_some_and(|context| {
                    context.kind() == "dictionary" && context.named_child_count() <= 32
                })
            },
            literal: &|index| {
                arguments
                    .named_child(index)
                    .and_then(|target| super::template_loaders::literal(target, source))
                    .map(str::to_owned)
            },
            imported: &|module, export| {
                root.get_or_init(|| lexical_import_owner(node, source, alias))
                    .is_some_and(|root| {
                        super::template_loaders::imported(
                            root,
                            source,
                            alias,
                            module,
                            export,
                            node.start_byte(),
                        )
                    })
            },
            context_keys: &|index| {
                let context = arguments.named_child(index)?;
                context
                    .named_children(&mut context.walk())
                    .map(|pair| {
                        if pair.kind() != "pair" {
                            return None;
                        }
                        super::template_loaders::literal(pair.child_by_field_name("key")?, source)
                            .map(str::to_owned)
                    })
                    .collect()
            },
        },
    )
}
#[cfg(test)]
fn test_python_context() -> Arc<LanguageContext> {
    let mut context = LanguageContext::default();
    context.syntax_rules = vec![
        SyntaxRule {
            pack: "django".into(),
            id: acdd_core::contracts::ids::RuleId::new("django.named_route.reverse").unwrap(),
            language: "python".into(),
            package_family: None,
            activation: Vec::new(),
            display: Default::default(),
            operation: SyntaxOperation::NamedRouteCall {
                module: "django.urls".into(),
                export: "reverse".into(),
                argument: 0,
                expression_prefix: "django.route_name.".into(),
            },
        },
        SyntaxRule {
            pack: "drf".into(),
            id: acdd_core::contracts::ids::RuleId::new("drf.router.register").unwrap(),
            language: "python".into(),
            package_family: None,
            activation: Vec::new(),
            display: Default::default(),
            operation: SyntaxOperation::ReceiverRegistration {
                module: "rest_framework.routers".into(),
                constructors: vec!["DefaultRouter".into()],
                member: "register".into(),
                path_argument: 0,
                handler_argument: 1,
                name_keyword: "basename".into(),
            },
        },
    ];
    context.prepare_named_member_rules();
    Arc::new(context)
}

#[cfg(test)]
fn parse_prepared_python(source: &str) -> tree_sitter::Tree {
    let mut parser = tree_sitter::Parser::new();
    parser.set_language(&super::language()).unwrap();
    let tree = parser.parse(source, None).unwrap();
    prepare_file(tree.root_node(), source, &test_python_context());
    tree
}

#[cfg(test)]
#[test]
fn reverse_call_candidate_rejects_unrelated_identifier_calls() {
    let source =
        "len(items)\nprint(items)\nreverse('home')\nurls.reverse('home')\nlogger.info(items)\n";
    let tree = parse_prepared_python(source);
    let root = tree.root_node();
    let mut cursor = root.walk();
    let calls = root
        .named_children(&mut cursor)
        .filter_map(|statement| statement.named_child(0))
        .collect::<Vec<_>>();

    assert_eq!(calls.len(), 5);
    assert_eq!(reverse_call_candidate(calls[0], source, "reverse"), None);
    assert_eq!(reverse_call_candidate(calls[1], source, "reverse"), None);
    let mut facts = crate::models::Facts::default();
    extract_reverse_route(calls[0], source, "consumer", 0, &mut facts);
    extract_reverse_route(calls[1], source, "consumer", 0, &mut facts);
    assert!(facts.references.is_empty());
    assert_eq!(
        reverse_call_candidate(calls[2], source, "reverse"),
        Some((Some("reverse"), None))
    );
    assert_eq!(
        reverse_call_candidate(calls[3], source, "reverse"),
        Some((None, Some("urls")))
    );
    assert_eq!(reverse_call_candidate(calls[4], source, "reverse"), None);
    clear_file_context();
}

#[cfg(test)]
#[test]
fn imported_reverse_alias_remains_a_candidate() {
    let source = "from django.urls import reverse as route_reverse\nroute_reverse('home')\n";
    let tree = parse_prepared_python(source);
    let root = tree.root_node();
    let call = root.named_child(1).unwrap().named_child(0).unwrap();
    let mut facts = crate::models::Facts::default();

    extract_reverse_route(call, source, "consumer", 0, &mut facts);

    assert_eq!(facts.references.len(), 1);
    assert_eq!(facts.references[0].expression, "django.route_name.home");
    clear_file_context();
}

#[cfg(test)]
#[test]
fn receiver_registration_conflicts_are_prepared_once_per_module_scope() {
    let source = "from rest_framework.routers import DefaultRouter\nrouter = DefaultRouter()\nrouter.register('duplicate', First, basename='first')\nrouter.register('duplicate', Second, basename='second')\nrouter.register('unique', Third, basename='third')\ndef nested():\n    router.register('duplicate', Nested, basename='nested')\n";
    let tree = parse_prepared_python(source);
    let root = tree.root_node();
    let binding_counts = super::template_loaders::binding_counts(root, source);
    for name in ["DefaultRouter", "router", "First", "Nested", "missing"] {
        assert_eq!(
            binding_counts.count(name),
            super::template_loaders::binding_count(root, source, name),
            "binding count for {name}"
        );
    }

    let mut ids_by_line = std::collections::HashMap::new();
    let mut cursor = root.walk();
    for node in root.named_children(&mut cursor) {
        collect_registration_lines(node, source, &mut ids_by_line);
    }
    assert!(is_prepared_receiver_registration_candidate(ids_by_line[&3]));
    assert!(is_prepared_receiver_registration_candidate(ids_by_line[&4]));
    assert!(is_prepared_receiver_registration_candidate(ids_by_line[&5]));
    assert!(!is_prepared_receiver_registration_candidate(
        ids_by_line[&7]
    ));
    assert!(is_prepared_receiver_registration_conflict(ids_by_line[&3]));
    assert!(is_prepared_receiver_registration_conflict(ids_by_line[&4]));
    assert!(!is_prepared_receiver_registration_conflict(ids_by_line[&5]));
    assert!(!is_prepared_receiver_registration_conflict(ids_by_line[&7]));
    clear_file_context();
}

#[cfg(test)]
fn collect_registration_lines(
    node: Node<'_>,
    source: &str,
    output: &mut std::collections::HashMap<usize, usize>,
) {
    if node.kind() == "call"
        && node
            .child_by_field_name("function")
            .is_some_and(|callee| text(callee, source) == "router.register")
    {
        output.insert(node.start_position().row + 1, node.id());
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_registration_lines(child, source, output);
    }
}
