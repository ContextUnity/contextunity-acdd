//! Python `TYPE_CHECKING` guard analysis and single-write type-alias tracking.

use crate::ast::syntax::{field, text};
use crate::ast::walk::BitStack;
use crate::languages::programming::python::common::type_alias;
use crate::semantic::types::framework_facts::{GuardImportFact, TypeOnlyImportFact};
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

pub(crate) struct AliasWrites {
    writes: HashMap<String, (usize, bool)>,
    active: BitStack,
}

impl AliasWrites {
    pub(crate) fn new() -> Self {
        Self {
            writes: Default::default(),
            active: BitStack::new(),
        }
    }
    fn targets(
        node: Node<'_>,
        source: &str,
        alias: bool,
        writes: &mut std::collections::HashMap<String, (usize, bool)>,
    ) {
        if node.kind() == "identifier" {
            let name = text(node, source);
            if let Some(entry) = writes.get_mut(name) {
                entry.0 += 1;
                entry.1 &= alias;
            } else {
                writes.insert(name.to_owned(), (1, alias));
            }
        } else if matches!(
            node.kind(),
            "tuple_pattern"
                | "list_pattern"
                | "pattern_list"
                | "list_splat_pattern"
                | "dictionary_splat_pattern"
                | "expression_list"
        ) {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                Self::targets(child, source, false, writes);
            }
        }
    }
    pub(crate) fn enter_with_kind(&mut self, node: Node<'_>, kind: &str, source: &str) {
        let active = self.active.last().unwrap_or(true)
            && !matches!(kind, "function_definition" | "class_definition" | "lambda");
        self.active.push(active);
        if !active {
            return;
        }
        let (target, alias) = match kind {
            "assignment" => (node.child_by_field_name("left"), type_alias(node, source)),
            "augmented_assignment" | "for_statement" => (node.child_by_field_name("left"), false),
            "named_expression" => (node.child_by_field_name("name"), false),
            "as_pattern" => (node.child_by_field_name("alias"), false),
            _ => (None, false),
        };
        if let Some(target) = target {
            Self::targets(target, source, alias, &mut self.writes);
        }
        if kind == "delete_statement" {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                Self::targets(child, source, false, &mut self.writes);
            }
        }
        if matches!(kind, "import_statement" | "import_from_statement") {
            import_aliases(node, source, |bound| {
                let entry = self.writes.entry(bound.to_owned()).or_insert((0, true));
                entry.0 += 1;
                entry.1 = false;
            });
        }
    }
    pub(crate) fn exit(&mut self) {
        self.active.pop();
    }
    pub(crate) fn aliases(&self) -> HashSet<String> {
        self.writes
            .iter()
            .filter(|(_, (count, alias))| *count == 1 && *alias)
            .map(|(name, _)| name.clone())
            .collect()
    }
}

/// Each name an `import_statement` or `import_from_statement` binds: its alias, else the imported name (the
/// first dotted segment for a plain `import`).
fn import_aliases(node: Node<'_>, source: &str, mut emit: impl FnMut(&str)) {
    let mut cursor = node.walk();
    for child in node.children_by_field_name("name", &mut cursor) {
        let name = field(child, source, "name").unwrap_or_else(|| text(child, source));
        let alias = field(child, source, "alias").unwrap_or_else(|| {
            if node.kind() == "import_statement" {
                name.split('.').next().unwrap_or(name)
            } else {
                name
            }
        });
        emit(alias);
    }
}

fn target_names(node: Node<'_>, source: &str, names: &mut HashSet<String>) {
    if matches!(node.kind(), "identifier" | "attribute") {
        names.insert(text(node, source).to_owned());
    } else if matches!(
        node.kind(),
        "tuple_pattern" | "list_pattern" | "pattern_list"
    ) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            target_names(child, source, names);
        }
    }
}

fn written_names(node: Node<'_>, source: &str, names: &mut HashSet<String>) {
    match node.kind() {
        "function_definition" | "class_definition" => {
            if let Some(name) = field(node, source, "name") {
                names.insert(name.to_owned());
            }
            return;
        }
        "import_from_statement" | "import_statement" => {
            import_aliases(node, source, |alias| {
                names.insert(alias.to_owned());
            });
            return;
        }
        "assignment" | "augmented_assignment" | "for_statement" => {
            if let Some(target) = node.child_by_field_name("left") {
                target_names(target, source, names);
            }
        }
        "named_expression" => {
            if let Some(target) = node.child_by_field_name("name") {
                target_names(target, source, names);
            }
        }
        "as_pattern" => {
            if let Some(target) = node.child_by_field_name("alias") {
                target_names(target, source, names);
            }
        }
        "delete_statement" => {
            let mut cursor = node.walk();
            for target in node.named_children(&mut cursor) {
                target_names(target, source, names);
            }
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        written_names(child, source, names);
    }
}

fn guarded_imports(
    node: Node<'_>,
    source: &str,
    guard: Option<&GuardImportFact>,
    output: &mut Vec<TypeOnlyImportFact>,
) {
    match node.kind() {
        "import_from_statement" | "import_statement" => {
            import_aliases(node, source, |alias| {
                output.push(TypeOnlyImportFact {
                    alias: alias.to_owned(),
                    position: crate::languages::types::source_start(node),
                    guard_import: guard.cloned(),
                });
            });
        }
        "function_definition" | "class_definition" => {}
        _ => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                guarded_imports(
                    child,
                    source,
                    guard.filter(|_| node.kind() == "block"),
                    output,
                );
            }
        }
    }
}

fn is_type_checking_condition(condition: &str, known: &HashSet<String>) -> bool {
    condition == "TYPE_CHECKING"
        || condition.ends_with(".TYPE_CHECKING")
        || known.contains(condition)
}

/// Whether `node` sits directly in the body of an `if TYPE_CHECKING:` statement.
pub(super) fn type_checking_declaration(node: Node<'_>, source: &str) -> bool {
    node.parent()
        .and_then(|statement| statement.parent())
        .and_then(|body| {
            let guard = body.parent()?;
            (guard.child_by_field_name("consequence")? == body).then_some(guard)
        })
        .and_then(|guard| field(guard, source, "condition"))
        .is_some_and(|condition| is_type_checking_condition(condition.trim(), &HashSet::new()))
}

fn nested_guards(
    node: Node<'_>,
    source: &str,
    known: &HashSet<String>,
    output: &mut Vec<TypeOnlyImportFact>,
) {
    if node.kind() == "if_statement" {
        if let Some(condition) = field(node, source, "condition").map(str::trim) {
            if is_type_checking_condition(condition, known) {
                if let Some(consequence) = node.child_by_field_name("consequence") {
                    guarded_imports(consequence, source, None, output);
                }
                return;
            }
        }
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        nested_guards(child, source, known, output);
    }
}

fn record_guard_from_import(
    statement: Node<'_>,
    source: &str,
    known_guards: &mut HashSet<String>,
    safe_guards: &mut HashMap<String, GuardImportFact>,
) {
    let mut names = statement.walk();
    for child in statement.children_by_field_name("name", &mut names) {
        if field(child, source, "name").unwrap_or_else(|| text(child, source)) == "TYPE_CHECKING" {
            let alias = field(child, source, "alias").unwrap_or("TYPE_CHECKING");
            known_guards.insert(alias.to_owned());
            safe_guards.insert(
                alias.to_owned(),
                GuardImportFact {
                    alias: alias.to_owned(),
                    position: crate::languages::types::source_start(statement),
                },
            );
        }
    }
}

fn record_guard_import(
    statement: Node<'_>,
    source: &str,
    known_guards: &mut HashSet<String>,
    safe_guards: &mut HashMap<String, GuardImportFact>,
) {
    let mut names = statement.walk();
    for child in statement.children_by_field_name("name", &mut names) {
        let name = field(child, source, "name").unwrap_or_else(|| text(child, source));
        if matches!(name, "typing" | "typing_extensions") {
            let alias = field(child, source, "alias").unwrap_or(name);
            let guard = format!("{alias}.TYPE_CHECKING");
            known_guards.insert(guard.clone());
            safe_guards.insert(
                guard,
                GuardImportFact {
                    alias: alias.to_owned(),
                    position: crate::languages::types::source_start(statement),
                },
            );
        }
    }
}

pub(super) fn type_only_imports(module: Node<'_>, source: &str) -> Vec<TypeOnlyImportFact> {
    let mut known_guards = HashSet::new();
    let mut safe_guards: HashMap<String, GuardImportFact> = HashMap::new();
    let mut output = Vec::new();
    let mut cursor = module.walk();
    for statement in module.named_children(&mut cursor) {
        if !safe_guards.is_empty() {
            let mut writes = HashSet::new();
            written_names(statement, source, &mut writes);
            safe_guards.retain(|guard, _| {
                !writes.contains(guard)
                    && !writes.contains(guard.split('.').next().unwrap_or(guard.as_str()))
            });
        }
        match statement.kind() {
            "import_from_statement"
                if matches!(
                    field(statement, source, "module_name"),
                    Some("typing" | "typing_extensions")
                ) =>
            {
                record_guard_from_import(statement, source, &mut known_guards, &mut safe_guards);
            }
            "import_statement" => {
                record_guard_import(statement, source, &mut known_guards, &mut safe_guards);
            }
            "if_statement" => {
                if let Some(condition) = field(statement, source, "condition").map(str::trim) {
                    if is_type_checking_condition(condition, &known_guards) {
                        if let Some(consequence) = statement.child_by_field_name("consequence") {
                            guarded_imports(
                                consequence,
                                source,
                                safe_guards.get(condition),
                                &mut output,
                            );
                        }
                    } else {
                        nested_guards(statement, source, &known_guards, &mut output);
                    }
                }
            }
            "function_definition"
            | "class_definition"
            | "decorated_definition"
            | "try_statement"
            | "with_statement"
            | "for_statement"
            | "while_statement"
            | "match_statement" => {
                nested_guards(statement, source, &known_guards, &mut output);
            }
            _ => {}
        }
    }
    output
}
