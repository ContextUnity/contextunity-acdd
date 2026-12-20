use super::common::{source_position, Position};
use crate::ast::syntax::{text, Syntax};
use crate::ast::walk::walk_in_order;
use crate::languages::{context::LanguageContext, manifests, programming::typescript};
use crate::models::ReceiverHint;
use crate::semantic::types::{
    framework_facts::{ComponentMacroFact, ComponentMacroRole, ExtractionRuleOrigin, VueSlotFact},
    primitives::{SourcePosition, TypeExpr},
};
use std::collections::{BTreeMap, HashSet};

pub(super) struct RegisteredComponent {
    pub alias: String,
    pub wrapper: Option<String>,
    pub origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin,
}

pub(super) struct SetupFactOutputs<'a> {
    pub macro_calls: &'a mut Vec<ComponentMacroFact>,
    pub setup_callables: &'a mut BTreeMap<String, (ReceiverHint, Position)>,
    pub duplicate_callables: &'a mut HashSet<String>,
    pub typed_props: &'a mut BTreeMap<String, BTreeMap<String, Position>>,
    pub duplicate_typed_props: &'a mut HashSet<String>,
    pub typed_iterables: &'a mut BTreeMap<String, TypeExpr>,
    pub duplicate_typed_iterables: &'a mut HashSet<String>,
    pub typed_slots: &'a mut Vec<VueSlotFact>,
    pub typed_slots_invalid: &'a mut bool,
    pub typed_slot_calls: &'a mut usize,
    pub shadowed_producers: &'a mut HashSet<String>,
    pub setup_reassignments: &'a mut HashSet<String>,
    pub registered_components: &'a mut BTreeMap<String, RegisteredComponent>,
    pub duplicate_components: &'a mut HashSet<String>,
    pub component_reassignments: &'a mut HashSet<String>,
}

impl SetupFactOutputs<'_> {
    /// Records a reassigned identifier in the setup or the component scope.
    fn record_reassignment(&mut self, setup_script: bool, name: &str) {
        let target = if setup_script {
            &mut *self.setup_reassignments
        } else {
            &mut *self.component_reassignments
        };
        target.insert(name.to_owned());
    }

    fn invalidate_typed_slots(&mut self) {
        *self.typed_slots_invalid = true;
    }
    fn push_macro_call(&mut self, fact: ComponentMacroFact) {
        self.macro_calls.push(fact);
    }

    /// Counts one typed slot call and returns how many were seen so far.
    fn count_typed_slot_call(&mut self) -> usize {
        *self.typed_slot_calls += 1;
        *self.typed_slot_calls
    }
}

fn record_setup_reassignment(
    node: Syntax<'_>,
    source: &str,
    setup_script: bool,
    output: &mut SetupFactOutputs<'_>,
) {
    let field_name = match node.kind() {
        "assignment_expression" | "augmented_assignment_expression" => "left",
        "update_expression" => "argument",
        _ => return,
    };
    let Some(target_node) = node
        .child_by_field_name(field_name)
        .filter(|n| n.kind() == "identifier")
    else {
        return;
    };
    output.record_reassignment(setup_script, text(target_node, source));
}
/// Records component registrations and setup-scope producers declared by a top-level statement.
fn record_top_level_declaration(
    node: Syntax<'_>,
    source: &str,
    setup_script: bool,
    output: &mut SetupFactOutputs<'_>,
    rules: &LanguageContext,
) {
    if !setup_script && node.kind() == "export_statement" {
        collect_registered_component(
            node,
            source,
            output.registered_components,
            output.duplicate_components,
            rules,
        );
    }
    if setup_script && matches!(node.kind(), "function_declaration" | "class_declaration") {
        if let Some(name) = node.child_by_field_name("name") {
            insert_macro_name(text(name, source), output.shadowed_producers);
        }
    }
}

/// Records the facts of one `<script setup>` declarator directly under a top-level declaration.
fn record_setup_declarator(
    node: Syntax<'_>,
    source: &str,
    statement_kind: &str,
    const_declaration: bool,
    typescript: bool,
    output: &mut SetupFactOutputs<'_>,
    rules: &LanguageContext,
) {
    if matches!(
        statement_kind,
        "lexical_declaration" | "variable_declaration"
    ) {
        if let Some(name) = node.child_by_field_name("name") {
            insert_macro_name(text(name, source), output.shadowed_producers);
        }
        if typescript
            && !*output.typed_slots_invalid
            && node.kind() == "variable_declarator"
            && node
                .child_by_field_name("value")
                .is_some_and(|value| is_slot_call(value, source, rules))
        {
            output.invalidate_typed_slots();
        }
    }
    if statement_kind == "lexical_declaration"
        && const_declaration
        && node.kind() == "variable_declarator"
    {
        collect_typed_prop_declaration(
            node,
            source,
            output.typed_props,
            output.duplicate_typed_props,
            rules,
            output.macro_calls,
        );
        collect_setup_callable_declaration(
            node,
            source,
            output.setup_callables,
            output.duplicate_callables,
            rules,
            output.macro_calls,
        );
        if typescript {
            collect_typed_iterable_declaration(
                node,
                source,
                output.typed_iterables,
                output.duplicate_typed_iterables,
            );
        }
    }
}

fn record_setup_expression_macro(
    node: Syntax<'_>,
    source: &str,
    depth: usize,
    typescript: bool,
    output: &mut SetupFactOutputs<'_>,
    rules: &LanguageContext,
) {
    let Some(call) = node
        .named_child(0)
        .filter(|child| child.kind() == "call_expression")
    else {
        return;
    };
    if let Some(fact) = macro_fact(call, source, rules, None) {
        output.push_macro_call(fact);
    }
    if depth == 0 && typescript && !*output.typed_slots_invalid && is_slot_call(call, source, rules)
    {
        let typed_slot_calls = output.count_typed_slot_call();
        if typed_slot_calls > 1 || collect_typed_slot_call(call, source, output.typed_slots) {
            output.invalidate_typed_slots();
        }
    }
}

/// Collects Vue setup and component facts during one depth-first syntax walk.
fn record_setup_import_shadow_and_slots(
    node: Syntax<'_>,
    source: &str,
    (depth, in_import, setup_script, typescript): (usize, bool, bool, bool),
    output: &mut SetupFactOutputs<'_>,
    rules: &LanguageContext,
) {
    if setup_script && in_import {
        if node.kind() == "import_specifier" {
            if let Some(local) = node
                .child_by_field_name("alias")
                .or_else(|| node.child_by_field_name("name"))
            {
                insert_macro_name(text(local, source), output.shadowed_producers);
            }
        } else if node.kind() == "identifier" {
            insert_macro_name(text(node, source), output.shadowed_producers);
        }
    }
    record_setup_reassignment(node, source, setup_script, output);
    if setup_script && node.kind() == "expression_statement" {
        record_setup_expression_macro(node, source, depth, typescript, output, rules);
    }
}

pub(super) fn collect_setup_facts(
    root: Syntax<'_>,
    source: &str,
    setup_script: bool,
    typescript: bool,
    output: &mut SetupFactOutputs<'_>,
    rules: &LanguageContext,
) {
    let mut contexts = Vec::new();
    let statements: Vec<_> = root.named_children(&mut root.walk()).collect();
    for statement in statements.into_iter().rev() {
        walk_in_order(statement, false, &mut |node, entering| {
            if !entering {
                contexts.pop();
                return;
            }
            let direct = node.parent() == Some(root);
            let (depth, statement_kind, const_declaration, in_import, active) = if direct {
                let kind = node.kind();
                (
                    0usize,
                    kind,
                    kind == "lexical_declaration"
                        && node
                            .child_by_field_name("kind")
                            .is_some_and(|keyword| text(keyword, source) == "const"),
                    kind == "import_statement",
                    true,
                )
            } else if let Some((depth, kind, constant, import, active)) = contexts.last().copied() {
                (depth + 1, kind, constant, import, active)
            } else {
                (0, "", false, false, false)
            };
            contexts.push((
                depth,
                statement_kind,
                const_declaration,
                in_import,
                active && !(in_import && node.kind() == "import_specifier"),
            ));
            if !active {
                return;
            }
            if depth == 0 {
                record_top_level_declaration(node, source, setup_script, output, rules);
            } else if depth == 1 && setup_script {
                record_setup_declarator(
                    node,
                    source,
                    statement_kind,
                    const_declaration,
                    typescript,
                    output,
                    rules,
                );
            }
            record_setup_import_shadow_and_slots(
                node,
                source,
                (depth, in_import, setup_script, typescript),
                output,
                rules,
            );
        });
    }
}

fn insert_macro_name(name: &str, output: &mut HashSet<String>) {
    output.insert(name.to_owned());
}

fn is_slot_call(node: Syntax<'_>, source: &str, rules: &LanguageContext) -> bool {
    node.kind() == "call_expression"
        && node.child_by_field_name("function").is_some_and(|callee| {
            callee.kind() == "identifier"
                && rules
                    .component_macro(text(callee, source))
                    .is_some_and(|(_, role)| role == ComponentMacroRole::Slots)
        })
}

fn macro_fact(
    call: Syntax<'_>,
    source: &str,
    rules: &LanguageContext,
    binding: Option<String>,
) -> Option<ComponentMacroFact> {
    let callee = call.child_by_field_name("function")?;
    if callee.kind() != "identifier" {
        return None;
    }
    let callee = text(callee, source);
    let (rule, role) = rules.component_macro(callee)?;
    let annotation = (role == ComponentMacroRole::Props)
        .then(|| call.child_by_field_name("type_arguments")?.named_child(0))
        .flatten()
        .filter(|argument| argument.kind() != "object_type")
        .map(|argument| typescript::value_flow::type_annotations::named_type(argument, source))
        .filter(|ty| !matches!(ty, TypeExpr::Unknown));
    let at = source_position(source, call.start_byte());
    Some(ComponentMacroFact {
        origin: ExtractionRuleOrigin {
            pack: rule.pack.clone(),
            rule: rule.id.to_string(),
        },
        role,
        callee: callee.into(),
        binding,
        position: SourcePosition {
            line: at.line,
            column: at.column,
        },
        annotation,
    })
}

fn collect_typed_iterable_declaration(
    declaration: Syntax<'_>,
    source: &str,
    output: &mut BTreeMap<String, TypeExpr>,
    duplicates: &mut HashSet<String>,
) {
    let (Some(name), Some(annotation)) = (
        declaration
            .child_by_field_name("name")
            .filter(|node| node.kind() == "identifier"),
        declaration.child_by_field_name("type"),
    ) else {
        return;
    };
    let Some(ty) = annotation.named_child(0) else {
        return;
    };
    let element = if ty.kind() == "array_type" {
        ty.named_child(0)
    } else if ty.kind() == "generic_type"
        && ty
            .child_by_field_name("name")
            .is_some_and(|base| text(base, source) == "Array")
    {
        ty.child_by_field_name("type_arguments").and_then(|args| {
            (args.named_child_count() == 1)
                .then(|| args.named_child(0))
                .flatten()
        })
    } else {
        None
    };
    let Some(element) =
        element.filter(|node| matches!(node.kind(), "type_identifier" | "identifier"))
    else {
        return;
    };
    let binding = text(name, source).to_owned();
    if output
        .insert(
            binding.clone(),
            TypeExpr::Named {
                name: text(element, source).to_owned(),
            },
        )
        .is_some()
    {
        duplicates.insert(binding);
    }
}

fn collect_typed_prop_declaration(
    declaration: Syntax<'_>,
    source: &str,
    output: &mut BTreeMap<String, BTreeMap<String, Position>>,
    duplicates: &mut HashSet<String>,
    rules: &LanguageContext,
    macro_calls: &mut Vec<ComponentMacroFact>,
) {
    let (Some(name), Some(value)) = (
        declaration.child_by_field_name("name"),
        declaration.child_by_field_name("value"),
    ) else {
        return;
    };
    if name.kind() != "identifier"
        || value.kind() != "call_expression"
        || !value.child_by_field_name("function").is_some_and(|callee| {
            rules
                .component_macro(text(callee, source))
                .is_some_and(|(_, role)| role == ComponentMacroRole::Props)
        })
    {
        return;
    }
    if let Some(fact) = macro_fact(value, source, rules, Some(text(name, source).into())) {
        macro_calls.push(fact);
    }
    let Some(type_arguments) = value.child_by_field_name("type_arguments") else {
        return;
    };
    let Some(object_type) = type_arguments
        .named_child(0)
        .filter(|node| node.kind() == "object_type")
    else {
        return;
    };
    if type_arguments.named_child_count() != 1 {
        return;
    }
    let mut properties = BTreeMap::new();
    collect_typed_prop_members(object_type, source, "", &mut properties, 0);
    let binding = text(name, source).to_owned();
    if output.insert(binding.clone(), properties).is_some() {
        duplicates.insert(binding);
    }
}

fn collect_setup_callable_declaration(
    declaration: Syntax<'_>,
    source: &str,
    output: &mut BTreeMap<String, (ReceiverHint, Position)>,
    duplicates: &mut HashSet<String>,
    rules: &LanguageContext,
    macro_calls: &mut Vec<ComponentMacroFact>,
) {
    let (Some(name), Some(value)) = (
        declaration.child_by_field_name("name"),
        declaration.child_by_field_name("value"),
    ) else {
        return;
    };
    if value.kind() != "call_expression"
        || !value.child_by_field_name("function").is_some_and(|callee| {
            rules
                .component_macro(text(callee, source))
                .is_some_and(|(_, role)| role == ComponentMacroRole::Emits)
        })
        || name.kind() != "identifier"
    {
        return;
    }
    let binding = text(name, source);
    let Some(fact) = macro_fact(value, source, rules, Some(binding.into())) else {
        return;
    };
    let hint = ReceiverHint::ConfiguredMacroCallable {
        origin: fact.origin.clone(),
        producer: fact.callee.clone(),
    };
    macro_calls.push(fact);
    let position = source_position(source, declaration.end_byte());
    if output
        .insert(binding.to_owned(), (hint, position))
        .is_some()
    {
        duplicates.insert(binding.to_owned());
    }
}

fn collect_typed_slot_call(call: Syntax<'_>, source: &str, output: &mut Vec<VueSlotFact>) -> bool {
    let Some(args) = call.child_by_field_name("type_arguments") else {
        return true;
    };
    if args.named_child_count() != 1 {
        return true;
    }
    let Some(slots) = args
        .named_child(0)
        .filter(|node| node.kind() == "object_type")
    else {
        return true;
    };
    for signature in slots.named_children(&mut slots.walk()) {
        if signature.kind() != "method_signature" {
            return true;
        }
        let Some(name) = signature
            .child_by_field_name("name")
            .filter(|node| node.kind() == "property_identifier")
        else {
            return true;
        };
        let Some(params) = signature.child_by_field_name("parameters") else {
            return true;
        };
        if params.named_child_count() != 1 {
            return true;
        }
        let Some(param) = params
            .named_child(0)
            .filter(|node| node.kind() == "required_parameter")
        else {
            return true;
        };
        let Some(props) = param
            .child_by_field_name("type")
            .and_then(|annotation| annotation.named_child(0))
            .filter(|node| node.kind() == "object_type")
        else {
            return true;
        };
        for property in props.named_children(&mut props.walk()) {
            if property.kind() != "property_signature" {
                return true;
            }
            let Some(binding) = property
                .child_by_field_name("name")
                .filter(|node| node.kind() == "property_identifier")
            else {
                return true;
            };
            let Some(ty) = property
                .child_by_field_name("type")
                .and_then(|annotation| annotation.named_child(0))
                .filter(|node| matches!(node.kind(), "type_identifier" | "identifier"))
            else {
                return true;
            };
            if output.len() >= 128 {
                return true;
            }
            let at = source_position(source, binding.start_byte());
            output.push(VueSlotFact {
                slot: text(name, source).to_owned(),
                binding: text(binding, source).to_owned(),
                position: SourcePosition {
                    line: at.line,
                    column: at.column,
                },
                type_expr: TypeExpr::Named {
                    name: text(ty, source).to_owned(),
                },
            });
        }
    }
    false
}

fn collect_registered_component(
    statement: Syntax<'_>,
    source: &str,
    output: &mut BTreeMap<String, RegisteredComponent>,
    duplicates: &mut HashSet<String>,
    rules: &LanguageContext,
) {
    for rule in &rules.syntax_rules {
        let manifests::syntax::SyntaxOperation::ComponentOptions {
            export,
            components_key,
            ..
        } = &rule.operation
        else {
            continue;
        };
        collect_configured_component(
            statement,
            source,
            output,
            duplicates,
            rule,
            export,
            components_key,
        );
    }
}

fn component_options_object<'t>(
    statement: Syntax<'t>,
    source: &str,
    export: &str,
) -> Option<(Syntax<'t>, bool)> {
    if !text(statement, source)
        .trim_start()
        .starts_with("export default")
    {
        return None;
    }
    let value = statement.child_by_field_name("value")?;
    if value.kind() == "object" {
        return Some((value, false));
    }
    if value.kind() != "call_expression"
        || !value
            .child_by_field_name("function")
            .is_some_and(|callee| text(callee, source) == export)
    {
        return None;
    }
    let arguments = value.child_by_field_name("arguments")?;
    if arguments.named_child_count() != 1 {
        return None;
    }
    let options = arguments
        .named_child(0)
        .filter(|node| node.kind() == "object")?;
    Some((options, true))
}

fn component_registration_name<'a>(key: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    match key.kind() {
        "property_identifier" => Some(text(key, source)),
        "string" => {
            let raw = text(key, source);
            (raw.len() >= 2 && !raw.contains('\\')).then(|| &raw[1..raw.len() - 1])
        }
        _ => None,
    }
}

fn collect_configured_component(
    statement: Syntax<'_>,
    source: &str,
    output: &mut BTreeMap<String, RegisteredComponent>,
    duplicates: &mut HashSet<String>,
    rule: &manifests::syntax::SyntaxRule,
    export: &str,
    components_key: &str,
) {
    let Some((options, wrapped)) = component_options_object(statement, source, export) else {
        return;
    };
    let mut cursor = options.walk();
    let mut properties = options.named_children(&mut cursor).filter(|node| {
        node.kind() == "pair"
            && node
                .child_by_field_name("key")
                .is_some_and(|key| text(key, source) == components_key)
    });
    let (Some(property), None) = (properties.next(), properties.next()) else {
        return;
    };
    let Some(registrations) = property
        .child_by_field_name("value")
        .filter(|node| node.kind() == "object")
    else {
        return;
    };
    for entry in registrations.named_children(&mut registrations.walk()) {
        if entry.kind() != "pair" {
            continue;
        }
        let (Some(key), Some(value)) = (
            entry.child_by_field_name("key"),
            entry.child_by_field_name("value"),
        ) else {
            continue;
        };
        if value.kind() != "identifier" {
            continue;
        }
        let Some(name) = component_registration_name(key, source) else {
            continue;
        };
        if name.is_empty() || (output.len() >= 128 && !output.contains_key(name)) {
            continue;
        }
        if output
            .insert(
                name.to_owned(),
                RegisteredComponent {
                    alias: text(value, source).to_owned(),
                    wrapper: wrapped.then(|| rule.key()),
                    origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin {
                        pack: rule.pack.clone(),
                        rule: rule.id.to_string(),
                    },
                },
            )
            .is_some()
        {
            duplicates.insert(name.to_owned());
        }
    }
}

fn collect_typed_prop_members(
    object_type: Syntax<'_>,
    source: &str,
    prefix: &str,
    output: &mut BTreeMap<String, Position>,
    depth: usize,
) {
    if depth >= 8 || output.len() >= 128 {
        return;
    }
    let mut unique = BTreeMap::new();
    let mut duplicates = HashSet::new();
    for property in object_type.named_children(&mut object_type.walk()) {
        if property.kind() != "property_signature" {
            continue;
        }
        let Some(key) = property
            .child_by_field_name("name")
            .filter(|key| key.kind() == "property_identifier")
        else {
            continue;
        };
        let member = text(key, source).to_owned();
        if unique.insert(member.clone(), (property, key)).is_some() {
            duplicates.insert(member);
        }
    }
    for member in duplicates {
        unique.remove(&member);
    }
    for (member, (property, key)) in unique {
        if output.len() >= 128 {
            break;
        }
        let path = if prefix.is_empty() {
            member
        } else {
            format!("{prefix}.{member}")
        };
        output.insert(path.clone(), source_position(source, key.start_byte()));
        if let Some(nested) = property
            .child_by_field_name("type")
            .and_then(|annotation| annotation.named_child(0))
            .filter(|node| node.kind() == "object_type")
        {
            collect_typed_prop_members(nested, source, &path, output, depth + 1);
        }
    }
}
