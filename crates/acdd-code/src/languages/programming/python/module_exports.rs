use super::lazy_exports;
use crate::ast::syntax::{field, text, ScopeBindings, Syntax};
use crate::languages::types::LazyExport;
use std::collections::{HashMap, HashSet};

fn mark_write(node: Syntax<'_>, source: &str, writes: &mut HashSet<String>) {
    match node.kind() {
        "identifier" => {
            writes.insert(text(node, source).to_owned());
        }
        "attribute" | "subscript" => {}
        _ => {
            let mut children = node.walk();
            for child in node.named_children(&mut children) {
                mark_write(child, source, writes);
            }
        }
    }
}

fn record_type_checking_import(
    statement: Syntax<'_>,
    source: &str,
    position: usize,
    aliases: &mut HashMap<String, Vec<(usize, bool)>>,
) {
    let mut names = statement.walk();
    for child in statement.children_by_field_name("name", &mut names) {
        if field(child, source, "name").unwrap_or_else(|| text(child, source)) == "TYPE_CHECKING" {
            let alias = field(child, source, "alias").unwrap_or("TYPE_CHECKING");
            aliases
                .entry(alias.to_owned())
                .or_default()
                .push((position, true));
        }
    }
}

fn invalidate_type_checking_rebinding(
    rebinding: Syntax<'_>,
    source: &str,
    position: usize,
    aliases: &mut HashMap<String, Vec<(usize, bool)>>,
) {
    match rebinding.kind() {
        "assignment" | "augmented_assignment" => {
            if let Some(left) = rebinding.child_by_field_name("left") {
                if let Some(events) = aliases.get_mut(text(left, source)) {
                    events.push((position, false));
                }
            }
        }
        "delete_statement" => {
            for name in text(rebinding, source)
                .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                .filter(|part| !part.is_empty())
            {
                if let Some(events) = aliases.get_mut(name) {
                    events.push((position, false));
                }
            }
        }
        _ => {}
    }
}

fn collect_type_checking_aliases(
    statement: Syntax<'_>,
    source: &str,
    aliases: &mut HashMap<String, Vec<(usize, bool)>>,
) {
    let position = statement.start_byte();
    if statement.kind() == "import_from_statement"
        && matches!(
            field(statement, source, "module_name"),
            Some("typing" | "typing_extensions")
        )
    {
        record_type_checking_import(statement, source, position, aliases);
        return;
    }

    let rebinding = if statement.kind() == "expression_statement" {
        statement
            .named_child(0)
            .filter(|expression| matches!(expression.kind(), "assignment" | "augmented_assignment"))
    } else {
        Some(statement)
    };
    if let Some(rebinding) = rebinding {
        invalidate_type_checking_rebinding(rebinding, source, position, aliases);
    }
}

pub(super) fn prepare(
    root: Syntax<'_>,
    source: &str,
    type_checking_aliases: &mut HashMap<String, Vec<(usize, bool)>>,
) {
    let mut cursor = root.walk();
    for statement in root.named_children(&mut cursor) {
        collect_type_checking_aliases(statement, source, type_checking_aliases);
    }
}

pub(super) struct ModuleExportCollector<'tree> {
    root: Syntax<'tree>,
    nested_scope_depth: usize,
    conditional_imports: HashSet<String>,
    conditional_writes: HashSet<String>,
    lazy_rebound_events: Vec<Syntax<'tree>>,
}

impl<'tree> ModuleExportCollector<'tree> {
    pub(super) fn new(root: Syntax<'tree>) -> Self {
        Self {
            root,
            nested_scope_depth: 0,
            conditional_imports: HashSet::new(),
            conditional_writes: HashSet::new(),
            lazy_rebound_events: Vec::new(),
        }
    }

    pub(super) fn observe(&mut self, node: Syntax<'tree>, entering: bool, source: &str) {
        let nested_scope = node.id() != self.root.id()
            && matches!(
                node.kind(),
                "function_definition" | "class_definition" | "lambda"
            );
        if !entering {
            if nested_scope && self.nested_scope_depth != 0 {
                self.nested_scope_depth -= 1;
            }
            return;
        }
        if self.nested_scope_depth != 0 {
            if nested_scope {
                self.nested_scope_depth += 1;
            }
            return;
        }
        if nested_scope {
            if node.kind() == "function_definition" && node.parent() != Some(self.root) {
                if let Some(name) = field(node, source, "name") {
                    self.conditional_writes.insert(name.to_owned());
                }
            }
            self.lazy_rebound_events.push(node);
            self.nested_scope_depth = 1;
            return;
        }
        self.observe_module_node(node, source);
    }

    fn observe_module_node(&mut self, node: Syntax<'tree>, source: &str) {
        if matches!(
            node.kind(),
            "assignment"
                | "augmented_assignment"
                | "delete_statement"
                | "import_statement"
                | "import_from_statement"
        ) {
            self.lazy_rebound_events.push(node);
        }
        if matches!(
            node.kind(),
            "assignment" | "augmented_assignment" | "for_statement" | "named_expression"
        ) && !direct_module_assignment(node)
        {
            if let Some(target) = node
                .child_by_field_name("left")
                .or_else(|| node.child_by_field_name("name"))
            {
                mark_write(target, source, &mut self.conditional_writes);
            }
        }
        if matches!(node.kind(), "as_pattern" | "delete_statement") {
            let mut targets = node.walk();
            for target in node.named_children(&mut targets) {
                mark_write(target, source, &mut self.conditional_writes);
            }
        }
        if matches!(node.kind(), "import_statement" | "import_from_statement")
            && node.parent() != Some(self.root)
        {
            let mut imported = HashMap::new();
            let _ = lazy_exports::imported_binding(node, source, &mut imported);
            self.conditional_imports.extend(imported.into_keys());
        }
    }

    fn collect(
        &self,
        source: &str,
        bindings: &ScopeBindings,
    ) -> Vec<crate::semantic::types::model::ExportBinding> {
        let mut imports = HashMap::new();
        let mut import_positions = HashMap::new();
        let mut assignments = HashMap::<String, usize>::new();
        let mut local_functions = HashMap::<String, Vec<usize>>::new();
        let mut local_aliases = Vec::new();
        let mut aliases = Vec::new();
        let mut imports_valid = true;
        let mut cursor = self.root.walk();
        for statement in self.root.named_children(&mut cursor) {
            if statement.kind() == "function_definition" {
                if let Some(name) = field(statement, source, "name") {
                    local_functions
                        .entry(name.to_owned())
                        .or_default()
                        .push(statement.start_byte());
                }
            }
            if matches!(
                statement.kind(),
                "import_statement" | "import_from_statement"
            ) {
                let mut names = HashMap::new();
                imports_valid &= lazy_exports::imported_binding(statement, source, &mut names);
                for (name, target) in names {
                    import_positions.insert(name.clone(), statement.start_byte());
                    imports_valid &= imports.insert(name, target).is_none();
                }
            }
            let Some(assignment) = statement
                .named_child(0)
                .filter(|node| direct_module_assignment(*node))
            else {
                continue;
            };
            let Some(name) = field(assignment, source, "left") else {
                continue;
            };
            *assignments.entry(name.to_owned()).or_default() += 1;
            if let Some(target) = assignment
                .child_by_field_name("right")
                .filter(|right| right.kind() == "identifier")
            {
                local_aliases.push((
                    name.to_owned(),
                    text(target, source).to_owned(),
                    assignment.start_byte(),
                ));
            }
            let Some(right) = assignment
                .child_by_field_name("right")
                .filter(|right| right.kind() == "attribute")
            else {
                continue;
            };
            let Some(receiver) = right
                .child_by_field_name("object")
                .filter(|object| object.kind() == "identifier")
            else {
                continue;
            };
            let Some(member) = field(right, source, "attribute") else {
                continue;
            };
            aliases.push((
                name.to_owned(),
                text(receiver, source).to_owned(),
                member.to_owned(),
                assignment.start_byte(),
            ));
        }
        if aliases.is_empty() && local_aliases.is_empty() {
            return Vec::new();
        }
        let rebound: HashSet<_> = bindings.rebindings.iter().map(String::as_str).collect();
        let mut exports: Vec<_> = aliases
            .into_iter()
            .filter(|(_, receiver, _, _)| {
                imports.contains_key(receiver) || self.conditional_imports.contains(receiver)
            })
            .map(|(name, receiver, member, assignment_position)| {
                let provider = imports_valid
                    .then(|| imports.get(&receiver))
                    .flatten()
                    .filter(|(_, imported_member)| imported_member.is_none())
                    .filter(|_| assignments.get(&name) == Some(&1))
                    .filter(|_| {
                        import_positions
                            .get(&receiver)
                            .is_some_and(|position| *position < assignment_position)
                    })
                    .filter(|_| !rebound.contains(receiver.as_str()));
                crate::semantic::types::model::ExportBinding {
                    name,
                    local: provider.map(|_| member),
                    module: provider.map(|(module, _)| module.clone()),
                    type_only: false,
                    star: false,
                }
            })
            .collect();
        exports.extend(
            local_aliases
                .into_iter()
                .filter_map(|(name, target, position)| {
                    let [declared_at] = local_functions.get(&target)?.as_slice() else {
                        return None;
                    };
                    (declared_at < &position
                        && assignments.get(&name) == Some(&1)
                        && !assignments.contains_key(&target)
                        && !rebound.contains(target.as_str())
                        && !local_functions.contains_key(&name)
                        && !imports.contains_key(&name)
                        && !imports.contains_key(&target)
                        && !self.conditional_imports.contains(&name)
                        && !self.conditional_imports.contains(&target)
                        && !self.conditional_writes.contains(&name)
                        && !self.conditional_writes.contains(&target))
                    .then_some(crate::semantic::types::model::ExportBinding {
                        name,
                        local: Some(target),
                        module: None,
                        type_only: false,
                        star: false,
                    })
                }),
        );
        exports
    }

    pub(super) fn outputs(
        &self,
        source: &str,
        bindings: &ScopeBindings,
    ) -> (
        Vec<crate::semantic::types::model::ExportBinding>,
        Vec<LazyExport>,
    ) {
        (
            self.collect(source, bindings),
            lazy_exports::extract(
                self.root,
                source,
                &bindings.rebindings,
                &self.lazy_rebound_events,
            ),
        )
    }
}

pub(super) fn direct_module_assignment(node: Syntax<'_>) -> bool {
    node.kind() == "assignment"
        && node
            .child_by_field_name("left")
            .is_some_and(|left| left.kind() == "identifier")
        && node
            .parent()
            .filter(|parent| parent.kind() == "expression_statement")
            .and_then(|parent| parent.parent())
            .is_some_and(|parent| parent.kind() == "module")
}

fn target_mentions_all(node: Syntax<'_>, source: &str) -> bool {
    match node.kind() {
        "identifier" => text(node, source) == "__all__",
        "subscript" => node
            .child_by_field_name("value")
            .is_some_and(|v| target_mentions_all(v, source)),
        _ => {
            let mut c = node.walk();
            let hit = node
                .named_children(&mut c)
                .any(|child| target_mentions_all(child, source));
            hit
        }
    }
}

fn has_nested_all_mutation(node: Syntax<'_>, source: &str) -> bool {
    let k = node.kind();
    if matches!(k, "function_definition" | "class_definition" | "lambda") {
        return false;
    }
    let mutated = match k {
        "assignment" | "augmented_assignment" => node
            .child_by_field_name("left")
            .is_some_and(|l| target_mentions_all(l, source)),
        "call" => node
            .child_by_field_name("function")
            .and_then(|f| (f.kind() == "attribute").then(|| f.child_by_field_name("object"))?)
            .is_some_and(|o| o.kind() == "identifier" && text(o, source) == "__all__"),
        "import_statement" | "import_from_statement" => {
            let mut imported = HashMap::new();
            let _ = lazy_exports::imported_binding(node, source, &mut imported);
            imported.contains_key("__all__")
        }
        "delete_statement" => target_mentions_all(node, source),
        _ => false,
    };
    mutated || {
        let mut c = node.walk();
        let hit = node
            .named_children(&mut c)
            .any(|ch| has_nested_all_mutation(ch, source));
        hit
    }
}

fn static_all_exports(root: Syntax<'_>, source: &str) -> Option<HashSet<String>> {
    let mut found: Option<HashSet<String>> = None;
    let mut cursor = root.walk();
    for statement in root.named_children(&mut cursor) {
        if let Some(expr) = statement
            .named_child(0)
            .filter(|_| statement.kind() == "expression_statement")
            .filter(|e| e.kind() == "assignment")
            .filter(|e| {
                e.child_by_field_name("left")
                    .is_some_and(|l| l.kind() == "identifier" && text(l, source) == "__all__")
            })
        {
            if found.is_some() {
                return None;
            }
            let names = lazy_exports::literal_set(expr.child_by_field_name("right")?, source)?;
            found = Some(names.into_iter().map(str::to_owned).collect());
        } else if has_nested_all_mutation(statement, source) {
            return None;
        }
    }
    found
}

/// Applies static module-level `__all__` declarations to module-level Python node visibility.
pub(super) fn finalize_file_visibility(
    root: Syntax<'_>,
    source: &str,
    facts: &mut crate::models::Facts,
) {
    let Some(all_names) = static_all_exports(root, source) else {
        return;
    };
    let Some(mod_node) = facts
        .nodes
        .iter()
        .find(|n| n.kind == crate::models::tags::NodeKind::Module)
    else {
        return;
    };
    let prefix = format!("{}.", mod_node.qualname);
    for node in &mut facts.nodes {
        if node.qualname.strip_prefix(&prefix) == Some(node.name.as_str()) {
            node.set_detail(
                crate::models::details::NodeDetailKey::IS_PUBLIC,
                serde_json::json!(all_names.contains(node.name.as_str())),
            );
        }
    }
}
