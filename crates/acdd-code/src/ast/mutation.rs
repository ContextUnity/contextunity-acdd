use super::places::{FrameSites, Place, PlaceScopes, PlaceVocab};
use super::relations::{reference, strip_receiver, RelationSpan};
use super::syntax::{text, Syntax};
use crate::models::{details::NodeDetailKey, Edge, Facts, Node};

/// Extract a persisted `field_type` annotation from a field declaration node's `type` child.
pub(super) fn extract_field_type(
    node: Syntax<'_>,
    source: &str,
    type_syntax: &crate::languages::types::TypeSyntax,
) -> Option<serde_json::Value> {
    let type_node = node.child_by_field_name("type")?;
    let raw = text(type_node, source).trim();
    let cleaned = raw
        .strip_prefix(':')
        .filter(|rest| !rest.starts_with(':'))
        .map_or(raw, str::trim);
    (!cleaned.is_empty()).then(|| serde_json::json!(type_syntax.annotation(cleaned)))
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
    span: (usize, usize),
    field_type: Option<serde_json::Value>,
    is_optional: bool,
    restricted_visibility: Option<&str>,
) -> String {
    let (line, end_line) = span;
    let qualname = format!("{}.{name}", owner.qualname);
    if let Some(n) = facts.nodes.iter().find(|n| {
        (n.kind == crate::models::tags::NodeKind::Field
            || matches!(n.kind.as_str(), "method" | "function"))
            && n.qualname == qualname
    }) {
        return n.id.clone();
    }
    let id = crate::models::NodeId::new("field", owner.path, line, &qualname).to_string();
    let mut details = serde_json::Map::new();
    if let Some(ft) = field_type {
        details.insert("field_type".into(), ft);
    }
    if is_optional {
        details.insert(NodeDetailKey::IS_OPTIONAL.into(), true.into());
    }
    if let Some(vis) = restricted_visibility {
        details.insert(NodeDetailKey::RESTRICTED_VISIBILITY.into(), vis.into());
        details.insert(NodeDetailKey::IS_PUBLIC.into(), false.into());
    }
    let details = if details.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::Value::Object(details)
    };
    facts.push_node(Node {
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
        details,
    });
    facts.push_edge(Edge {
        src: owner.id.into(),
        dst: id.clone(),
        kind: "contains".into(),
        path: owner.path.into(),
        line,
        evidence: "field declaration".into(),
        confidence: "exact".into(),
        in_loop: false,
    });
    id
}

/// Node-kind and method vocabulary a language contributes to mutation fact extraction.
pub(crate) struct MutationShape {
    pub fields: &'static [&'static str],
    pub assignments: &'static [&'static str],
    /// Receiver methods that mutate the place they are invoked on, including interior mutability.
    pub mutating_methods: &'static [&'static str],
    /// Unary operators that write their operand (`delete a.x`); other unary operators read.
    pub unary_writes: &'static [&'static str],
    /// Unnamed token kind directly on a field node that marks it optional (e.g. `"?"`).
    pub optional_marker: Option<&'static str>,
    /// Named child kind holding a field accessibility/visibility modifier.
    pub visibility_modifier_kind: Option<&'static str>,
    /// Modifier text values that mark a field non-public.
    pub restricted_visibility_tokens: &'static [&'static str],
    /// Container kinds whose nested fields are excluded when inside `member_containers`.
    pub nested_field_containers: &'static [&'static str],
    /// Enclosing member-container kinds above `nested_field_containers`.
    pub member_containers: &'static [&'static str],
    /// Ancestor kinds that terminate the nested-member walk.
    pub nested_field_boundaries: &'static [&'static str],
    pub places: PlaceVocab,
}

impl MutationShape {
    pub(crate) const NONE: Self = Self {
        fields: &[],
        assignments: &[],
        mutating_methods: &[],
        unary_writes: &[],
        optional_marker: None,
        visibility_modifier_kind: None,
        restricted_visibility_tokens: &[],
        nested_field_containers: &[],
        member_containers: &[],
        nested_field_boundaries: &[],
        places: PlaceVocab::NONE,
    };
}

fn restricted_field_visibility<'a>(
    node: Syntax<'_>,
    source: &'a str,
    shape: &MutationShape,
) -> Option<&'a str> {
    let kind = shape.visibility_modifier_kind?;
    let mut c = node.walk();
    let found = node
        .named_children(&mut c)
        .find(|ch| ch.kind() == kind)
        .map(|ch| text(ch, source).trim())
        .filter(|tok| shape.restricted_visibility_tokens.contains(tok));
    found
}

/// Whether `node` has a direct unnamed child token matching `marker`.
pub(crate) fn has_optional_marker(node: Syntax<'_>, marker: &str) -> bool {
    let mut c = node.walk();
    let found = node
        .children(&mut c)
        .any(|ch| !ch.is_named() && ch.kind() == marker);
    found
}

/// Whether `node` lies inside a `nested_field_containers` node nested within `member_containers`,
/// stopping at `nested_field_boundaries`.
pub(crate) fn is_nested_member_object_field(node: Syntax<'_>, shape: &MutationShape) -> bool {
    if shape.nested_field_containers.is_empty() || shape.member_containers.is_empty() {
        return false;
    }
    let mut saw_container = false;
    let mut cur = node.parent();
    while let Some(p) = cur {
        let k = p.kind();
        if shape.nested_field_boundaries.contains(&k) {
            return false;
        }
        if shape.nested_field_containers.contains(&k) {
            saw_container = true;
        } else if saw_container && shape.member_containers.contains(&k) {
            return true;
        }
        cur = p.parent();
    }
    false
}

/// Whether an assignment-shaped node writes: unary operators other than `delete` read.
fn writes_operand(node: Syntax<'_>, source: &str, shape: &MutationShape) -> bool {
    node.kind() != "unary_expression"
        || node
            .child_by_field_name("operator")
            .is_some_and(|op| shape.unary_writes.contains(&text(op, source)))
}

pub(crate) fn mutation<F: AsRef<FrameSites> + AsMut<FrameSites>>(
    span: RelationSpan<'_, '_>,
    facts: &mut Facts,
    shape: &MutationShape,
    syntax: Option<&crate::languages::types::CompiledSyntaxGrammar>,
    type_syntax: &crate::languages::types::TypeSyntax,
    (mut places, ancestors): (PlaceScopes<'_, F>, &[Syntax<'_>]),
) {
    let node = span.node;
    places.record(&shape.places, syntax, (node, ancestors), span.source);
    let written = |place: Option<Place>| place.and_then(|place| places.path(place));
    let is_field = shape.fields.contains(&node.kind());
    let is_assign =
        shape.assignments.contains(&node.kind()) && writes_operand(node, span.source, shape);
    if !is_field && !is_assign {
        if let Some(path) = written(
            shape
                .places
                .mutated(node, span.source, shape.mutating_methods),
        ) {
            let line = node.start_position().row + span.offset + 1;
            mutates(facts, span.owner, &path, line, node);
        }
        return;
    }
    let (source, owner, offset) = (span.source, span.owner, span.offset);
    let line = node.start_position().row + offset + 1;
    let Some(p_idx) = facts.nodes.iter().rposition(|n| n.id == owner) else {
        return;
    };

    if is_field && !is_nested_member_object_field(node, shape) {
        if let Some(name) = node.child_by_field_name("name") {
            let field_text = text(name, source);
            let is_optional = shape
                .optional_marker
                .is_some_and(|marker| has_optional_marker(node, marker));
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
                (line, node.end_position().row + offset + 1),
                extract_field_type(node, source, type_syntax),
                is_optional,
                restricted_field_visibility(node, source, shape),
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
            (line, node.end_position().row + offset + 1),
            extract_field_type(node, source, type_syntax),
            false,
            None,
        );
        // Annotation-only declarations (`balance: int`) declare the field but store nothing.
        if stores {
            facts.push_edge(Edge {
                src: p_id,
                dst: id,
                kind: "mutates".into(),
                path: p_path,
                line,
                evidence: field_name.into(),
                confidence: "exact".into(),
                in_loop: false,
            });
        }
    } else if stores && !shape.places.roots.contains(&left.kind()) {
        // Reassigning a bare root rebinds it and writes no place.
        if let Some(path) = written(shape.places.place(left, source)) {
            mutates(facts, owner, &path, line, node);
        }
    }
}

/// Adds fields a method mutates through its receiver (declared in `receiver_name` or ambient to the language).
pub(crate) fn implicit_fields(facts: &mut Facts, ambient_receivers: &[&str]) {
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

        let receivers: hashbrown::HashMap<&str, &str> = facts
            .nodes
            .iter()
            .filter_map(|n| {
                let receiver = n.detail_entry(NodeDetailKey::RECEIVER_NAME).as_str()?;
                Some((n.id.as_str(), receiver))
            })
            .collect();
        let mut list = Vec::new();
        for r in &facts.references {
            if r.kind != "mutates" {
                continue;
            }
            let Some(name) = receivers
                .get(r.source.as_str())
                .into_iter()
                .chain(ambient_receivers)
                .find_map(|receiver| strip_receiver(&r.expression, receiver))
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
        add_field(facts, &owner_meta, &name, (line, line), None, false, None);
    }
}

/// Records a write at `node`, whose column bounds the bindings the write can see.
fn mutates(facts: &mut Facts, owner: &str, path: &str, line: usize, node: Syntax<'_>) {
    let before = facts.references.len();
    reference(facts, owner, path, "mutates", line);
    if facts.references.len() > before {
        if let Some(r) = facts.references.last_mut() {
            r.set_column(node.start_position().column);
        }
    }
}
