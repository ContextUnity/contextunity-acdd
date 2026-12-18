use crate::ast::syntax::{text, Syntax};
use crate::languages::context::FileContext;
use crate::languages::programming::typescript::prototypes::lexical_this_method;
use crate::languages::types::{
    DomListenerLocalDeclaration, DomListenerReceiverExpression, TypeScriptFileState,
};
use std::collections::{HashMap, HashSet};

/// Resolves a DOM receiver type name to a canonical receiver classification.
pub fn typed_dom_receiver(name: &str) -> Option<&'static str> {
    match name {
        "Document" | "document" => Some("Document"),
        "Window" | "window" => Some("Window"),
        "EventTarget" => Some("EventTarget"),
        "Event" | "CustomEvent" | "MouseEvent" | "KeyboardEvent" | "DragEvent"
        | "ClipboardEvent" | "FocusEvent" => Some("Event"),
        "URL" => Some("URL"),
        "URLSearchParams" => Some("URLSearchParams"),
        "Headers" => Some("Headers"),
        "DOMTokenList" => Some("DOMTokenList"),
        "Storage" => Some("Storage"),
        "Element" | "HTMLElement" | "Node" => Some("Element"),
        "ParentNode" => Some("ParentNode"),
        "ChildNode" => Some("ChildNode"),
        "DocumentFragment" => Some("DocumentFragment"),
        "Location" | "location" => Some("Location"),
        "History" | "history" => Some("History"),
        "Navigator" | "navigator" => Some("Navigator"),
        "Clipboard" => Some("Clipboard"),
        "DOMRect" => Some("DOMRect"),
        "CSSStyleDeclaration" => Some("CSSStyleDeclaration"),
        "DOMStringMap" => Some("DOMStringMap"),
        "FormData" => Some("FormData"),
        "Request" => Some("Request"),
        "Response" => Some("Response"),
        "AbortController" => Some("AbortController"),
        "AbortSignal" => Some("AbortSignal"),
        "WebSocket" => Some("WebSocket"),
        "EventSource" => Some("EventSource"),
        "XMLHttpRequest" => Some("XMLHttpRequest"),
        "IntersectionObserver" => Some("IntersectionObserver"),
        "MutationObserver" => Some("MutationObserver"),
        "ResizeObserver" => Some("ResizeObserver"),
        "Performance" | "performance" => Some("Performance"),
        "Crypto" | "crypto" => Some("Crypto"),
        "SubtleCrypto" => Some("SubtleCrypto"),
        "TextEncoder" => Some("TextEncoder"),
        "TextDecoder" => Some("TextDecoder"),
        "Blob" => Some("Blob"),
        "File" => Some("File"),
        "FileReader" => Some("FileReader"),
        "NodeList" | "NodeListOf" => Some("NodeList"),
        "HTMLCollection" | "HTMLCollectionOf" => Some("HTMLCollection"),
        "ReadableStream" => Some("ReadableStream"),
        "ReadableStreamDefaultReader" => Some("ReadableStreamDefaultReader"),
        _ if (name.starts_with("HTML") || name.starts_with("SVG")) && name.ends_with("Element") => {
            Some("Element")
        }
        _ => None,
    }
}

/// Resolves a DOM property on a receiver to its return type.
pub fn typed_dom_property(receiver: &str, property: &str) -> Option<&'static str> {
    match (typed_dom_receiver(receiver)?, property) {
        (
            "Element",
            "parentElement"
            | "firstElementChild"
            | "lastElementChild"
            | "nextElementSibling"
            | "previousElementSibling",
        ) => Some("Element"),
        ("Element", "ownerDocument") => Some("Document"),
        ("Element", "classList") => Some("DOMTokenList"),
        ("Document", "documentElement" | "body" | "head" | "activeElement") => Some("Element"),
        ("Document", "defaultView") => Some("Window"),
        ("Document", "location") => Some("Location"),
        ("Window", "document") => Some("Document"),
        ("Window", "location") => Some("Location"),
        ("Window", "history") => Some("History"),
        ("Window", "navigator") => Some("Navigator"),
        ("Window", "performance") => Some("Performance"),
        ("Window", "crypto") => Some("Crypto"),
        ("Navigator", "clipboard") => Some("Clipboard"),
        ("Crypto", "subtle") => Some("SubtleCrypto"),
        ("Element", "style") => Some("CSSStyleDeclaration"),
        ("Event", "target" | "currentTarget") => Some("Element"),
        ("URL", "searchParams") => Some("URLSearchParams"),
        _ => None,
    }
}

pub(in super::super) fn browser_global_type(name: &str) -> bool {
    if typed_dom_receiver(name).is_some() {
        return true;
    }
    matches!(name, "Response" | "Request" | "FormData" | "Blob" | "File")
}

pub(super) fn collect_dom_function_receivers(
    node: Syntax<'_>,
    source: &str,
    file: &mut FileContext,
) {
    if !matches!(
        node.kind(),
        "function_declaration" | "method_definition" | "function_expression" | "arrow_function"
    ) {
        return;
    }
    let mut receivers = HashMap::new();
    let mut duplicates = HashSet::new();
    if let Some(parameters) = node.child_by_field_name("parameters") {
        for parameter in parameters.named_children(&mut parameters.walk()) {
            let Some(name) = parameter
                .child_by_field_name("name")
                .or_else(|| parameter.child_by_field_name("pattern"))
                .filter(|name| name.kind() == "identifier")
            else {
                continue;
            };
            let Some(annotation) = parameter
                .child_by_field_name("type")
                .and_then(|ty| ty.named_child(0))
                .filter(|ty| ty.kind() == "type_identifier")
            else {
                continue;
            };
            let ty = text(annotation, source);
            if !matches!(
                typed_dom_receiver(ty),
                Some("Element" | "Document" | "Window" | "EventTarget")
            ) {
                continue;
            }
            let name = text(name, source).to_owned();
            if receivers.insert(name.clone(), ty.to_owned()).is_some() {
                duplicates.insert(name);
            }
        }
    }
    if node.kind() == "arrow_function" {
        let parameter = first_callback_parameter(node);
        if let (Some(parameter), Some(element)) =
            (parameter, array_callback_element(node, source, file))
        {
            if matches!(
                typed_dom_receiver(element),
                Some("Element" | "Document" | "Window" | "EventTarget")
            ) {
                receivers.insert(text(parameter, source).to_owned(), element.to_owned());
            }
        }
    }
    for name in duplicates {
        receivers.remove(&name);
    }
    if !receivers.is_empty() {
        std::sync::Arc::make_mut(&mut file.state.typescript_mut().dom_listener_receivers)
            .insert(node.id(), receivers);
    }
}

/// Whether `shadowed` holds for `node` or any enclosing scope of the file's TypeScript state.
fn scope_chain_shadowed(
    node: Syntax<'_>,
    file: &FileContext,
    shadowed: impl Fn(&TypeScriptFileState, usize) -> bool,
) -> bool {
    file.state.typescript().is_some_and(|state| {
        std::iter::successors(Some(node), |scope| scope.parent())
            .any(|scope| shadowed(state, scope.id()))
    })
}

fn element_type_from_annotation<'a>(
    annotation: Syntax<'_>,
    arrow: Syntax<'_>,
    file: &FileContext,
    source: &'a str,
) -> Option<&'a str> {
    let element = match annotation.kind() {
        "array_type" => annotation.named_child(0)?,
        "generic_type" => {
            let name = annotation.child_by_field_name("name")?;
            let name_str = text(name, source);
            if name.kind() != "type_identifier"
                || !matches!(
                    name_str,
                    "Array" | "NodeListOf" | "HTMLCollectionOf" | "Set"
                )
            {
                return None;
            }
            let arguments = annotation.child_by_field_name("type_arguments")?;
            if arguments.named_child_count() != 1
                || scope_chain_shadowed(arrow, file, |state, scope| {
                    state.shadowed_array_type_scopes.contains(&scope)
                })
            {
                return None;
            }
            arguments.named_child(0)?
        }
        _ => return None,
    };
    if !matches!(element.kind(), "type_identifier" | "identifier") {
        return None;
    }
    Some(text(element, source))
}

fn enclosing_function_node<'a>(mut current: Option<Syntax<'a>>) -> Option<Syntax<'a>> {
    while let Some(node) = current {
        if matches!(
            node.kind(),
            "function_declaration" | "method_definition" | "function_expression" | "arrow_function"
        ) {
            return Some(node);
        }
        current = node.parent();
    }
    None
}

fn dom_query_all_element<'a>(
    call_expr: Syntax<'_>,
    source: &'a str,
    file: &FileContext,
) -> Option<&'a str> {
    let callee = call_expr
        .child_by_field_name("function")
        .filter(|c| c.kind() == "member_expression")?;
    let method = callee.child_by_field_name("property")?;
    if !matches!(
        text(method, source),
        "querySelectorAll" | "getElementsByTagName" | "getElementsByClassName"
    ) {
        return None;
    }
    let object = callee.child_by_field_name("object")?;
    dom_receiver_from_ast(object, source, file, 0).map(|_| "Element")
}

fn element_from_parameter_annotation<'a>(
    call: Syntax<'_>,
    receiver_name: &str,
    arrow: Syntax<'_>,
    file: &FileContext,
    source: &'a str,
) -> Option<&'a str> {
    let enclosing = enclosing_function_node(call.parent())?;
    let parameters = enclosing.child_by_field_name("parameters")?;
    let mut cursor = parameters.walk();
    let mut matches = parameters.named_children(&mut cursor).filter(|parameter| {
        parameter
            .child_by_field_name("name")
            .or_else(|| parameter.child_by_field_name("pattern"))
            .is_some_and(|name| name.kind() == "identifier" && text(name, source) == receiver_name)
    });
    let parameter = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let annotation = parameter.child_by_field_name("type")?.named_child(0)?;
    let rebound = file.state.typescript().is_some_and(|state| {
        state
            .rebound_function_parameters
            .get(&enclosing.id())
            .is_some_and(|names| names.contains(receiver_name))
    });
    (!rebound).then(|| element_type_from_annotation(annotation, arrow, file, source))?
}

fn element_from_declarator<'a>(
    declarator: Syntax<'_>,
    receiver_name: &str,
    arrow: Syntax<'_>,
    file: &FileContext,
    source: &'a str,
) -> Option<&'a str> {
    if declarator.kind() != "variable_declarator" {
        return None;
    }
    let var_name = declarator.child_by_field_name("name")?;
    if var_name.kind() != "identifier" || text(var_name, source) != receiver_name {
        return None;
    }
    if let Some(ty_node) = declarator.child_by_field_name("type") {
        let annotation = ty_node.named_child(0).unwrap_or(ty_node);
        if let Some(el) = element_type_from_annotation(annotation, arrow, file, source) {
            return Some(el);
        }
    }
    let init = declarator
        .child_by_field_name("value")
        .filter(|init| init.kind() == "call_expression")?;
    dom_query_all_element(init, source, file)
}

fn element_from_block_declarations<'a>(
    block: Syntax<'_>,
    call_start_byte: usize,
    receiver_name: &str,
    arrow: Syntax<'_>,
    file: &FileContext,
    source: &'a str,
) -> Option<&'a str> {
    let mut cursor = block.walk();
    for child in block.named_children(&mut cursor) {
        if child.start_byte() >= call_start_byte {
            break;
        }
        if !matches!(child.kind(), "lexical_declaration" | "variable_declaration") {
            continue;
        }
        let mut decl_cursor = child.walk();
        if let Some(el) = child
            .named_children(&mut decl_cursor)
            .find_map(|decl| element_from_declarator(decl, receiver_name, arrow, file, source))
        {
            return Some(el);
        };
    }
    None
}

fn element_from_local_declaration<'a>(
    call: Syntax<'_>,
    receiver_name: &str,
    arrow: Syntax<'_>,
    file: &FileContext,
    source: &'a str,
) -> Option<&'a str> {
    let mut current_scope = call.parent();
    while let Some(node) = current_scope {
        if matches!(node.kind(), "statement_block" | "program" | "source_file") {
            if let Some(el) = element_from_block_declarations(
                node,
                call.start_byte(),
                receiver_name,
                arrow,
                file,
                source,
            ) {
                return Some(el);
            }
        }
        if matches!(
            node.kind(),
            "function_declaration" | "method_definition" | "function_expression" | "arrow_function"
        ) {
            break;
        }
        current_scope = node.parent();
    }
    None
}

fn element_from_this_field<'a>(
    receiver: Syntax<'_>,
    arrow: Syntax<'_>,
    file: &FileContext,
    source: &'a str,
) -> Option<&'a str> {
    let property = receiver.child_by_field_name("property")?;
    let field_name = text(property, source);
    let (_, class) = lexical_this_method(arrow)?;
    let body = class.child_by_field_name("body")?;
    let mut cursor = body.walk();
    for child in body.named_children(&mut cursor) {
        if !matches!(child.kind(), "field_definition" | "public_field_definition") {
            continue;
        }
        let Some(prop) = child
            .child_by_field_name("property")
            .or_else(|| child.child_by_field_name("name"))
        else {
            continue;
        };
        if text(prop, source) == field_name {
            let ty_node = child.child_by_field_name("type")?;
            let annotation = ty_node.named_child(0).unwrap_or(ty_node);
            return element_type_from_annotation(annotation, arrow, file, source);
        }
    }
    None
}

pub(in super::super) fn array_callback_element<'a>(
    arrow: Syntax<'_>,
    source: &'a str,
    file: &FileContext,
) -> Option<&'a str> {
    let call = arrow
        .parent()
        .filter(|parent| parent.kind() == "arguments")?
        .parent()?;
    let function = call
        .child_by_field_name("function")
        .filter(|function| function.kind() == "member_expression")?;
    let method = function.child_by_field_name("property")?;
    if !matches!(
        text(method, source),
        "forEach" | "map" | "filter" | "find" | "some" | "every" | "flatMap"
    ) {
        return None;
    }
    let receiver = function.child_by_field_name("object")?;
    match receiver.kind() {
        "identifier" => {
            let receiver_name = text(receiver, source);
            element_from_parameter_annotation(call, receiver_name, arrow, file, source).or_else(
                || element_from_local_declaration(call, receiver_name, arrow, file, source),
            )
        }
        "member_expression"
            if receiver
                .child_by_field_name("object")
                .is_some_and(|obj| obj.kind() == "this") =>
        {
            element_from_this_field(receiver, arrow, file, source)
        }
        "call_expression" => dom_query_all_element(receiver, source, file),
        _ => None,
    }
}

pub(super) fn dom_global_shadowed(node: Syntax<'_>, file: &FileContext, name: &str) -> bool {
    scope_chain_shadowed(node, file, |state, scope| {
        state
            .shadowed_dom_global_scopes
            .get(&scope)
            .is_some_and(|names| names.contains(name))
    })
}

pub(super) fn dom_global_shadowed_in_scopes(
    scopes: &[usize],
    file: &FileContext,
    name: &str,
) -> bool {
    let Some(ts_state) = file.state.typescript() else {
        return false;
    };
    scopes.iter().any(|scope| {
        ts_state
            .shadowed_dom_global_scopes
            .get(scope)
            .is_some_and(|names| names.contains(name))
    })
}

pub(super) fn dom_indexed_const<'a>(
    file: &'a FileContext,
    name: &str,
    at: usize,
    scopes: &[usize],
) -> Option<Result<&'a DomListenerLocalDeclaration, usize>> {
    let ts_state = file.state.typescript()?;
    for scope in scopes {
        let declaration = ts_state
            .dom_listener_local_declarations
            .get(scope)
            .and_then(|bindings| bindings.get(name));
        let rebound = ts_state
            .dom_listener_local_writes
            .get(scope)
            .and_then(|names| names.get(name))
            .is_some_and(|writes| writes.iter().any(|position| *position < at));
        if declaration.is_some() || rebound {
            let valid = declaration.filter(|declaration| {
                declaration.declaration_count == 1
                    && declaration.is_const
                    && declaration.statement_end <= at
                    && declaration.initializer.is_some()
                    && !rebound
            });
            return Some(valid.ok_or(*scope));
        }
        if ts_state
            .dom_listener_parameter_bindings
            .get(scope)
            .is_some_and(|names| names.contains(name))
        {
            return Some(Err(*scope));
        }
    }
    None
}

fn produces_dom_element(owner: &str, method: &str) -> bool {
    match owner {
        "Document" => matches!(method, "getElementById" | "createElement" | "querySelector"),
        "Element" => matches!(method, "querySelector" | "closest"),
        _ => false,
    }
}

fn dom_receiver_from_indexed_identifier(
    name: &str,
    position: usize,
    file: &FileContext,
    scopes: &[usize],
    depth: usize,
) -> Option<&'static str> {
    if matches!(name, "document" | "window") && !dom_global_shadowed_in_scopes(scopes, file, name) {
        return Some(if name == "document" {
            "Document"
        } else {
            "Window"
        });
    }
    let ts_state = file.state.typescript()?;
    match dom_indexed_const(file, name, position, scopes)? {
        Ok(declaration) => dom_receiver_from_indexed_expression(
            declaration.initializer.as_ref()?,
            file,
            &declaration.scope_chain,
            depth + 1,
        ),
        Err(scope) => {
            if ts_state
                .rebound_function_parameters
                .get(&scope)
                .is_some_and(|names| names.contains(name))
            {
                return None;
            }
            let ty = ts_state.dom_listener_receivers.get(&scope)?.get(name)?;
            typed_dom_receiver(ty).filter(|_| !dom_global_shadowed_in_scopes(scopes, file, ty))
        }
    }
}

fn dom_receiver_from_indexed_member_call(
    receiver: &DomListenerReceiverExpression,
    method: &str,
    type_arguments: &[String],
    has_arguments: bool,
    file: &FileContext,
    scopes: &[usize],
    depth: usize,
) -> Option<&'static str> {
    if !has_arguments {
        return None;
    }
    if !type_arguments.is_empty()
        && (type_arguments.len() != 1
            || typed_dom_receiver(&type_arguments[0]) != Some("Element")
            || dom_global_shadowed_in_scopes(scopes, file, &type_arguments[0]))
    {
        return None;
    }
    let owner = dom_receiver_from_indexed_expression(receiver, file, scopes, depth + 1)?;
    produces_dom_element(owner, method).then_some("Element")
}

pub(super) fn dom_receiver_from_indexed_expression(
    expression: &DomListenerReceiverExpression,
    file: &FileContext,
    scopes: &[usize],
    depth: usize,
) -> Option<&'static str> {
    if depth > 4 {
        return None;
    }
    let ts_state = file.state.typescript()?;
    match expression {
        DomListenerReceiverExpression::Identifier { name, position } => {
            dom_receiver_from_indexed_identifier(name, *position, file, scopes, depth)
        }
        DomListenerReceiverExpression::ThisField {
            name,
            class_scope,
            static_method,
        } => {
            if *static_method {
                return None;
            }
            let ty = ts_state
                .dom_listener_class_fields
                .get(class_scope)?
                .get(name)?
                .as_deref()?;
            typed_dom_receiver(ty).filter(|_| !dom_global_shadowed_in_scopes(scopes, file, ty))
        }
        DomListenerReceiverExpression::MemberCall {
            receiver,
            method,
            type_arguments,
            has_arguments,
        } => dom_receiver_from_indexed_member_call(
            receiver,
            method,
            type_arguments,
            *has_arguments,
            file,
            scopes,
            depth,
        ),
        DomListenerReceiverExpression::Parenthesized(inner) => {
            dom_receiver_from_indexed_expression(inner, file, scopes, depth + 1)
        }
        DomListenerReceiverExpression::Unsupported => None,
    }
}

pub(super) fn dom_const_initializer<'tree>(
    node: Syntax<'tree>,
    file: &FileContext,
    name: &str,
) -> Option<Result<Syntax<'tree>, Syntax<'tree>>> {
    let ts_state = file.state.typescript()?;
    let at = node.start_byte();
    let mut current = node.parent();
    while let Some(scope) = current {
        if matches!(scope.kind(), "statement_block" | "program" | "source_file") {
            let declaration = ts_state
                .dom_listener_local_declarations
                .get(&scope.id())
                .and_then(|bindings| bindings.get(name));
            let rebound = ts_state
                .dom_listener_local_writes
                .get(&scope.id())
                .and_then(|names| names.get(name))
                .is_some_and(|writes| writes.iter().any(|position| *position < at));
            if declaration.is_some() || rebound {
                return Some(
                    if declaration.is_some_and(|declaration| {
                        declaration.declaration_count == 1
                            && declaration.is_const
                            && declaration.statement_end <= at
                            && declaration.initializer.is_some()
                            && !rebound
                    }) {
                        Ok(scope)
                    } else {
                        Err(scope)
                    },
                );
            }
        }
        if ts_state
            .dom_listener_parameter_bindings
            .get(&scope.id())
            .is_some_and(|names| names.contains(name))
        {
            return Some(Err(scope));
        }
        current = scope.parent();
    }
    None
}

fn dom_receiver_from_ast_identifier(
    receiver: Syntax<'_>,
    source: &str,
    file: &FileContext,
    depth: usize,
) -> Option<&'static str> {
    let name = text(receiver, source);
    if matches!(name, "document" | "window") {
        return (!dom_global_shadowed(receiver, file, name)).then_some(if name == "document" {
            "Document"
        } else {
            "Window"
        });
    }
    let ts_state = file.state.typescript()?;
    match dom_const_initializer(receiver, file, name)? {
        Ok(scope) => {
            let declaration = ts_state
                .dom_listener_local_declarations
                .get(&scope.id())?
                .get(name)?;
            dom_receiver_from_indexed_expression(
                declaration.initializer.as_ref()?,
                file,
                &declaration.scope_chain,
                depth + 1,
            )
        }
        Err(scope)
            if matches!(
                scope.kind(),
                "function_declaration"
                    | "function_expression"
                    | "method_definition"
                    | "arrow_function"
            ) =>
        {
            if ts_state
                .rebound_function_parameters
                .get(&scope.id())
                .is_some_and(|names| names.contains(name))
            {
                return None;
            }
            let ty = ts_state
                .dom_listener_receivers
                .get(&scope.id())?
                .get(name)?;
            typed_dom_receiver(ty).filter(|_| !dom_global_shadowed(receiver, file, ty))
        }
        Err(_) => None,
    }
}

fn dom_receiver_from_ast_member(
    receiver: Syntax<'_>,
    source: &str,
    file: &FileContext,
) -> Option<&'static str> {
    let object = receiver.child_by_field_name("object")?;
    let property = receiver
        .child_by_field_name("property")
        .filter(|property| property.kind() == "property_identifier")?;
    if object.kind() != "this" {
        return None;
    }
    let (method, class) = lexical_this_method(receiver)?;
    let is_static = (0..method.child_count()).any(|index| {
        method
            .child(index)
            .is_some_and(|child| child.kind() == "static")
    });
    if is_static {
        return None;
    }
    let ty = file
        .state
        .typescript()?
        .dom_listener_class_fields
        .get(&class.id())?
        .get(text(property, source))?
        .as_deref()?;
    typed_dom_receiver(ty).filter(|_| !dom_global_shadowed(receiver, file, ty))
}

fn dom_receiver_from_ast_call(
    receiver: Syntax<'_>,
    source: &str,
    file: &FileContext,
    depth: usize,
) -> Option<&'static str> {
    let callee = receiver
        .child_by_field_name("function")
        .filter(|callee| callee.kind() == "member_expression")?;
    let object = callee.child_by_field_name("object")?;
    let method = callee
        .child_by_field_name("property")
        .filter(|property| property.kind() == "property_identifier")?;
    if receiver
        .child_by_field_name("arguments")?
        .named_child_count()
        == 0
    {
        return None;
    }
    if let Some(type_arguments) = receiver.child_by_field_name("type_arguments") {
        let ty = type_arguments
            .named_child(0)
            .filter(|_| type_arguments.named_child_count() == 1)?;
        let name = text(ty, source);
        if ty.kind() != "type_identifier"
            || typed_dom_receiver(name) != Some("Element")
            || dom_global_shadowed(receiver, file, name)
        {
            return None;
        }
    }
    let owner = dom_receiver_from_ast(object, source, file, depth + 1)?;
    produces_dom_element(owner, text(method, source)).then_some("Element")
}

pub(super) fn dom_receiver_from_ast(
    receiver: Syntax<'_>,
    source: &str,
    file: &FileContext,
    depth: usize,
) -> Option<&'static str> {
    if depth > 4 {
        return None;
    }
    match receiver.kind() {
        "identifier" => dom_receiver_from_ast_identifier(receiver, source, file, depth),
        "member_expression" => dom_receiver_from_ast_member(receiver, source, file),
        "call_expression" => dom_receiver_from_ast_call(receiver, source, file, depth),
        "parenthesized_expression" => receiver
            .named_child(0)
            .and_then(|inner| dom_receiver_from_ast(inner, source, file, depth + 1)),
        _ => None,
    }
}

fn is_verified_dom_event_receiver(receiver: Syntax<'_>, source: &str, file: &FileContext) -> bool {
    matches!(
        dom_receiver_from_ast(receiver, source, file, 0),
        Some("Element" | "Document" | "Window" | "EventTarget")
    )
}

fn is_add_event_listener_callback(
    callback: Syntax<'_>,
    args: Syntax<'_>,
    source: &str,
    file: &FileContext,
) -> bool {
    if args.named_child(1) != Some(callback) || args.named_child_count() > 3 {
        return false;
    }
    let Some(event) = args.named_child(0).filter(|event| event.kind() == "string") else {
        return false;
    };
    let literal = text(event, source);
    let Some(&last_byte) = literal.as_bytes().last() else {
        return false;
    };
    if literal.len() < 2
        || literal.contains('\\')
        || !matches!(literal.as_bytes()[0], b'\'' | b'"')
        || literal.as_bytes()[0] != last_byte
    {
        return false;
    }
    let Some(callee) = args
        .parent()
        .filter(|parent| parent.kind() == "call_expression")
        .and_then(|call| call.child_by_field_name("function"))
        .filter(|callee| callee.kind() == "member_expression")
    else {
        return false;
    };
    let Some(member) = callee.child_by_field_name("property") else {
        return false;
    };
    if member.kind() != "property_identifier" || text(member, source) != "addEventListener" {
        return false;
    }
    let Some(receiver) = callee.child_by_field_name("object") else {
        return false;
    };
    is_verified_dom_event_receiver(receiver, source, file)
        && !dom_global_shadowed(callback, file, "Event")
        && !dom_global_shadowed(callback, file, "EventTarget")
}

fn is_on_event_assignment_callback(callback: Syntax<'_>, source: &str, file: &FileContext) -> bool {
    let Some(assignment) = callback
        .parent()
        .filter(|p| p.kind() == "assignment_expression")
    else {
        return false;
    };
    if assignment.child_by_field_name("right") != Some(callback) {
        return false;
    }
    let Some(left) = assignment
        .child_by_field_name("left")
        .filter(|left| left.kind() == "member_expression")
    else {
        return false;
    };
    let Some(property) = left.child_by_field_name("property") else {
        return false;
    };
    let prop_name = text(property, source);
    if !prop_name.starts_with("on") || prop_name.len() <= 2 {
        return false;
    }
    let Some(receiver) = left.child_by_field_name("object") else {
        return false;
    };
    is_verified_dom_event_receiver(receiver, source, file)
        && !dom_global_shadowed(callback, file, "Event")
}

pub(in super::super) fn dom_event_callback_parameter<'a>(
    callback: Syntax<'_>,
    source: &'a str,
    file: &FileContext,
) -> Option<&'a str> {
    let is_dom_callback = if let Some(args) = callback
        .parent()
        .filter(|parent| parent.kind() == "arguments")
    {
        is_add_event_listener_callback(callback, args, source, file)
    } else {
        is_on_event_assignment_callback(callback, source, file)
    };
    is_dom_callback
        .then(|| first_callback_parameter(callback).map(|parameter| text(parameter, source)))
        .flatten()
}

pub(in crate::languages) fn first_callback_parameter<'tree>(
    callback: Syntax<'tree>,
) -> Option<Syntax<'tree>> {
    let parameter = callback
        .child_by_field_name("parameter")
        .or_else(|| callback.child_by_field_name("parameters")?.named_child(0))?;
    let parameter = if parameter.kind() == "identifier" {
        parameter
    } else {
        parameter
            .child_by_field_name("name")
            .or_else(|| parameter.child_by_field_name("pattern"))?
    };
    (parameter.kind() == "identifier").then_some(parameter)
}
