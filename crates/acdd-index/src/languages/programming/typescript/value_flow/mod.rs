pub(super) mod setup_summaries;
use super::types::kind;
use crate::ast::syntax::{text, Syntax};
use crate::languages::support::value_flow_core::{ScopeFrameFlags, ValueFlowCollectorCore};
use crate::semantic::{ObjectMember, TypeExpr, ValueExpr, ValueFlowFacts};
use std::collections::HashSet;

pub(super) mod module_exports;
pub(crate) mod type_annotations;
use type_annotations::{extract_ts_callable_signature, jsdoc, named_type};

/// Builds the same bounded call-result receiver identity for calls and property reads.
pub(super) fn computed_member_hint(
    node: Syntax<'_>,
    source: &str,
    offset: usize,
    property_read: bool,
) -> Option<crate::models::ReceiverHint> {
    let mut receiver = node;
    let mut members = [""; crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH];
    let mut count = 0;
    for _ in 0..crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH {
        if receiver.kind() == "parenthesized_expression" {
            receiver = receiver.named_child(0)?;
            continue;
        }
        if receiver.kind() != "member_expression" {
            break;
        }
        if property_read && receiver.child_by_field_name("optional_chain").is_some() {
            return None;
        }
        let member = receiver
            .child_by_field_name("property")
            .filter(|member| member.kind() == "property_identifier")?;
        members[count] = text(member, source);
        count += 1;
        receiver = receiver.child_by_field_name("object")?;
    }
    if count == 0
        || !matches!(
            receiver.kind(),
            "call_expression" | "new_expression" | "string"
        )
    {
        return None;
    }
    let mut member = String::with_capacity(
        members[..count]
            .iter()
            .map(|member| member.len())
            .sum::<usize>()
            + count
            - 1,
    );
    for part in members[..count].iter().rev() {
        if !member.is_empty() {
            member.push('.');
        }
        member.push_str(part);
    }
    match receiver.kind() {
        "call_expression" => {
            let value = call_value(receiver, source, offset);
            matches!(value, ValueExpr::Call { .. })
                .then_some(crate::models::ReceiverHint::TypedCallResult { value, member })
        }
        "new_expression" => receiver.child_by_field_name("constructor").map(|callee| {
            crate::models::ReceiverHint::ConstructorResult {
                callee: text(callee, source).to_owned(),
                member,
            }
        }),
        "string" => Some(crate::models::ReceiverHint::StringLiteral { member }),
        _ => None,
    }
}

fn object_member_entry<'a, 't>(
    item: Syntax<'t>,
    source: &'a str,
    definitions: Option<&hashbrown::HashMap<&str, Syntax<'t>>>,
) -> Option<(&'a str, Syntax<'t>)> {
    match item.kind() {
        "method_definition" => {
            let trimmed = text(item, source).trim_start();
            if trimmed.starts_with("get ") || trimmed.starts_with("set ") {
                return None;
            }
            let name = item
                .child_by_field_name("name")
                .filter(|name| matches!(name.kind(), "property_identifier" | "identifier"))?;
            Some((text(name, source), item))
        }
        "pair" => {
            let name = item
                .child_by_field_name("key")
                .filter(|name| matches!(name.kind(), "property_identifier" | "identifier"))?;
            let declaration = item.child_by_field_name("value")?;
            let target = if matches!(declaration.kind(), "arrow_function" | "function_expression") {
                declaration
            } else {
                item
            };
            Some((text(name, source), target))
        }
        "shorthand_property_identifier" => {
            let name = text(item, source);
            let declaration = definitions?.get(name)?;
            Some((name, *declaration))
        }
        _ => None,
    }
}

pub(super) fn object_value(
    node: Syntax<'_>,
    source: &str,
    definitions: Option<&hashbrown::HashMap<&str, Syntax<'_>>>,
) -> ValueExpr {
    if node.named_child_count() > 128 {
        return ValueExpr::Unknown;
    }
    let mut members = Vec::new();
    let mut names = hashbrown::HashSet::new();
    for item in node.named_children(&mut node.walk()) {
        let Some((name, declaration)) = object_member_entry(item, source, definitions) else {
            return ValueExpr::Unknown;
        };
        if !names.insert(name) {
            return ValueExpr::Unknown;
        }
        members.push(ObjectMember {
            name: name.to_owned(),
            position: crate::languages::types::source_start(declaration),
            target: Default::default(),
        });
    }
    if members.is_empty() {
        ValueExpr::Unknown
    } else {
        ValueExpr::Object {
            members,
            builtin_guard: false,
        }
    }
}

fn value(node: Syntax<'_>, source: &str) -> ValueExpr {
    match node.kind() {
        "await_expression" => node
            .named_child(0)
            .map(|expression| {
                if expression
                    .child_by_field_name("function")
                    .is_some_and(|callee| {
                        callee.kind() == "identifier" && text(callee, source) == "fetch"
                    })
                {
                    ValueExpr::Call {
                        callee: "await fetch".to_owned(),
                        site: None,
                    }
                } else {
                    ValueExpr::Await {
                        value: Box::new(value(expression, source)),
                    }
                }
            })
            .unwrap_or(ValueExpr::Unknown),
        "identifier" => ValueExpr::Alias {
            name: text(node, source).to_owned(),
        },
        "array" => ValueExpr::Construct {
            callee: "[]".to_owned(),
        },
        "new_expression" => node
            .child_by_field_name("constructor")
            .map(|callee| ValueExpr::Construct {
                callee: text(callee, source).to_owned(),
            })
            .unwrap_or(ValueExpr::Unknown),
        "call_expression" => {
            let Some(callee) = node.child_by_field_name("function") else {
                return ValueExpr::Unknown;
            };
            if text(callee, source) == "Object.freeze" {
                let Some(arguments) = node.child_by_field_name("arguments") else {
                    return ValueExpr::Unknown;
                };
                let mut cursor = arguments.walk();
                let mut values = arguments.named_children(&mut cursor);
                return match (values.next(), values.next()) {
                    (Some(object), None) if object.kind() == "object" => {
                        match value(object, source) {
                            ValueExpr::Object { members, .. } => ValueExpr::Object {
                                members,
                                builtin_guard: true,
                            },
                            _ => ValueExpr::Unknown,
                        }
                    }
                    _ => ValueExpr::Unknown,
                };
            }
            call_value(node, source, 0)
        }
        "member_expression" => member_value(node, source, 0),
        "object" => object_value(node, source, None),
        _ => ValueExpr::Unknown,
    }
}

fn member_value(node: Syntax<'_>, source: &str, depth: usize) -> ValueExpr {
    if depth >= crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH {
        return ValueExpr::Unknown;
    }
    let (Some(receiver), Some(member)) = (
        node.child_by_field_name("object"),
        node.child_by_field_name("property")
            .filter(|member| member.kind() == "property_identifier"),
    ) else {
        return ValueExpr::Unknown;
    };
    let member = text(member, source);
    if receiver.kind() == "identifier" {
        return ValueExpr::Field {
            receiver: text(receiver, source).to_owned(),
            member: member.to_owned(),
        };
    }
    if node.child_by_field_name("optional_chain").is_some() {
        return ValueExpr::Unknown;
    }
    let value = match receiver.kind() {
        "call_expression" => call_value_at(receiver, source, 0, depth + 1),
        "member_expression" => member_value(receiver, source, depth + 1),
        _ => return ValueExpr::Unknown,
    };
    if matches!(value, ValueExpr::Unknown) {
        ValueExpr::Unknown
    } else {
        ValueExpr::Project {
            value: Box::new(value),
            member: member.to_owned(),
        }
    }
}

/// Canonical bounded call evidence shared by assigned values and direct receivers.
pub(super) fn call_value(node: Syntax<'_>, source: &str, offset: usize) -> ValueExpr {
    call_value_at(node, source, offset, 0)
}

fn chained_call_receiver<'a>(
    function: Syntax<'_>,
    source: &'a str,
    offset: usize,
    depth: usize,
) -> Option<(&'a str, Box<ValueExpr>)> {
    if function.kind() != "member_expression" {
        return None;
    }
    let object = function
        .child_by_field_name("object")
        .filter(|object| object.kind() == "call_expression")?;
    let nested = call_value_at(object, source, offset, depth + 1);
    if !matches!(nested, ValueExpr::Call { .. }) {
        return None;
    }
    let member = function
        .child_by_field_name("property")
        .filter(|member| member.kind() == "property_identifier")?;
    Some((text(member, source), Box::new(nested)))
}

fn static_string_literal<'a>(argument: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    let raw = text(argument, source);
    let quote = raw.as_bytes().first().copied()?;
    let inner =
        (raw.len() >= 2 && matches!(quote, b'\'' | b'"') && raw.as_bytes().last() == Some(&quote))
            .then(|| &raw[1..raw.len() - 1])?;
    (inner.len() <= 256 && !inner.contains('\\') && !inner.chars().any(char::is_control))
        .then_some(inner)
}

fn collect_static_call_arguments(
    values: Syntax<'_>,
    source: &str,
    has_receiver: bool,
) -> Option<(Vec<crate::semantic::StaticArgument>, bool)> {
    use crate::semantic::StaticArgument;
    let mut arguments = Vec::new();
    let mut useful = has_receiver;
    let mut slots = 0;
    let mut bytes = 0;
    for argument in values.named_children(&mut values.walk()) {
        if argument.kind() == "comment" {
            continue;
        }
        if slots == 4 || argument.kind() == "spread_element" {
            return None;
        }
        if argument.kind() == "string" {
            let literal = static_string_literal(argument, source)?;
            bytes += literal.len();
            useful = true;
            arguments.resize(slots, StaticArgument::Unknown);
            arguments.push(StaticArgument::String {
                value: literal.to_owned(),
            });
        } else if useful {
            arguments.push(StaticArgument::Unknown);
        }
        slots += 1;
    }
    (bytes <= 1024).then_some((arguments, useful))
}

fn call_value_at(node: Syntax<'_>, source: &str, offset: usize, depth: usize) -> ValueExpr {
    use crate::semantic::CallSiteEvidence;
    if depth >= crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH
        || node.kind() != "call_expression"
    {
        return ValueExpr::Unknown;
    }
    let Some(function) = node.child_by_field_name("function") else {
        return ValueExpr::Unknown;
    };
    if function.child_by_field_name("optional_chain").is_some()
        || node.child_by_field_name("optional_chain").is_some()
    {
        return ValueExpr::Call {
            callee: text(function, source).to_owned(),
            site: None,
        };
    }
    let (callee, receiver) = match chained_call_receiver(function, source, offset, depth) {
        Some((member, nested)) => (member, Some(nested)),
        None => (text(function, source), None),
    };
    let collected = match node.child_by_field_name("arguments") {
        Some(values) => collect_static_call_arguments(values, source, receiver.is_some()),
        None => Some((Vec::new(), receiver.is_some())),
    };
    let site = collected.and_then(|(arguments, useful)| {
        useful.then(|| {
            let mut at = crate::languages::types::source_start(node);
            at.line += offset;
            CallSiteEvidence {
                position: at,
                receiver,
                arguments,
            }
        })
    });
    let callee = if site.is_some() {
        callee
    } else {
        text(function, source)
    };
    ValueExpr::Call {
        callee: callee.to_owned(),
        site,
    }
}

fn is_simple_assignment(node: Syntax<'_>, source: &str) -> bool {
    if node.kind() != "assignment_expression" {
        return false;
    }
    if let Some(operator) = node.child_by_field_name("operator") {
        return text(operator, source).trim() == "=";
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_named() {
            let t = text(child, source).trim();
            if t == "=" {
                return true;
            } else if t.ends_with('=') {
                return false;
            }
        }
    }
    true
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of the visited callable"
)]
pub(crate) struct TypeScriptValueFlowCollector<'source, 'tree> {
    root: Syntax<'tree>,
    source: &'source str,
    core: ValueFlowCollectorCore,
    object_aliases: std::collections::BTreeSet<&'source str>,
    returned: ReturnSummary<'tree>,
    asynchronous: bool,
    generator: bool,
    definitions: hashbrown::HashMap<&'source str, Syntax<'tree>>,
    declared: hashbrown::HashSet<&'source str>,
    writes: hashbrown::HashSet<&'source str>,
    duplicate_definition: bool,
    terminal: bool,
}

impl<'source, 'tree> TypeScriptValueFlowCollector<'source, 'tree> {
    fn empty(root: Syntax<'tree>, source: &'source str, result: ValueFlowFacts) -> Self {
        let mut core = ValueFlowCollectorCore::default();
        *core.facts_mut() = result;
        Self {
            root,
            source,
            core,
            object_aliases: Default::default(),
            returned: ReturnSummary::new(root),
            asynchronous: false,
            generator: false,
            definitions: Default::default(),
            declared: Default::default(),
            writes: Default::default(),
            duplicate_definition: false,
            terminal: false,
        }
    }
    pub(crate) fn new(root: Syntax<'tree>, source: &'source str) -> Self {
        if root.kind() == "object" {
            let result = ValueFlowFacts {
                framework: Some(Box::new(crate::semantic::FrameworkScopeFacts {
                    return_value: Some(object_value(root, source, None)),
                    return_position: Some(crate::languages::types::source_start(root)),
                    ..Default::default()
                })),
                ..Default::default()
            };
            return Self {
                terminal: true,
                ..Self::empty(root, source, result)
            };
        }
        let documented_return = || jsdoc(root, source).1;
        if root.kind() == "pair" {
            if let Some(field_value) = root
                .child_by_field_name("value")
                .filter(|value| value.kind() == "array")
            {
                let result = ValueFlowFacts {
                    framework: Some(Box::new(crate::semantic::FrameworkScopeFacts {
                        return_value: Some(value(field_value, source)),
                        return_position: Some(crate::languages::types::source_end(field_value)),
                        ..Default::default()
                    })),
                    ..Default::default()
                };
                return Self {
                    terminal: true,
                    ..Self::empty(root, source, result)
                };
            }
        }
        let mut cursor = root.walk();
        let generator = root.kind().contains("generator_function")
            || root.children(&mut cursor).any(|child| child.kind() == "*");
        let mut cursor = root.walk();
        let asynchronous = root
            .children(&mut cursor)
            .any(|child| child.kind() == "async");
        let annotation = root
            .child_by_field_name("return_type")
            .map(|ty| named_type(ty, source))
            .or_else(documented_return);
        let promise_payload = match &annotation {
            Some(TypeExpr::Applied { base, args }) if base == "Promise" && args.len() == 1 => {
                Some(args[0].clone())
            }
            _ => None,
        };
        let wrapped_return = generator || asynchronous || promise_payload.is_some();
        let sig = extract_ts_callable_signature(root, source, annotation.clone());
        let mut result = ValueFlowFacts {
            return_type: if wrapped_return {
                Some(TypeExpr::Unknown)
            } else {
                annotation.clone()
            },
            ..Default::default()
        };
        if let Some(sig) = sig {
            result.callable_signature = Some(sig);
        }
        let async_return_type = if generator {
            None
        } else if asynchronous {
            promise_payload.or(annotation)
        } else {
            promise_payload
        };
        if let Some(async_return_type) = async_return_type {
            result.async_return_type = Some(async_return_type);
        }
        let mut collector = Self {
            asynchronous,
            generator,
            ..Self::empty(root, source, result)
        };
        record_ts_callback_params(root, source, &mut collector.core);
        collector
    }

    fn record_write(&mut self, node: Syntax<'tree>) {
        let written = match node.kind() {
            "assignment_expression" | "augmented_assignment_expression" => {
                node.child_by_field_name("left")
            }
            "update_expression" => node.child_by_field_name("argument"),
            _ => None,
        };
        if let Some(name) = written {
            match name.kind() {
                "identifier" => {
                    self.writes.insert(text(name, self.source));
                }
                "member_expression" | "subscript_expression" => {}
                // Unsupported binding targets can rewrite a captured callable.
                // This guard affects configured summaries only, including while
                // the outer collector is suspended for a nested closure.
                _ => self.returned.setup_invalid = true,
            }
        }
        if node.kind() == "unary_expression"
            && node
                .child_by_field_name("operator")
                .is_some_and(|operator| text(operator, self.source) == "delete")
        {
            self.returned.setup_invalid = true;
        }
    }

    pub(crate) fn enter_suspended(&mut self, node: Syntax<'tree>) {
        if !self.terminal {
            self.record_write(node);
        }
    }

    fn record_direct_body_definition(&mut self, node: Syntax<'tree>, body: Option<Syntax<'tree>>) {
        let source = self.source;
        if node.kind() == "function_declaration" && node.parent() == body {
            if let Some(name) = node.child_by_field_name("name") {
                let name = text(name, source);
                self.duplicate_definition |= !self.declared.insert(name);
                self.definitions.insert(name, node);
            }
        }
        if node.kind() == "variable_declarator" && node.parent().and_then(|n| n.parent()) == body {
            if let Some(name) = node
                .child_by_field_name("name")
                .filter(|n| n.kind() == "identifier")
            {
                let name = text(name, source);
                self.duplicate_definition |= !self.declared.insert(name);
                if node
                    .parent()
                    .is_some_and(|n| text(n, source).trim_start().starts_with("const "))
                {
                    if let Some(value) = node
                        .child_by_field_name("value")
                        .filter(|n| matches!(n.kind(), "arrow_function" | "function_expression"))
                    {
                        self.definitions.insert(name, value);
                    }
                }
            }
        }
    }

    fn record_identifier_declarator(
        &mut self,
        node: Syntax<'tree>,
        name: Syntax<'tree>,
        immutable: bool,
        binding_conditional: bool,
        scope_end: Option<crate::semantic::SourcePosition>,
    ) {
        let source = self.source;
        let expression = node
            .child_by_field_name("value")
            .map(|initializer| {
                node.child_by_field_name("type")
                    .map(|ty| named_type(ty, source))
                    .or_else(|| jsdoc(node, source).2)
                    .map(|type_expr| ValueExpr::Annotated { type_expr })
                    .unwrap_or_else(|| value(initializer, source))
            })
            .unwrap_or(ValueExpr::Unknown);
        let local = text(name, source);
        self.object_aliases.remove(local);
        if matches!(
            &expression,
            ValueExpr::Object { .. } | ValueExpr::Alias { .. }
        ) {
            self.object_aliases.insert(local);
        }
        self.core.push_binding(
            local.to_owned(),
            crate::languages::types::source_start(node),
            scope_value(ValueExpr::Unknown, scope_end),
            binding_conditional,
        );
        if matches!(&expression, ValueExpr::Unknown) {
            return;
        }
        if immutable && !binding_conditional {
            self.core
                .facts_mut()
                .immutable_initializers
                .push(crate::languages::types::source_end(node));
        }
        self.core.push_binding(
            local.to_owned(),
            crate::languages::types::source_end(node),
            scope_value(expression, scope_end),
            binding_conditional,
        );
    }

    fn record_destructuring_declarator(
        &mut self,
        node: Syntax<'tree>,
        pattern: Syntax<'tree>,
        initializer: Syntax<'tree>,
        immutable: bool,
        binding_conditional: bool,
        scope_end: Option<crate::semantic::SourcePosition>,
    ) {
        if !matches!(pattern.kind(), "object_pattern" | "array_pattern")
            || pattern.named_child_count() > 32
        {
            return;
        }
        let source_value = value(initializer, self.source);
        let mut bindings = Vec::new();
        ValueFlowCollectorCore::collect_destructuring_bindings(
            pattern,
            source_value,
            self.source,
            &mut bindings,
        );
        let projected = self.core.push_destructured_bindings(
            bindings,
            crate::languages::types::source_end(node),
            Some(crate::languages::types::source_start(node)),
            binding_conditional,
            |expr| scope_value(expr, scope_end),
        );
        if immutable && !binding_conditional && projected {
            self.core
                .facts_mut()
                .immutable_initializers
                .push(crate::languages::types::source_end(node));
        }
    }

    fn record_variable_declarator_flow(
        &mut self,
        node: Syntax<'tree>,
        branch_conditional: bool,
        try_conditional: bool,
    ) {
        let source = self.source;
        let parent = node.parent();
        let lexical = parent.is_some_and(|p| p.kind() == "lexical_declaration");
        let immutable = lexical
            && parent.is_some_and(|p| {
                p.child_by_field_name("kind")
                    .is_some_and(|keyword| text(keyword, source) == "const")
            });
        let binding_conditional = branch_conditional || (try_conditional && !lexical);
        let scope_end = (try_conditional && lexical && !branch_conditional)
            .then(|| {
                std::iter::successors(node.parent(), |ancestor| ancestor.parent())
                    .find(|ancestor| ancestor.kind() == "statement_block")
                    .map(crate::languages::types::source_end)
            })
            .flatten();
        let Some(name) = node.child_by_field_name("name") else {
            return;
        };
        if name.kind() == "identifier" {
            self.record_identifier_declarator(
                node,
                name,
                immutable,
                binding_conditional,
                scope_end,
            );
        } else if let Some(initializer) = node.child_by_field_name("value") {
            self.record_destructuring_declarator(
                node,
                name,
                initializer,
                immutable,
                binding_conditional,
                scope_end,
            );
        }
    }

    fn record_field_or_assignment_flow(&mut self, node: Syntax<'tree>, conditional: bool) {
        let source = self.source;
        if matches!(
            node.kind(),
            "public_field_definition" | "field_definition" | "property_signature"
        ) {
            if let Some(name) = node.child_by_field_name("name") {
                let value = node
                    .child_by_field_name("type")
                    .map(|ty| named_type(ty, source))
                    .or_else(|| jsdoc(node, source).2)
                    .map(|type_expr| ValueExpr::Annotated { type_expr })
                    .or_else(|| {
                        node.child_by_field_name("value")
                            .map(|initializer| value(initializer, source))
                    })
                    .unwrap_or(ValueExpr::Unknown);
                self.core.push_field(
                    text(name, source).to_owned(),
                    crate::languages::types::source_start(node),
                    value,
                    conditional,
                );
            }
            return;
        }
        if !matches!(
            node.kind(),
            "assignment_expression" | "augmented_assignment_expression" | "update_expression"
        ) {
            return;
        }
        let left = node
            .child_by_field_name("left")
            .or_else(|| node.child_by_field_name("argument"));
        if let Some(name) = left.filter(|left| left.kind() == "identifier") {
            let assigned = if is_simple_assignment(node, source) {
                node.child_by_field_name("right")
                    .map(|right| value(right, source))
                    .unwrap_or(ValueExpr::Unknown)
            } else {
                ValueExpr::Unknown
            };
            self.core.push_binding(
                text(name, source).to_owned(),
                crate::languages::types::source_end(node),
                assigned,
                conditional,
            );
        }
        let Some(member) = left.filter(|left| left.kind() == "member_expression") else {
            return;
        };
        if let Some(receiver) = member
            .child_by_field_name("object")
            .filter(|receiver| receiver.kind() == "identifier")
        {
            let name = text(receiver, source);
            if self.object_aliases.contains(name) {
                for name in std::mem::take(&mut self.object_aliases) {
                    self.core.push_binding(
                        name.to_owned(),
                        crate::languages::types::source_end(node),
                        ValueExpr::Unknown,
                        conditional,
                    );
                }
            }
        }
        if member
            .child_by_field_name("object")
            .is_some_and(|object| object.kind() == "this")
        {
            if let Some(prop) = member
                .child_by_field_name("property")
                .filter(|p| p.kind() == "property_identifier")
            {
                let name = text(prop, source).to_owned();
                if is_simple_assignment(node, source) {
                    let assigned = node
                        .child_by_field_name("right")
                        .map(|right| value(right, source))
                        .unwrap_or(ValueExpr::Unknown);
                    self.core.push_field(
                        name,
                        crate::languages::types::source_start(node),
                        assigned,
                        conditional,
                    );
                }
            }
        }
    }

    pub(crate) fn enter(&mut self, node: Syntax<'tree>) {
        if self.terminal {
            return;
        }
        let source = self.source;
        let body = self.root.child_by_field_name("body");
        // Returned object members require direct callable definitions and all writes,
        // including writes in nested closures. Both are recorded by shared events.
        self.record_direct_body_definition(node, body);
        self.record_write(node);
        let current = self.core.scope_state().current_or_default();
        let active = node == self.root || (current.is_active() && !nested_scope(node));
        let annotation_owner =
            node == self.root || (current.is_annotation_owner() && kind(node.kind()).is_none());
        let branch_conditional = current.is_branch_conditional()
            || matches!(
                node.kind(),
                "if_statement"
                    | "switch_statement"
                    | "for_statement"
                    | "for_in_statement"
                    | "while_statement"
                    | "do_statement"
                    | "ternary_expression"
            );
        let try_conditional = current.is_try_conditional() || node.kind() == "try_statement";
        self.core.scope_state_mut().push(
            ScopeFrameFlags::new()
                .with(ScopeFrameFlags::ACTIVE, active)
                .with(ScopeFrameFlags::BRANCH_CONDITIONAL, branch_conditional)
                .with(ScopeFrameFlags::TRY_CONDITIONAL, try_conditional)
                .with(ScopeFrameFlags::ANNOTATION_OWNER, annotation_owner),
        );
        self.returned.enter(node, active);
        if !active {
            return;
        }
        if annotation_owner
            && node.kind() == "type_query"
            && !node.has_error()
            && node.named_child_count() == 1
        {
            if let Some(identifier) = node.named_child(0).filter(|n| n.kind() == "identifier") {
                self.core
                    .facts_mut()
                    .push(crate::semantic::AnnotationReferenceFact {
                        expression: text(identifier, source).to_owned(),
                        position: crate::languages::types::source_start(identifier),
                        value_query: true,
                    });
            }
        }
        let conditional = branch_conditional || try_conditional;
        if node.kind() == "required_parameter" {
            if let (Some(name), Some(annotation)) = (
                node.child_by_field_name("pattern")
                    .filter(|name| name.kind() == "identifier"),
                node.child_by_field_name("type"),
            ) {
                let type_expr = named_type(annotation, source);
                if matches!(&type_expr, TypeExpr::Applied { base, .. } if base == "Promise") {
                    self.core.push_binding(
                        text(name, source).to_owned(),
                        crate::languages::types::source_start(node),
                        ValueExpr::Annotated { type_expr },
                        false,
                    );
                }
            }
        }
        if node.kind() == "variable_declarator" {
            self.record_variable_declarator_flow(node, branch_conditional, try_conditional);
        }
        self.record_field_or_assignment_flow(node, conditional);
    }
    pub(crate) fn exit(&mut self) {
        self.core.scope_state_mut().pop();
    }

    pub(crate) fn finish(mut self) -> ValueFlowFacts {
        if self.terminal {
            return self.core.finish();
        }
        let definitions = (!self.duplicate_definition
            && !self
                .writes
                .iter()
                .any(|name| self.definitions.contains_key(name)))
        .then_some(&self.definitions);
        if !self.asynchronous && !self.generator {
            if let (Some(definitions), Some(expression)) =
                (definitions, self.returned.expression(true))
            {
                setup_summaries::complete_setup(self.root, expression, self.source, definitions);
            }
        }
        if let Some(expression) = self.returned.expression(false) {
            record_inferred_return_facts(
                &mut self.core,
                expression,
                self.source,
                self.asynchronous,
                self.generator,
                definitions,
            );
        }
        self.core.facts_mut().immutable_initializers.sort_unstable();
        self.core.finish()
    }
}

fn scope_value(value: ValueExpr, scope_end: Option<crate::semantic::SourcePosition>) -> ValueExpr {
    match scope_end {
        Some(body_end) => ValueExpr::Scoped {
            value: Box::new(value),
            body_end,
        },
        None => value,
    }
}

fn record_inferred_return_facts(
    core: &mut ValueFlowCollectorCore,
    expression: Syntax<'_>,
    source: &str,
    asynchronous: bool,
    generator: bool,
    definitions: Option<&hashbrown::HashMap<&str, Syntax<'_>>>,
) {
    if asynchronous && !generator && core.facts().async_return_type.is_none() {
        if let ValueExpr::Construct { callee } = value(expression, source) {
            core.facts_mut().async_return_type = Some(TypeExpr::Named { name: callee });
        }
    }
    if core.facts().return_type.is_some() {
        return;
    }
    let returned = if expression.kind() == "object" {
        object_value(expression, source, definitions)
    } else {
        value(expression, source)
    };
    if !matches!(returned, ValueExpr::Unknown) {
        core.facts_mut().return_value = Some(returned);
        core.facts_mut()
            .set_return_position(crate::languages::types::source_start(expression));
    }
}

fn nested_scope(node: Syntax<'_>) -> bool {
    matches!(
        node.kind(),
        "function_declaration"
            | "function_expression"
            | "generator_function_declaration"
            | "generator_function"
            | "generator_function_expression"
            | "arrow_function"
            | "method_definition"
            | "class_declaration"
            | "class"
    )
}

struct ReturnSummary<'tree> {
    root: Syntax<'tree>,
    body: Option<Syntax<'tree>>,
    last: Option<Syntax<'tree>>,
    returns: Vec<usize>,
    invalid: bool,
    setup_invalid: bool,
}
impl<'tree> ReturnSummary<'tree> {
    fn new(root: Syntax<'tree>) -> Self {
        Self {
            root,
            body: root.child_by_field_name("body"),
            last: None,
            returns: Vec::new(),
            invalid: false,
            setup_invalid: false,
        }
    }
    fn enter(&mut self, node: Syntax<'tree>, active: bool) {
        if !active {
            return;
        }
        if node.kind() != "comment" && node.parent() == self.body {
            self.last = Some(node);
        }
        if matches!(
            node.kind(),
            "if_statement"
                | "switch_statement"
                | "for_statement"
                | "for_in_statement"
                | "while_statement"
                | "do_statement"
                | "try_statement"
                | "throw_statement"
                | "ternary_expression"
        ) {
            self.invalid = true;
            if !matches!(node.kind(), "if_statement" | "try_statement") {
                self.setup_invalid = true;
            }
        }
        if matches!(node.kind(), "break_statement" | "continue_statement") {
            self.setup_invalid = true;
        }
        if node.kind() == "return_statement" {
            self.returns.push(node.id());
        }
    }
    fn expression(&self, configured_setup: bool) -> Option<Syntax<'tree>> {
        if !matches!(
            self.root.kind(),
            "function_declaration" | "function_expression" | "arrow_function" | "method_definition"
        ) {
            return None;
        }
        let body = self.body?;
        if body.kind() != "statement_block" {
            return Some(body);
        }
        let last = self.last?;
        // Initialization branches may precede a configured setup's sole final
        // return. Ordinary return inference retains its existing strict policy.
        let invalid = if configured_setup {
            self.setup_invalid
        } else {
            self.invalid
        };
        if invalid
            || last.kind() != "return_statement"
            || self.returns.iter().any(|id| *id != last.id())
        {
            return None;
        }
        last.named_child(0)
    }
}

pub(super) fn extract(root: Syntax<'_>, source: &str) -> ValueFlowFacts {
    crate::ast::syntax::collect(root, TypeScriptValueFlowCollector::new(root, source))
}
impl<'tree> crate::ast::syntax::SyntaxCollector<'tree> for TypeScriptValueFlowCollector<'_, 'tree> {
    type Output = ValueFlowFacts;
    fn enter(&mut self, node: Syntax<'tree>) {
        TypeScriptValueFlowCollector::enter(self, node);
    }
    fn exit(&mut self, _node: Syntax<'tree>) {
        TypeScriptValueFlowCollector::exit(self);
    }
    fn finish(self) -> ValueFlowFacts {
        TypeScriptValueFlowCollector::finish(self)
    }
}

impl<'source, 'tree> crate::ast::syntax::ScopeVisitor<'source, 'tree>
    for TypeScriptValueFlowCollector<'source, 'tree>
{
    fn enter(&mut self, node: Syntax<'tree>) {
        TypeScriptValueFlowCollector::enter(self, node);
    }

    fn exit(&mut self, _node: Syntax<'tree>) {
        TypeScriptValueFlowCollector::exit(self);
    }

    fn enter_suspended(&mut self, node: Syntax<'tree>) {
        TypeScriptValueFlowCollector::enter_suspended(self, node);
    }

    fn finish(
        self: Box<Self>,
        _collect_module_aliases: bool,
    ) -> (ValueFlowFacts, Option<HashSet<String>>) {
        ((*self).finish(), None)
    }
}

fn record_ts_callback_params(root: Syntax<'_>, source: &str, core: &mut ValueFlowCollectorCore) {
    if !matches!(root.kind(), "arrow_function" | "function_expression") {
        return;
    }
    let Some(arguments) = root.parent().filter(|parent| parent.kind() == "arguments") else {
        return;
    };
    let Some(call) = arguments
        .parent()
        .filter(|parent| parent.kind() == "call_expression")
    else {
        return;
    };
    let mut cursor = arguments.walk();
    let Some(arg_index) = arguments
        .named_children(&mut cursor)
        .filter(|node| node.kind() != "comment")
        .position(|node| node.id() == root.id())
    else {
        return;
    };
    let Some(callee_expr) = callback_call_expr(call, source) else {
        return;
    };
    let at = crate::languages::types::source_start(root);
    if let Some(parameter) = root
        .child_by_field_name("parameter")
        .filter(|node| node.kind() == "identifier")
    {
        core.push_callback_param(text(parameter, source), at, callee_expr, arg_index, 0);
        return;
    }
    let Some(parameters) = root.child_by_field_name("parameters") else {
        return;
    };
    let mut p_cursor = parameters.walk();
    for (param_index, parameter) in parameters.named_children(&mut p_cursor).enumerate() {
        if parameter.child_by_field_name("type").is_some() {
            continue;
        }
        let Some(ident) = parameter
            .child_by_field_name("pattern")
            .or_else(|| parameter.child_by_field_name("name"))
            .or_else(|| (parameter.kind() == "identifier").then_some(parameter))
            .filter(|node| node.kind() == "identifier")
        else {
            continue;
        };
        core.push_callback_param(
            text(ident, source),
            at,
            callee_expr.clone(),
            arg_index,
            param_index,
        );
    }
}

fn callback_call_expr(call: Syntax<'_>, source: &str) -> Option<ValueExpr> {
    let function = call.child_by_field_name("function")?;
    if function.kind() == "member_expression" {
        let object = function.child_by_field_name("object")?;
        let member = function
            .child_by_field_name("property")
            .filter(|node| node.kind() == "property_identifier")?;
        let receiver = value(object, source);
        if !matches!(receiver, ValueExpr::Unknown) {
            return Some(ValueExpr::Call {
                callee: text(member, source).to_owned(),
                site: Some(crate::semantic::CallSiteEvidence {
                    position: crate::languages::types::source_start(call),
                    receiver: Some(Box::new(receiver)),
                    arguments: Vec::new(),
                }),
            });
        }
    }
    let expr = call_value(call, source, 0);
    (!matches!(expr, ValueExpr::Unknown)).then_some(expr)
}

// Occurrence-local lexical proof used by framework handlers, never a scope-exit collector.
pub(super) fn final_return(root: Syntax<'_>) -> Option<Syntax<'_>> {
    let mut summary = ReturnSummary::new(root);
    let mut active = Vec::new();
    crate::ast::syntax::walk_in_order(root, false, &mut |node, entering| {
        if entering {
            let included =
                node == root || (active.last().copied().unwrap_or(false) && !nested_scope(node));
            active.push(included);
            summary.enter(node, included);
        } else {
            active.pop();
        }
    });
    summary.expression(false)
}
