use super::scope_facts::nearest_binding_scope;
use crate::ast::syntax::{text, Syntax};
use crate::languages::types::SyntaxContext;
use crate::semantic::types::primitives::SourcePosition;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

#[derive(Serialize)]
pub(crate) struct CommonJsBinding {
    alias: String,
    module: String,
    declaration: SourcePosition,
    completed: SourcePosition,
    invalidated: bool,
    captured_safe: bool,
}

pub(crate) fn commonjs_default_callable(node: Syntax<'_>, source: &str) -> bool {
    if !matches!(node.kind(), "function_expression" | "arrow_function") {
        return false;
    }
    let Some(assignment) = node
        .parent()
        .filter(|parent| parent.kind() == "assignment_expression")
    else {
        return false;
    };
    if assignment
        .child_by_field_name("right")
        .is_none_or(|right| right.id() != node.id())
        || !assignment.parent().is_some_and(|parent| {
            parent.kind() == "expression_statement"
                && parent.parent().is_some_and(|root| root.kind() == "program")
        })
    {
        return false;
    }
    let Some(left) = assignment
        .child_by_field_name("left")
        .filter(|left| left.kind() == "member_expression")
    else {
        return false;
    };
    left.child_by_field_name("object")
        .is_some_and(|object| object.kind() == "identifier" && text(object, source) == "module")
        && left
            .child_by_field_name("property")
            .is_some_and(|property| {
                property.kind() == "property_identifier" && text(property, source) == "exports"
            })
}

/// `module.exports = new Client()` for a `const`-required package exports a value whose surface
/// stays outside the workspace. The `#instance` suffix never resolves to an indexed module, so its
/// members cannot bind to same-named workspace exports.
fn exported_instance_module(value: Syntax<'_>, source: &str) -> Option<String> {
    let assignment = value.parent()?;
    let left = assignment.child_by_field_name("left")?;
    if text(left, source) != "module.exports" {
        return None;
    }
    let mut constructor = value.child_by_field_name("constructor")?;
    while let Some(object) = constructor.child_by_field_name("object") {
        constructor = object;
    }
    let constructor = text(constructor, source);
    let program = assignment.parent()?.parent()?;
    let mut cursor = program.walk();
    let found = program.named_children(&mut cursor).find_map(|statement| {
        let mut cursor = statement.walk();
        let module = statement.named_children(&mut cursor).find_map(|item| {
            let module = required_module(item.child_by_field_name("value")?, source)?;
            let mut locals = Vec::new();
            collect_require_bindings(item.child_by_field_name("name")?, source, &mut locals);
            let bound = locals
                .iter()
                .any(|(_, local)| local.as_deref() == Some(constructor));
            (bound && stable_module_binding(item, source)).then_some(module)
        });
        module
    });
    found
        .filter(|module| !module.starts_with(['.', '/']))
        .map(|module| format!("{module}#instance"))
}

pub(super) fn required_module(value: Syntax<'_>, source: &str) -> Option<String> {
    if value.kind() == "new_expression" {
        return exported_instance_module(value, source);
    }
    if value.kind() != "call_expression" {
        return None;
    }
    let callee = value.child_by_field_name("function")?;
    if text(callee, source).trim() != "require" {
        return None;
    }
    let argument = value.child_by_field_name("arguments")?.named_child(0)?;
    if argument.kind() != "string" {
        return None;
    }
    let raw = text(argument, source).trim();
    let quote = raw.chars().next()?;
    if !matches!(quote, '\'' | '"') || raw.chars().last()? != quote {
        return None;
    }
    Some(raw[1..raw.len() - 1].to_owned())
}

pub(super) fn stable_module_binding(node: Syntax<'_>, source: &str) -> bool {
    let Some(declaration) = node
        .parent()
        .filter(|parent| parent.kind() == "lexical_declaration")
    else {
        return false;
    };
    if declaration
        .child_by_field_name("kind")
        .is_none_or(|kind| text(kind, source) != "const")
    {
        return false;
    }
    let mut current = Some(node);
    while let Some(ancestor) = current {
        match ancestor.kind() {
            "program" | "source_file" => return true,
            "statement_block" => return false,
            _ => current = ancestor.parent(),
        }
    }
    false
}

pub(super) fn collect_require_bindings(
    pattern: Syntax<'_>,
    source: &str,
    imports: &mut Vec<(String, Option<String>)>,
) {
    match pattern.kind() {
        "identifier" | "shorthand_property_identifier_pattern" => {
            let name = text(pattern, source).to_owned();
            imports.push((name.clone(), Some(name)));
        }
        "pair_pattern" => {
            let Some(key) = pattern.child_by_field_name("key") else {
                return;
            };
            let Some(value) = pattern.child_by_field_name("value") else {
                return;
            };
            let local = if value.kind() == "assignment_pattern" {
                value.child_by_field_name("left").unwrap_or(value)
            } else {
                value
            };
            if matches!(
                local.kind(),
                "identifier" | "shorthand_property_identifier_pattern"
            ) {
                imports.push((
                    text(key, source).to_owned(),
                    Some(text(local, source).to_owned()),
                ));
            }
        }
        "assignment_pattern" => {
            if let Some(left) = pattern.child_by_field_name("left") {
                collect_require_bindings(left, source, imports);
            }
        }
        "object_pattern" | "array_pattern" | "rest_pattern" => {
            let mut cursor = pattern.walk();
            for child in pattern.named_children(&mut cursor) {
                collect_require_bindings(child, source, imports);
            }
        }
        _ => {}
    }
}

pub(super) fn require_is_shadowed(ctx: &SyntaxContext<'_, '_>) -> bool {
    let Some(shadowed_require_scopes) = ctx
        .file_state
        .typescript()
        .map(|state| &state.shadowed_require_scopes)
    else {
        return false;
    };
    let mut current = Some(ctx.node);
    while let Some(scope) = current {
        if shadowed_require_scopes.contains(&scope.id()) {
            return true;
        }
        current = scope.parent();
    }
    false
}

fn position(node: Node<'_>, offset: usize, completed: bool) -> SourcePosition {
    let point = if completed {
        node.end_position()
    } else {
        node.start_position()
    };
    SourcePosition {
        line: point.row + offset + 1,
        column: point.column,
    }
}

fn names<'a>(node: Node<'_>, source: &'a str, output: &mut Vec<&'a str>) {
    match node.kind() {
        "identifier" | "shorthand_property_identifier_pattern" => output.push(text(node, source)),
        "pair_pattern" => {
            if let Some(value) = node.child_by_field_name("value") {
                names(value, source, output);
            }
        }
        "assignment_pattern" => {
            if let Some(left) = node.child_by_field_name("left") {
                names(left, source, output);
            }
        }
        "required_parameter" | "optional_parameter" => {
            if let Some(name) = node
                .child_by_field_name("name")
                .or_else(|| node.child_by_field_name("pattern"))
            {
                names(name, source, output);
            }
        }
        "formal_parameters"
        | "object_pattern"
        | "array_pattern"
        | "rest_pattern"
        | "parenthesized_expression"
        | "non_null_expression" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                names(child, source, output);
            }
        }
        _ => {}
    }
}

fn target<'a>(node: Node<'_>, source: &'a str, output: &mut Vec<&'a str>) {
    match node.kind() {
        "member_expression" | "subscript_expression" => {
            if let Some(object) = node.child_by_field_name("object") {
                target(object, source, output);
            }
        }
        "pair_pattern" | "assignment_pattern" => {
            if let Some(value) = node
                .child_by_field_name("value")
                .or_else(|| node.child_by_field_name("left"))
            {
                target(value, source, output);
            }
        }
        "object_pattern"
        | "array_pattern"
        | "rest_pattern"
        | "parenthesized_expression"
        | "non_null_expression" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                target(child, source, output);
            }
        }
        _ => names(node, source, output),
    }
}

fn receiver_is_called(mut node: Node<'_>, source: &str) -> bool {
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "member_expression" | "subscript_expression"
                if parent.child_by_field_name("object") == Some(node) =>
            {
                node = parent
            }
            "call_expression" => return parent.child_by_field_name("function") == Some(node),
            "new_expression" => return parent.child_by_field_name("constructor") == Some(node),
            // Extending a base reads the binding without exposing it to mutation.
            "class_heritage" | "extends_clause" => return true,
            "unary_expression" => {
                return parent
                    .child_by_field_name("operator")
                    .is_some_and(|operator| text(operator, source) == "typeof")
            }
            _ => return false,
        }
    }
    false
}

fn candidate_declaration_name(node: Node<'_>, declaration_ids: &[usize]) -> bool {
    let mut child = node;
    let mut parent = node.parent();
    while let Some(ancestor) = parent {
        if ancestor.kind() == "assignment_pattern"
            && ancestor.child_by_field_name("right") == Some(child)
        {
            return false;
        }
        if ancestor.kind() == "variable_declarator" {
            return declaration_ids.contains(&ancestor.id())
                && ancestor.child_by_field_name("name").is_some_and(|name| {
                    name.start_byte() <= node.start_byte() && node.end_byte() <= name.end_byte()
                });
        }
        child = ancestor;
        parent = ancestor.parent();
    }
    false
}

fn inert_initializer(node: Node<'_>, depth: usize) -> bool {
    if depth == 0 || node.named_child_count() > 64 {
        return false;
    }
    match node.kind() {
        "number" | "string" | "true" | "false" | "null" => true,
        "parenthesized_expression" => {
            node.named_child_count() == 1
                && node
                    .named_child(0)
                    .is_some_and(|child| inert_initializer(child, depth - 1))
        }
        "array" => {
            let mut cursor = node.walk();
            let inert = node
                .named_children(&mut cursor)
                .all(|child| inert_initializer(child, depth - 1));
            inert
        }
        "object" => {
            let mut cursor = node.walk();
            let inert = node.named_children(&mut cursor).all(|child| {
                child.kind() == "pair"
                    && child
                        .child_by_field_name("key")
                        .is_some_and(|key| matches!(key.kind(), "property_identifier" | "string"))
                    && child
                        .child_by_field_name("value")
                        .is_some_and(|value| inert_initializer(value, depth - 1))
            });
            inert
        }
        _ => false,
    }
}

fn inert_require(node: Node<'_>, source: &str) -> bool {
    required_module(node, source).is_some()
        && node
            .child_by_field_name("arguments")
            .is_some_and(|arguments| arguments.named_child_count() == 1)
}

fn collect_require_declarator_candidates(
    declaration: Node<'_>,
    source: &str,
    offset: usize,
    captured_safe: bool,
    candidates: &mut Vec<CommonJsBinding>,
    declaration_ids: &mut Vec<usize>,
) {
    let Some((name, module)) = declaration
        .child_by_field_name("name")
        .filter(|name| matches!(name.kind(), "identifier" | "object_pattern"))
        .zip(
            declaration
                .child_by_field_name("value")
                .filter(|value| inert_require(*value, source))
                .and_then(|value| required_module(value, source)),
        )
    else {
        return;
    };
    let mut imports = Vec::new();
    collect_require_bindings(name, source, &mut imports);
    for (_, alias) in imports {
        let Some(alias) = alias else {
            continue;
        };
        candidates.push(CommonJsBinding {
            alias,
            module: module.clone(),
            declaration: position(declaration, offset, false),
            completed: position(declaration, offset, true),
            invalidated: false,
            captured_safe,
        });
        declaration_ids.push(declaration.id());
    }
}

fn collect_lexical_commonjs_candidates(
    statement: Node<'_>,
    source: &str,
    offset: usize,
    captured_safe: &mut bool,
    candidates: &mut Vec<CommonJsBinding>,
    declaration_ids: &mut Vec<usize>,
) {
    let is_const = statement
        .child_by_field_name("kind")
        .is_some_and(|kind| text(kind, source) == "const");
    let mut decl_cursor = statement.walk();
    for declaration in statement
        .named_children(&mut decl_cursor)
        .filter(|node| node.kind() == "variable_declarator")
    {
        if is_const {
            collect_require_declarator_candidates(
                declaration,
                source,
                offset,
                *captured_safe,
                candidates,
                declaration_ids,
            );
        }
        let unsafe_init = !is_const
            || declaration
                .child_by_field_name("value")
                .is_some_and(|value| !inert_initializer(value, 8) && !inert_require(value, source));
        if unsafe_init {
            *captured_safe = false;
        }
    }
}

fn collect_commonjs_candidates(
    root: Node<'_>,
    source: &str,
    offset: usize,
) -> (Vec<CommonJsBinding>, Vec<usize>) {
    let mut candidates = Vec::new();
    let mut declaration_ids = Vec::new();
    let mut captured_safe = true;
    let mut cursor = root.walk();
    for statement in root.named_children(&mut cursor) {
        if matches!(
            statement.kind(),
            "comment"
                | "import_statement"
                | "function_declaration"
                | "generator_function_declaration"
                | "empty_statement"
        ) {
            continue;
        }
        if statement.kind() != "lexical_declaration" {
            captured_safe = false;
            continue;
        }
        collect_lexical_commonjs_candidates(
            statement,
            source,
            offset,
            &mut captured_safe,
            &mut candidates,
            &mut declaration_ids,
        );
    }
    (candidates, declaration_ids)
}

fn collect_commonjs_binding_scopes<'a>(
    nodes: &[Node<'_>],
    source: &'a str,
    aliases: &HashSet<&str>,
) -> (HashMap<usize, HashSet<&'a str>>, HashMap<usize, usize>) {
    let mut bindings: HashMap<usize, HashSet<&'a str>> = HashMap::new();
    let mut declaration_scopes = HashMap::new();
    let mut bound = Vec::new();
    for &node in nodes {
        let (pattern, scope) = match node.kind() {
            "variable_declarator" => (
                node.child_by_field_name("name"),
                nearest_binding_scope(
                    node,
                    node.parent()
                        .is_some_and(|parent| parent.kind() == "variable_declaration"),
                ),
            ),
            "formal_parameters" => (Some(node), nearest_binding_scope(node, true)),
            "arrow_function" => (node.child_by_field_name("parameter"), Some(node)),
            "function_expression" | "generator_function" | "generator_function_expression" => {
                (node.child_by_field_name("name"), Some(node))
            }
            "catch_clause" => (node.child_by_field_name("parameter"), Some(node)),
            "for_in_statement" if node.child_by_field_name("kind").is_some() => (
                node.child_by_field_name("left"),
                nearest_binding_scope(
                    node,
                    node.child_by_field_name("kind")
                        .is_some_and(|kind| text(kind, source) == "var"),
                ),
            ),
            "function_declaration" | "generator_function_declaration" | "class_declaration" => (
                node.child_by_field_name("name"),
                node.parent()
                    .and_then(|parent| nearest_binding_scope(parent, false)),
            ),
            _ => (None, None),
        };
        if let Some((pattern, scope)) = pattern.zip(scope) {
            bound.clear();
            names(pattern, source, &mut bound);
            for &name in bound.iter().filter(|name| aliases.contains(**name)) {
                bindings.entry(scope.id()).or_default().insert(name);
                declaration_scopes.entry(node.id()).or_insert(scope.id());
            }
        }
    }
    (bindings, declaration_scopes)
}

fn written_target<'tree>(node: Node<'tree>, source: &str) -> Option<Node<'tree>> {
    match node.kind() {
        "assignment_expression" | "augmented_assignment_expression" | "for_in_statement" => {
            node.child_by_field_name("left")
        }
        "update_expression" => node.child_by_field_name("argument"),
        "unary_expression"
            if node
                .child_by_field_name("operator")
                .is_some_and(|operator| text(operator, source) == "delete") =>
        {
            node.child_by_field_name("argument")
        }
        _ => None,
    }
}

fn safe_alias_use(node: Node<'_>, source: &str, declaration_ids: &[usize]) -> bool {
    candidate_declaration_name(node, declaration_ids)
        || node.kind() == "identifier"
            && node.parent().is_some_and(|parent| match parent.kind() {
                "variable_declarator" => parent.child_by_field_name("name") == Some(node),
                "member_expression" | "subscript_expression" => receiver_is_called(node, source),
                "call_expression" => parent.child_by_field_name("function") == Some(node),
                "new_expression" => parent.child_by_field_name("constructor") == Some(node),
                "class_heritage" | "extends_clause" => true,
                "unary_expression" => parent
                    .child_by_field_name("operator")
                    .is_some_and(|operator| text(operator, source) == "typeof"),
                _ => false,
            })
}

fn is_module_binding(
    node: Node<'_>,
    alias: &str,
    root_id: usize,
    bindings: &HashMap<usize, HashSet<&str>>,
) -> bool {
    let mut current = Some(node);
    while let Some(scope) = current {
        if bindings
            .get(&scope.id())
            .is_some_and(|names| names.contains(alias))
        {
            return scope.id() == root_id;
        }
        current = scope.parent();
    }
    true
}

fn invalidate_redeclared_aliases<'a>(
    node: Node<'_>,
    source: &'a str,
    candidates: &[CommonJsBinding],
    declaration_ids: &[usize],
    bound: &mut Vec<&'a str>,
    invalidated: &mut HashSet<&'a str>,
) {
    bound.clear();
    let Some(pattern) = node.child_by_field_name("name") else {
        return;
    };
    names(pattern, source, bound);
    invalidated.extend(bound.iter().copied().filter(|name| {
        candidates
            .iter()
            .zip(declaration_ids)
            .any(|(binding, id)| binding.alias == *name && *id != node.id())
    }));
}

pub(crate) fn commonjs_bindings(
    root: Node<'_>,
    source: &str,
    offset: usize,
    shadowed_require_scopes: &HashSet<usize>,
) -> Vec<CommonJsBinding> {
    if !matches!(root.kind(), "program" | "source_file")
        || shadowed_require_scopes.contains(&root.id())
    {
        return Vec::new();
    }
    let (mut candidates, declaration_ids) = collect_commonjs_candidates(root, source, offset);
    if candidates.is_empty() {
        return candidates;
    }
    let mut aliases: HashSet<&str> = candidates
        .iter()
        .map(|binding| binding.alias.as_str())
        .collect();
    aliases.insert("require");
    let mut pending = vec![root];
    let mut nodes = Vec::new();
    while let Some(node) = pending.pop() {
        nodes.push(node);
        let mut cursor = node.walk();
        pending.extend(node.named_children(&mut cursor));
    }
    let (bindings, declaration_scopes) = collect_commonjs_binding_scopes(&nodes, source, &aliases);
    let mut bound = Vec::new();
    let mut invalidated = HashSet::new();
    for node in nodes {
        if declaration_scopes.get(&node.id()) == Some(&root.id()) {
            invalidate_redeclared_aliases(
                node,
                source,
                &candidates,
                &declaration_ids,
                &mut bound,
                &mut invalidated,
            );
        }
        if let Some(written) = written_target(node, source) {
            bound.clear();
            target(written, source, &mut bound);
            invalidated.extend(bound.iter().copied().filter(|name| {
                aliases.contains(name) && is_module_binding(node, name, root.id(), &bindings)
            }));
        }
        let alias = text(node, source);
        if matches!(node.kind(), "identifier" | "shorthand_property_identifier")
            && aliases.contains(alias)
            && !safe_alias_use(node, source, &declaration_ids)
            && is_module_binding(node, alias, root.id(), &bindings)
        {
            invalidated.insert(alias);
        }
    }
    let require_invalidated = invalidated.contains("require");
    for binding in &mut candidates {
        binding.invalidated = require_invalidated || invalidated.contains(binding.alias.as_str());
    }
    candidates
}

pub(crate) fn normalize_ts_import(
    owner: &str,
    module: &str,
) -> Option<crate::languages::types::ImportPath> {
    let path = std::path::Path::new(module);
    let module = if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext,
                // `./types.d` names the declaration file `types.d.ts`.
                "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "d"
            ) || (cfg!(feature = "lang-vue") && ext == "vue")
                || (cfg!(feature = "lang-html") && matches!(ext, "html" | "htm" | "j2"))
        }) {
        crate::languages::registries::javascript_packages::javascript_stem(module)
    } else {
        module
    };
    let module = module.trim_end_matches("/index");
    if module.starts_with("./") || module.starts_with("../") {
        Some(crate::languages::types::ImportPath {
            namespace: crate::languages::types::relative_namespace(owner, module)?,
            relative: true,
            symbol_path: false,
        })
    } else {
        Some(crate::languages::types::ImportPath::absolute(
            module.replace('/', "."),
        ))
    }
}
