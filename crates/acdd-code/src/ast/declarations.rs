use super::relations::{reference, RelationSpan};
use super::syntax::{field, text};
use crate::languages::types::{CompiledSyntaxGrammar, KindFlag};
use crate::models::{details::NodeDetailKey, Facts};
use crate::semantic::types::primitives::{TypeAnnotation, TypeExpr};
use serde_json::json;
use tree_sitter::Node as Syntax;

fn declaration_signature(
    node: Syntax<'_>,
    source: &str,
    syntax: Option<&CompiledSyntaxGrammar>,
) -> String {
    let mut c = node.walk();
    let body_node = node.child_by_field_name("body").or_else(|| {
        syntax.and_then(|syntax| {
            node.named_children(&mut c)
                .find(|ch| syntax.has_flag(ch.kind_id(), KindFlag::SignatureBody))
        })
    });
    let end = body_node.map_or(node.end_byte(), |b| b.start_byte());
    source[node.start_byte()..end]
        .trim()
        .trim_end_matches(';')
        .trim()
        .chars()
        .take(512)
        .collect()
}

fn declaration_signature_is_informative(
    node: Syntax<'_>,
    syntax: Option<&CompiledSyntaxGrammar>,
) -> bool {
    let parameters = node
        .child_by_field_name("parameters")
        .or_else(|| node.child_by_field_name("formal_parameters"));
    let has_parameters = parameters.is_none_or(|parameters| parameters.named_child_count() > 0);
    if has_parameters
        || ["return_type", "type", "type_parameters", "type_arguments"]
            .into_iter()
            .any(|field| node.child_by_field_name(field).is_some())
    {
        return true;
    }
    let Some(body) = node.child_by_field_name("body") else {
        return true;
    };
    let Some(syntax) = syntax else {
        return true;
    };
    if !syntax.has_flag(body.kind_id(), KindFlag::SignatureBody) {
        return true;
    }
    let mut cursor = body.walk();
    let informative = body.named_children(&mut cursor).any(|child| {
        !syntax
            .classify(child.kind_id())
            .is_some_and(|k| k.is_comment() || k.has_flag(KindFlag::IgnoredStmt))
    });
    informative
}

pub(super) fn declaration_signature_if_informative(
    node: Syntax<'_>,
    source: &str,
    syntax: Option<&CompiledSyntaxGrammar>,
) -> Option<String> {
    declaration_signature_is_informative(node, syntax)
        .then(|| declaration_signature(node, source, syntax))
}

/// Projects a language profile's `SymbolMetadata` onto declaration node details.
pub(super) fn symbol_metadata_details(
    metadata: &crate::languages::SymbolMetadata,
    (kind, syntax): (&str, &crate::languages::types::TypeSyntax),
    details: &mut serde_json::Map<String, serde_json::Value>,
) {
    let text =
        |value: &Option<String>| value.as_deref().filter(|v| !v.is_empty()).map(|v| json!(v));
    let flag = |on: bool| on.then(|| json!(true));
    let entries = [
        ("receiver_name", text(&metadata.receiver_name)),
        (
            NodeDetailKey::PARAMS,
            (!metadata.params.is_empty()).then(|| json!(metadata.params)),
        ),
        (
            NodeDetailKey::PARAM_BINDINGS,
            (!metadata.param_bindings.is_empty()).then(|| json!(metadata.param_bindings)),
        ),
        ("default_export", flag(metadata.default_export)),
        (
            NodeDetailKey::RETURN_TYPE,
            metadata
                .return_type
                .as_ref()
                .map(|ty| ty.declared_text())
                .filter(|declared| !declared.is_empty())
                .or_else(|| metadata.return_annotation.clone())
                .map(|text| {
                    json!(TypeAnnotation {
                        text,
                        expr: metadata
                            .return_annotation
                            .as_deref()
                            .map_or(TypeExpr::Unknown, |annotation| syntax.type_ref(annotation)),
                    })
                }),
        ),
        (
            "decorators",
            (!metadata.decorators.is_empty()).then(|| json!(metadata.decorators)),
        ),
        ("bases", text(&metadata.bases)),
        ("receiver", text(&metadata.receiver)),
        ("async", flag(metadata.is_async)),
        ("is_public", metadata.is_public.map(|v| json!(v))),
        (
            NodeDetailKey::RESTRICTED_VISIBILITY,
            text(&metadata.restricted_visibility),
        ),
        (
            "receiver_type",
            metadata
                .receiver_type
                .as_deref()
                .map(|v| json!(syntax.annotation(v))),
        ),
        (
            "is_method",
            flag(metadata.is_method == Some(true) && kind != "method"),
        ),
        ("is_static", flag(metadata.is_static == Some(true))),
        ("is_overload", flag(metadata.is_overload)),
        ("is_stub", flag(metadata.is_stub)),
        ("is_conditional", flag(metadata.is_conditional)),
        (NodeDetailKey::IS_OPTIONAL, flag(metadata.is_optional)),
        (
            NodeDetailKey::HAS_UNMODELED_SIGNATURES,
            flag(metadata.has_unmodeled_signatures),
        ),
    ];
    details.extend(
        entries
            .into_iter()
            .filter_map(|(k, v)| Some((k.to_owned(), v?))),
    );
}

/// Extracts doc comments preceding the syntax node.
pub(crate) fn doc_comment(
    node: Syntax<'_>,
    source: &str,
    syntax: Option<&CompiledSyntaxGrammar>,
) -> String {
    let mut anchor = node;
    if let Some(syntax) = syntax {
        while let Some(parent) = anchor.parent() {
            if syntax.has_flag(parent.kind_id(), KindFlag::DocWrapper) {
                anchor = parent;
            } else {
                break;
            }
        }
    }
    let mut comments = Vec::new();
    let mut previous = anchor.prev_named_sibling();
    while let Some(n) = previous {
        let is_comment =
            syntax.is_some_and(|s| s.classify(n.kind_id()).is_some_and(|k| k.is_comment()));
        if !is_comment {
            break;
        }
        comments.push(text(n, source));
        previous = n.prev_named_sibling();
    }
    comments.reverse();
    comments.join("\n")
}

/// Extracts symbol name from a syntax node.
pub(crate) fn symbol_name<'a>(
    node: Syntax<'_>,
    source: &'a str,
    name_parents: &[&str],
) -> Option<&'a str> {
    let inferred = node.parent().and_then(|p| {
        if name_parents.contains(&p.kind()) {
            field(p, source, "name")
                .or_else(|| field(p, source, "left"))
                .or_else(|| field(p, source, "key"))
        } else {
            None
        }
    });
    field(node, source, "name")
        .or_else(|| field(node, source, "type"))
        .or(inferred)
}

pub(crate) fn decorator_references(
    span: RelationSpan<'_, '_>,
    syntax: &CompiledSyntaxGrammar,
    facts: &mut Facts,
) {
    let (node, source, id, offset) = (span.node, span.source, span.owner, span.offset);
    for decorator in decorators(node, syntax) {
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

pub(crate) fn decorators<'a>(node: Syntax<'a>, syntax: &CompiledSyntaxGrammar) -> Vec<Syntax<'a>> {
    let container = node
        .parent()
        .filter(|p| syntax.has_flag(p.kind_id(), KindFlag::DecoratorContainer))
        .unwrap_or(node);
    let is_decorator = |n: &Syntax<'_>| syntax.has_flag(n.kind_id(), KindFlag::Decorator);
    let mut c = container.walk();
    let mut result: Vec<_> = container
        .named_children(&mut c)
        .filter(is_decorator)
        .collect();
    if container != node {
        let mut c = node.walk();
        result.extend(node.named_children(&mut c).filter(is_decorator));
    }
    let mut c = node.walk();
    for wrapper in node
        .named_children(&mut c)
        .filter(|n| syntax.has_flag(n.kind_id(), KindFlag::DecoratorContainer))
    {
        wrapped_decorators(wrapper, syntax, &mut result);
    }
    if syntax.has_flag(node.kind_id(), KindFlag::DecoratorSiblingOwner) {
        let mut previous = node.prev_named_sibling();
        while let Some(decorator) = previous.filter(is_decorator) {
            result.push(decorator);
            previous = decorator.prev_named_sibling();
        }
    }
    result
}

/// Decorators inside a wrapper child of the declaration (modifier or attribute lists), nested wrappers included.
fn wrapped_decorators<'a>(
    wrapper: Syntax<'a>,
    syntax: &CompiledSyntaxGrammar,
    out: &mut Vec<Syntax<'a>>,
) {
    let mut c = wrapper.walk();
    for child in wrapper.named_children(&mut c) {
        if syntax.has_flag(child.kind_id(), KindFlag::Decorator) {
            out.push(child);
        } else if syntax.has_flag(child.kind_id(), KindFlag::DecoratorContainer) {
            wrapped_decorators(child, syntax, out);
        }
    }
}

/// Metadata extended with the signature facts a profile's grammar data declares for the symbol.
pub(crate) fn with_signature(
    metadata: crate::languages::SymbolMetadata,
    facts: crate::languages::types::SignatureFacts,
    (node, source, syntax): (Syntax<'_>, &str, &CompiledSyntaxGrammar),
) -> crate::languages::SymbolMetadata {
    crate::languages::SymbolMetadata {
        params: facts.params,
        param_types: facts.param_types,
        decorators: decorators(node, syntax)
            .into_iter()
            .map(|decorator| text(decorator, source).trim().to_owned())
            .collect(),
        is_public: facts.is_public.or(metadata.is_public),
        return_type: facts
            .returned
            .as_ref()
            .map_or(metadata.return_type, |name| {
                Some(TypeExpr::Named { name: name.clone() })
            }),
        return_annotation: facts.returned.or(metadata.return_annotation),
        ..metadata
    }
}
