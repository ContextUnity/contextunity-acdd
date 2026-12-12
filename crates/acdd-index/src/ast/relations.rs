use super::syntax::{text, Syntax};
use crate::models::{Edge, Facts, Node, Reference};

#[derive(Clone, Copy)]
pub(crate) struct RelationSpan<'a, 'tree> {
    pub node: Syntax<'tree>,
    pub source: &'a str,
    pub owner: &'a str,
    pub offset: usize,
    pub parent: Option<Option<Syntax<'tree>>>,
}

impl<'a, 'tree> RelationSpan<'a, 'tree> {
    #[inline]
    pub(crate) fn from_ctx(ctx: &crate::languages::types::SyntaxContext<'a, 'tree>) -> Self {
        Self {
            node: ctx.node,
            source: ctx.source,
            owner: ctx.owner,
            offset: ctx.offset,
            parent: ctx.ancestors.map(|ancestors| ancestors.last().copied()),
        }
    }

    #[inline]
    fn parent(self) -> Option<Syntax<'tree>> {
        self.parent.unwrap_or_else(|| self.node.parent())
    }
}

pub(crate) fn reference(facts: &mut Facts, owner: &str, expression: &str, kind: &str, line: usize) {
    if expression.is_empty() || expression == "_" {
        return;
    }
    facts.references.push(Reference {
        source: owner.into(),
        expression: expression.into(),
        kind: kind.into(),
        line,
        column: 0,
        alias: None,
        module: None,
        dynamic: !expression
            .replace(ELEMENT_SEGMENT, "")
            .chars()
            .all(|c| c.is_alphanumeric() || "_.:".contains(c)),
        receiver_hint: None,
    });
}

pub(crate) fn type_name<'a>(node: Syntax<'_>, source: &'a str) -> &'a str {
    if matches!(
        node.kind(),
        "generic_type" | "generic_function" | "subscript"
    ) {
        node.child_by_field_name("name")
            .or_else(|| node.child_by_field_name("value"))
            .or_else(|| node.child_by_field_name("function"))
            .map(|n| text(n, source))
            .unwrap_or_else(|| text(node, source))
    } else {
        text(node, source)
    }
}

pub(crate) fn type_references_at(
    facts: &mut Facts,
    owner: &str,
    type_node: Syntax<'_>,
    source: &str,
    line_offset: usize,
) {
    type_references_impl(facts, owner, type_node, source, line_offset, None);
}

pub(crate) fn type_references_with_value_queries(
    facts: &mut Facts,
    owner: &str,
    type_node: Syntax<'_>,
    source: &str,
    line: usize,
    line_offset: usize,
) {
    type_references_impl(facts, owner, type_node, source, line_offset, Some(line));
}

fn type_references_impl(
    facts: &mut Facts,
    owner: &str,
    type_node: Syntax<'_>,
    source: &str,
    line_offset: usize,
    legacy_line: Option<usize>,
) {
    let mut stack = vec![(type_node, false)];
    while let Some((n, value_query)) = stack.pop() {
        let position = n.start_position();
        let exact_position = legacy_line.is_none() || value_query;
        let line = if exact_position {
            position.row + line_offset + 1
        } else {
            legacy_line.unwrap_or(line_offset)
        };
        match n.kind() {
            "scoped_type_identifier" | "attribute" => {
                let name = text(n, source);
                reference(facts, owner, name, "references", line);
                if exact_position {
                    facts
                        .references
                        .last_mut()
                        .expect("reference was pushed")
                        .column = position.column;
                }
            }
            "type_identifier" | "identifier" => {
                let name = text(n, source);
                if !name.starts_with('\'')
                    && !matches!(
                        name,
                        "_" | "self"
                            | "cls"
                            | "this"
                            | "true"
                            | "false"
                            | "None"
                            | "nil"
                            | "null"
                            | "infer"
                    )
                    && !is_declaring_type_parameter(n, source, name)
                {
                    reference(facts, owner, name, "references", line);
                    if exact_position {
                        facts
                            .references
                            .last_mut()
                            .expect("reference was pushed")
                            .column = position.column;
                    }
                }
            }
            _ => {
                let direct_query =
                    n.kind() == "type_query" && !n.has_error() && n.named_child_count() == 1;
                let mut cursor = n.walk();
                for child in n.named_children(&mut cursor) {
                    stack.push((child, direct_query && child.kind() == "identifier"));
                }
            }
        }
    }
}

fn is_declaring_type_parameter(node: Syntax<'_>, source: &str, name: &str) -> bool {
    let mut current = node.parent();
    while let Some(ancestor) = current {
        if let Some(params) = ancestor.child_by_field_name("type_parameters") {
            let mut cursor = params.walk();
            for param in params.named_children(&mut cursor) {
                if param.kind() == "type_parameter" {
                    if let Some(param_name) =
                        param.child_by_field_name("name").map(|n| text(n, source))
                    {
                        if param_name == name {
                            return true;
                        }
                    } else if text(param, source).split_whitespace().next() == Some(name) {
                        return true;
                    }
                }
            }
        }
        if ancestor.kind() == "infer_type" {
            if let Some(param) = ancestor
                .child_by_field_name("type_parameter")
                .or_else(|| ancestor.named_child(0))
            {
                if text(param, source) == name {
                    return true;
                }
            }
        }
        current = ancestor.parent();
    }
    false
}

pub(crate) fn decorator_references(span: RelationSpan<'_, '_>, facts: &mut Facts) {
    let (node, source, id, offset) = (span.node, span.source, span.owner, span.offset);
    for decorator in decorators(node) {
        if let Some(expr) = decorator.named_child(0) {
            let name = expr.child_by_field_name("function").unwrap_or(expr);
            reference(
                facts,
                id,
                text(name, source),
                "decorates",
                decorator.start_position().row + offset + 1,
            );
        }
    }
}

pub(crate) fn decorators(node: Syntax<'_>) -> Vec<Syntax<'_>> {
    let container = node
        .parent()
        .filter(|p| matches!(p.kind(), "decorated_definition" | "export_statement"))
        .unwrap_or(node);
    let mut c = container.walk();
    let mut result: Vec<_> = container
        .named_children(&mut c)
        .filter(|n| n.kind() == "decorator")
        .collect();
    if container != node {
        let mut c = node.walk();
        result.extend(
            node.named_children(&mut c)
                .filter(|n| n.kind() == "decorator"),
        );
    }
    if node.kind() == "method_definition" {
        let mut previous = node.prev_named_sibling();
        while let Some(decorator) = previous.filter(|n| n.kind() == "decorator") {
            result.push(decorator);
            previous = decorator.prev_named_sibling();
        }
    }
    result
}

struct FieldOwner<'a> {
    id: &'a str,
    qualname: &'a str,
    path: &'a str,
    is_test: bool,
    language: &'a str,
}

fn add_field(
    facts: &mut Facts,
    owner: &FieldOwner<'_>,
    name: &str,
    line: usize,
    end_line: usize,
) -> String {
    let qualname = format!("{}.{name}", owner.qualname);
    if let Some(n) = facts.nodes.iter().find(|n| {
        (n.kind == crate::models::tags::NodeKind::Field
            || matches!(n.kind.as_str(), "method" | "function"))
            && n.qualname == qualname
    }) {
        return n.id.clone();
    }
    let id = format!("field:{}:{line}:{qualname}", owner.path);
    facts.nodes.push(Node {
        native_semantic: None,
        id: id.clone(),
        kind: crate::models::tags::NodeKind::Field,
        name: name.into(),
        qualname,
        path: owner.path.into(),
        line,
        end_line,
        is_test: owner.is_test,
        language: crate::models::tags::LanguageId::parse(owner.language)
            .expect("recognized language profile"),
        generated: false,
        details: serde_json::Value::Null,
    });
    facts.edges.push(Edge {
        src: owner.id.into(),
        dst: id.clone(),
        kind: "contains".into(),
        path: owner.path.into(),
        line,
        evidence: "field declaration".into(),
        confidence: "exact".into(),
    });
    id
}

/// Node-kind vocabulary a language contributes to mutation fact extraction.
pub(crate) struct MutationShape {
    pub fields: &'static [&'static str],
    pub assignments: &'static [&'static str],
    pub members: &'static [&'static str],
    /// Mutable borrow expressions (`&mut place`); empty for languages without borrows.
    pub borrows: &'static [&'static str],
    pub calls: &'static [&'static str],
    /// Receiver methods that mutate the field they are invoked on, including interior mutability.
    pub mutating_methods: &'static [&'static str],
    /// Unary operators that write their operand (`delete a.x`); other unary operators read.
    pub unary_writes: &'static [&'static str],
    /// Whether a local binding of the name (`node`, `name`, source) encloses the write, so it cannot
    /// reach a same-named parameter. Scoping is the extractor's job: the linker only sees names.
    pub shadowed: fn(Syntax<'_>, &str, &str) -> bool,
    /// Maps a write target or mutating-call receiver to the place it borrows
    /// (`*m.get_mut(k).unwrap()` -> `m`); `None` when it is not a borrow of a place.
    pub borrowed_place: for<'t> fn(Syntax<'t>, &str) -> Option<Syntax<'t>>,
}

/// [`MutationShape::borrowed_place`] for languages without borrowing accessors.
pub(crate) fn no_borrowed_place<'t>(_: Syntax<'t>, _: &str) -> Option<Syntax<'t>> {
    None
}

/// Receiver and member-name children of a member node across grammars.
fn member_parts<'tree>(node: Syntax<'tree>) -> Option<(Syntax<'tree>, Syntax<'tree>)> {
    let base = node
        .child_by_field_name("value")
        .or_else(|| node.child_by_field_name("object"))?;
    let name = ["field", "attribute", "property"]
        .iter()
        .find_map(|name| node.child_by_field_name(name))?;
    Some((base, name))
}

/// Path segment standing for an indexed element in a write path (`a.items[i].name` -> `a.items.[].name`).
pub(crate) const ELEMENT_SEGMENT: &str = "[]";

/// Collects the member path of a write target, peeling indexing, parentheses and `*` derefs.
fn member_segments(
    node: Syntax<'_>,
    source: &str,
    members: &[&str],
    segments: &mut Vec<String>,
) -> Option<()> {
    match node.kind() {
        kind if members.contains(&kind) => {
            let (base, name) = member_parts(node)?;
            let name = text(name, source);
            if name.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            member_segments(base, source, members, segments)?;
            segments.push(name.to_owned());
        }
        "index_expression" | "subscript" | "subscript_expression" => {
            member_segments(node.named_child(0)?, source, members, segments)?;
            segments.push(ELEMENT_SEGMENT.to_owned());
        }
        "parenthesized_expression" => {
            return member_segments(node.named_child(0)?, source, members, segments);
        }
        "unary_expression" if node.child(0)?.kind() == "*" => {
            return member_segments(node.named_child(0)?, source, members, segments);
        }
        "identifier" | "self" | "this" => segments.push(text(node, source).to_owned()),
        _ => return None,
    }
    Some(())
}

/// Resolves a write target to the member path it mutates (`self.items[i].name` -> `self.items.name`).
///
/// Writes through a borrowing accessor resolve to the borrowed place, and writes whose root a local
/// binding shadows resolve to nothing.
fn written_path(node: Syntax<'_>, source: &str, shape: &MutationShape) -> Option<String> {
    let place = (shape.borrowed_place)(node, source).unwrap_or(node);
    let mut segments = Vec::new();
    member_segments(place, source, shape.members, &mut segments)?;
    while segments.last().is_some_and(|s| s == ELEMENT_SEGMENT) {
        segments.pop();
    }
    if segments.len() < 2 || (shape.shadowed)(node, &segments[0], source) {
        return None;
    }
    Some(segments.join("."))
}

/// Whether an assignment-shaped node writes: unary operators other than `delete` read.
fn writes_operand(node: Syntax<'_>, source: &str, shape: &MutationShape) -> bool {
    node.kind() != "unary_expression"
        || node
            .child_by_field_name("operator")
            .is_some_and(|op| shape.unary_writes.contains(&text(op, source)))
}

/// Emits `mutates` for `&mut place` borrows and for mutating method calls on a field.
fn mutating_access(span: RelationSpan<'_, '_>, facts: &mut Facts, shape: &MutationShape) {
    let node = span.node;
    let target = if shape.borrows.contains(&node.kind()) {
        let mut cursor = node.walk();
        let is_mut = node
            .children(&mut cursor)
            .any(|child| child.kind() == "mutable_specifier");
        is_mut.then(|| node.child_by_field_name("value")).flatten()
    } else if shape.calls.contains(&node.kind()) {
        node.child_by_field_name("function")
            .map(|callee| match callee.child_by_field_name("function") {
                Some(inner) if callee.kind() == "generic_function" => inner,
                _ => callee,
            })
            .filter(|callee| shape.members.contains(&callee.kind()))
            .and_then(member_parts)
            .filter(|(_, method)| shape.mutating_methods.contains(&text(*method, span.source)))
            .map(|(receiver, _)| receiver)
    } else {
        None
    };
    if let Some(path) = target.and_then(|t| written_path(t, span.source, shape)) {
        let line = node.start_position().row + span.offset + 1;
        reference(facts, span.owner, &path, "mutates", line);
    }
}

pub(crate) fn mutation(span: RelationSpan<'_, '_>, facts: &mut Facts, shape: &MutationShape) {
    let node = span.node;
    let is_field = shape.fields.contains(&node.kind());
    let is_assign =
        shape.assignments.contains(&node.kind()) && writes_operand(node, span.source, shape);
    if !is_field && !is_assign {
        return mutating_access(span, facts, shape);
    }
    let (source, owner, offset) = (span.source, span.owner, span.offset);
    let line = node.start_position().row + offset + 1;
    let Some(p_idx) = facts.nodes.iter().rposition(|n| n.id == owner) else {
        return;
    };

    if is_field {
        if let Some(name) = node.child_by_field_name("name") {
            let field_text = text(name, source);
            let owner_meta = {
                let p = &facts.nodes[p_idx];
                (
                    p.id.clone(),
                    p.qualname.clone(),
                    p.path.clone(),
                    p.is_test,
                    p.language,
                )
            };
            let meta = FieldOwner {
                id: &owner_meta.0,
                qualname: &owner_meta.1,
                path: &owner_meta.2,
                is_test: owner_meta.3,
                language: owner_meta.4.as_str(),
            };
            add_field(
                facts,
                &meta,
                field_text,
                line,
                node.end_position().row + offset + 1,
            );
        }
    }
    if !is_assign {
        return;
    }
    let Some(left) = node
        .child_by_field_name("left")
        .or_else(|| node.child_by_field_name("argument"))
    else {
        return;
    };
    let stores =
        node.child_by_field_name("type").is_none() || node.child_by_field_name("right").is_some();
    let is_class_or_struct = matches!(facts.nodes[p_idx].kind.as_str(), "class" | "struct");
    if is_class_or_struct && left.kind() == "identifier" {
        let field_name = text(left, source);
        let (owner_meta, p_path, p_id) = {
            let p = &facts.nodes[p_idx];
            (
                (
                    p.id.clone(),
                    p.qualname.clone(),
                    p.path.clone(),
                    p.is_test,
                    p.language,
                ),
                p.path.clone(),
                p.id.clone(),
            )
        };
        let meta = FieldOwner {
            id: &owner_meta.0,
            qualname: &owner_meta.1,
            path: &owner_meta.2,
            is_test: owner_meta.3,
            language: owner_meta.4.as_str(),
        };
        let id = add_field(
            facts,
            &meta,
            field_name,
            line,
            node.end_position().row + offset + 1,
        );
        // Annotation-only declarations (`balance: int`) declare the field but store nothing.
        if stores {
            facts.edges.push(Edge {
                src: p_id,
                dst: id,
                kind: "mutates".into(),
                path: p_path,
                line,
                evidence: field_name.into(),
                confidence: "exact".into(),
            });
        }
    } else if stores {
        if let Some(path) = written_path(left, source, shape) {
            reference(facts, owner, &path, "mutates", line);
        }
    }
}

pub(crate) fn member_access(span: RelationSpan<'_, '_>, facts: &mut Facts, member_kinds: &[&str]) {
    let node = span.node;
    if !member_kinds.contains(&node.kind()) {
        return;
    }
    let expr = text(node, span.source);
    if !expr.starts_with("self.")
        && !expr.starts_with("this.")
        && !expr.starts_with("cls.")
        && !expr.starts_with("self?.")
        && !expr.starts_with("this?.")
    {
        return;
    }
    if expr
        .split('.')
        .any(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
    {
        return;
    }
    if let Some(parent) = span.parent() {
        if matches!(
            parent.kind(),
            "assignment"
                | "augmented_assignment"
                | "assignment_expr"
                | "compound_assignment_expr"
                | "assignment_expression"
                | "augmented_assignment_expression"
                | "update_expression"
        ) && (parent.child_by_field_name("left") == Some(node)
            || parent.child_by_field_name("argument") == Some(node))
        {
            return;
        }
        if matches!(parent.kind(), "call" | "call_expression")
            && parent.child_by_field_name("function") == Some(node)
        {
            return;
        }
    }
    if let Some(field) = node.child_by_field_name("field") {
        if field.kind() == "integer_literal" {
            return;
        }
    }
    let line = node.start_position().row + span.offset + 1;
    reference(facts, span.owner, expr, "references", line);
}

pub(crate) fn implicit_fields(facts: &mut Facts) {
    let fields_to_add = {
        let node_map: hashbrown::HashMap<&str, (&str, &str)> = facts
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), (n.qualname.as_str(), n.kind.as_str())))
            .collect();
        let class_map: hashbrown::HashMap<&str, usize> = facts
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| matches!(n.kind.as_str(), "class" | "interface" | "struct"))
            .map(|(idx, n)| (n.qualname.as_str(), idx))
            .collect();
        let class_methods: hashbrown::HashSet<(&str, &str)> = facts
            .nodes
            .iter()
            .filter(|n| matches!(n.kind.as_str(), "method" | "function"))
            .filter_map(|n| {
                let (q, _) = n.qualname.rsplit_once('.')?;
                Some((q, n.name.as_str()))
            })
            .collect();

        let mut list = Vec::new();
        for r in &facts.references {
            if r.kind != "mutates" {
                continue;
            }
            let Some(name) = r
                .expression
                .strip_prefix("self.")
                .or_else(|| r.expression.strip_prefix("this."))
            else {
                continue;
            };
            if name.contains('.') {
                continue;
            }
            if let Some(&(source_qualname, _)) = node_map.get(r.source.as_str()) {
                if let Some((q, _)) = source_qualname.rsplit_once('.') {
                    if class_methods.contains(&(q, name)) {
                        continue;
                    }
                    if let Some(&class_idx) = class_map.get(q) {
                        list.push((class_idx, name.to_string(), r.line));
                    }
                }
            }
        }
        list
    };

    for (class_idx, name, line) in fields_to_add {
        let (id, qualname, path, is_test, language) = {
            let class = &facts.nodes[class_idx];
            (
                class.id.clone(),
                class.qualname.clone(),
                class.path.clone(),
                class.is_test,
                class.language,
            )
        };
        let owner_meta = FieldOwner {
            id: &id,
            qualname: &qualname,
            path: &path,
            is_test,
            language: language.as_str(),
        };
        add_field(facts, &owner_meta, &name, line, line);
    }
}
