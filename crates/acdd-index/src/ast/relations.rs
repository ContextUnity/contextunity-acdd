use super::fingerprints::is_identifier_char;
use super::places::ELEMENT_SEGMENT;
use super::syntax::{text, Syntax};
use crate::languages::types::{CompiledSyntaxGrammar, KindFlag};
use crate::models::{Facts, ReceiverHint, Reference};

#[derive(Clone, Copy)]
pub(crate) struct RelationSpan<'a, 'tree> {
    pub node: Syntax<'tree>,
    pub source: &'a str,
    pub owner: &'a str,
    pub owner_receiver: Option<&'a str>,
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
            owner_receiver: ctx.owner_receiver,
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
    facts.push_reference(Reference {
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
        in_loop: false,
    });
}

/// Records a name or member path handed to a call: a value its consumer may invoke. Resolution
/// reports it only when it reaches a callable.
pub(crate) fn callable_argument(
    facts: &mut Facts,
    owner: &str,
    value: Syntax<'_>,
    source: &str,
    line_offset: usize,
) {
    let name = text(value, source);
    if name.is_empty() || !name.chars().all(|c| c == '.' || is_identifier_char(c)) {
        return;
    }
    facts.push_reference(Reference {
        source: owner.into(),
        expression: name.into(),
        kind: "calls".into(),
        line: value.start_position().row + line_offset + 1,
        column: value.start_position().column,
        alias: None,
        module: None,
        dynamic: false,
        receiver_hint: Some(ReceiverHint::CallableArg),
        in_loop: false,
    });
}

pub(crate) fn type_name<'a>(node: Syntax<'_>, source: &'a str, type_wrappers: &[&str]) -> &'a str {
    if type_wrappers.contains(&node.kind()) {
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
    syntax: &CompiledSyntaxGrammar,
    reserved_words: &[&str],
) {
    type_references_impl(
        facts,
        owner,
        type_node,
        source,
        (line_offset, None),
        syntax,
        reserved_words,
    );
}

pub(crate) fn type_references_with_value_queries(
    facts: &mut Facts,
    owner: &str,
    type_node: Syntax<'_>,
    source: &str,
    (line, line_offset): (usize, usize),
    syntax: &CompiledSyntaxGrammar,
    reserved_words: &[&str],
) {
    type_references_impl(
        facts,
        owner,
        type_node,
        source,
        (line_offset, Some(line)),
        syntax,
        reserved_words,
    );
}

fn push_type_reference(
    facts: &mut Facts,
    owner: &str,
    name: &str,
    line: usize,
    column: Option<usize>,
) {
    reference(facts, owner, name, "references", line);
    if let Some(column) = column {
        facts
            .references
            .last_mut()
            .expect("reference was pushed")
            .set_column(column);
    }
}

fn type_references_impl(
    facts: &mut Facts,
    owner: &str,
    type_node: Syntax<'_>,
    source: &str,
    (line_offset, legacy_line): (usize, Option<usize>),
    syntax: &CompiledSyntaxGrammar,
    reserved_words: &[&str],
) {
    let mut stack = vec![(type_node, false)];
    while let Some((n, value_query)) = stack.pop() {
        let position = n.start_position();
        let exact_position = legacy_line.is_none() || value_query;
        let line = legacy_line
            .filter(|_| !value_query)
            .unwrap_or(position.row + line_offset + 1);
        let column = exact_position.then_some(position.column);
        let entry = syntax.classify(n.kind_id());
        if entry.is_some_and(|k| k.has_flag(KindFlag::QualifiedTypeRef)) {
            push_type_reference(facts, owner, text(n, source), line, column);
        } else if entry.is_some_and(|k| k.has_flag(KindFlag::SimpleTypeRef)) {
            let name = text(n, source);
            if !name.starts_with('\'')
                && name != "_"
                && !reserved_words.contains(&name)
                && !is_declaring_type_parameter(n, source, name, syntax)
            {
                push_type_reference(facts, owner, name, line, column);
            }
        } else if syntax.call_syntax(n.kind()).is_none() {
            // A call inside a type slot is value metadata; call extraction records it.
            let direct_query = entry.is_some_and(|k| k.has_flag(KindFlag::TypeQuery))
                && !n.has_error()
                && n.named_child_count() == 1;
            let mut cursor = n.walk();
            for child in n.named_children(&mut cursor) {
                let is_simple = syntax.has_flag(child.kind_id(), KindFlag::SimpleTypeRef);
                stack.push((child, direct_query && is_simple));
            }
        }
    }
}

fn ancestor_declares_type_param(
    ancestor: Syntax<'_>,
    source: &str,
    name: &str,
    syntax: &CompiledSyntaxGrammar,
) -> bool {
    if let Some(params) = ancestor.child_by_field_name("type_parameters") {
        let mut cursor = params.walk();
        let matched = params
            .named_children(&mut cursor)
            .filter(|param| syntax.has_flag(param.kind_id(), KindFlag::TypeParameter))
            .any(|param| {
                param
                    .child_by_field_name("name")
                    .map(|n| text(n, source))
                    .or_else(|| text(param, source).split_whitespace().next())
                    == Some(name)
            });
        if matched {
            return true;
        }
    }
    syntax.has_flag(ancestor.kind_id(), KindFlag::InferType)
        && ancestor
            .child_by_field_name("type_parameter")
            .or_else(|| ancestor.named_child(0))
            .is_some_and(|param| text(param, source) == name)
}

fn is_declaring_type_parameter(
    node: Syntax<'_>,
    source: &str,
    name: &str,
    syntax: &CompiledSyntaxGrammar,
) -> bool {
    let mut current = node.parent();
    while let Some(ancestor) = current {
        if ancestor_declares_type_param(ancestor, source, name, syntax) {
            return true;
        }
        current = ancestor.parent();
    }
    false
}

/// The member path after a declaration's receiver (`self.a.b` -> `a.b`), when `expression` starts at it.
pub(crate) fn strip_receiver<'e>(expression: &'e str, receiver: &str) -> Option<&'e str> {
    let rest = expression.strip_prefix(receiver)?;
    rest.strip_prefix("?.").or_else(|| rest.strip_prefix('.'))
}

/// Records `receiver.member` reads. The receiver is the owner declaration's persisted `receiver_name`, or one
/// of the profile's `ambient_receivers` for languages whose scopes have a receiver without declaring one.
pub(crate) fn member_access(
    span: RelationSpan<'_, '_>,
    facts: &mut Facts,
    syntax: &CompiledSyntaxGrammar,
    member_kinds: &[&str],
    ambient_receivers: &[&str],
) {
    let node = span.node;
    if !member_kinds.contains(&node.kind()) {
        return;
    }
    let expr = text(node, span.source);
    if !span
        .owner_receiver
        .into_iter()
        .chain(ambient_receivers.iter().copied())
        .any(|receiver| strip_receiver(expr, receiver).is_some())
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
        if syntax.has_flag(parent.kind_id(), KindFlag::AssignmentParent)
            && (parent.child_by_field_name("left") == Some(node)
                || parent.child_by_field_name("argument") == Some(node))
        {
            return;
        }
        if syntax.call_syntax(parent.kind()).is_some()
            && parent.child_by_field_name("function") == Some(node)
        {
            return;
        }
    }
    if let Some(field) = node.child_by_field_name("field") {
        if syntax.has_flag(field.kind_id(), KindFlag::NumberSkeleton) {
            return;
        }
    }
    let line = node.start_position().row + span.offset + 1;
    reference(facts, span.owner, expr, "references", line);
}
