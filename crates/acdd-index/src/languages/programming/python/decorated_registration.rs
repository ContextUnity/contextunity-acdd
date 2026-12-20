use super::lexical::lexical_binding_owner;
use super::syntax_operations;
use crate::ast::bindings::scope_bindings;
use crate::ast::declarations;
use crate::ast::syntax::{text, Syntax};
use crate::languages::manifests::syntax::{RegistrationCategory, SyntaxOperation, SyntaxRule};
use crate::languages::types::SyntaxContext;
use crate::models::tags::EntrypointBase;
use crate::models::{json_usize, Edge, Facts, Node};
use serde_json::json;

fn decorator_binds_at_module(
    decorator: tree_sitter::Node<'_>,
    source: &str,
    receiver: &str,
) -> bool {
    if lexical_binding_owner(decorator, source, receiver)
        .is_some_and(|owner| owner.kind() == "module")
    {
        return true;
    }
    let mut parent = decorator.parent();
    while let Some(node) = parent {
        if node.kind() == "function_definition" {
            return false;
        }
        if node.kind() == "class_definition" {
            if scope_bindings(
                node,
                source,
                super::PYTHON_SPEC.compile_cached(&node.language()).ok(), // allow-discard: bindings fall back without grammar
            )
            .all
            .iter()
            .any(|bound| bound == receiver)
            {
                return false;
            }
            return lexical_binding_owner(node, source, receiver)
                .is_some_and(|owner| owner.kind() == "module");
        }
        parent = node.parent();
    }
    false
}

fn literal_name<'a>(node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    if node.kind() != "string" {
        return None;
    }
    let raw = text(node, source);
    let quote = raw.as_bytes().first().copied()?;
    if !matches!(quote, b'\'' | b'"') || raw.as_bytes().last() != Some(&quote) || raw.len() < 2 {
        return None;
    }
    let inner = &raw[1..raw.len() - 1];
    (!inner.contains('\\') && !inner.is_empty()).then_some(inner)
}

fn decorator_name_argument<'a>(
    arguments: Option<tree_sitter::Node<'_>>,
    source: &'a str,
    name_keyword: &str,
) -> (Option<&'a str>, &'static str) {
    let mut name = None;
    let mut name_status = "default";
    let Some(arguments) = arguments else {
        return (name, name_status);
    };
    let mut cursor = arguments.walk();
    for argument in arguments.named_children(&mut cursor) {
        if argument.kind() != "keyword_argument" {
            name_status = "dynamic";
            continue;
        }
        if argument
            .child_by_field_name("name")
            .is_some_and(|node| text(node, source) == name_keyword)
        {
            name = argument
                .child_by_field_name("value")
                .and_then(|node| literal_name(node, source));
            name_status = if name.is_some() {
                "explicit"
            } else {
                "dynamic"
            };
        }
    }
    (name, name_status)
}

fn extract_decorator_candidate(
    ctx: &SyntaxContext<'_, '_>,
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    decorator: tree_sitter::Node<'_>,
) -> Option<serde_json::Value> {
    let SyntaxOperation::DecoratedRegistration {
        member,
        name_keyword,
        imported_decorator,
        ..
    } = &rule.operation
    else {
        return None;
    };
    let expression = decorator.named_child(0)?;
    let (callee, arguments) = if expression.kind() == "call" {
        (
            expression.child_by_field_name("function"),
            expression.child_by_field_name("arguments"),
        )
    } else {
        (Some(expression), None)
    };
    let callee_text = text(callee?, ctx.source);
    let receiver = if *imported_decorator {
        callee_text.split('.').next().unwrap_or("")
    } else {
        callee_text.strip_suffix(&format!(".{member}"))?
    };
    if receiver.is_empty()
        || !receiver
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        || !decorator_binds_at_module(decorator, ctx.source, receiver)
    {
        return None;
    }
    let (name, name_status) = decorator_name_argument(arguments, ctx.source, name_keyword);
    Some(json!({
        "pack": rule.pack,
        "rule": rule.id,
        "receiver": receiver,
        "callee": callee_text,
        "line": decorator.start_position().row + ctx.offset + 1,
        "name": name,
        "name_status": name_status,
    }))
}

pub(super) fn decorator_candidates(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if ctx.node.kind() != "function_definition" {
        return;
    }
    let syntax = ctx.syntax.expect("Python syntax spec");
    let decorators = declarations::decorators(ctx.node, syntax);
    if decorators.is_empty() {
        return;
    }
    let mut candidates = Vec::new();
    syntax_operations::for_each_decorated_registration_rule(|rule| {
        for &decorator in &decorators {
            if let Some(candidate) = extract_decorator_candidate(ctx, rule, decorator) {
                candidates.push(candidate);
            }
        }
    });
    if !candidates.is_empty() {
        if let Some(function) = facts.nodes.iter_mut().find(|node| node.id == ctx.owner) {
            function.set_detail(
                crate::models::details::NodeDetailKey::DECORATED_REGISTRATIONS,
                json!(candidates),
            );
        }
    }
}

pub(super) fn protocol_entrypoint_role(node: Syntax<'_>, name: &str) -> Option<EntrypointBase> {
    if node.kind() != "function_definition" {
        return None;
    }
    let mut parent = node.parent();
    let owner = loop {
        let Some(p) = parent else {
            break None;
        };
        match p.kind() {
            "class_definition" => break Some("class"),
            "module" => break Some("module"),
            "function_definition" | "lambda" => break None,
            _ => parent = p.parent(),
        }
    }?;
    let is_protocol = match owner {
        "class" => matches!(
            name,
            "__str__"
                | "__repr__"
                | "__enter__"
                | "__exit__"
                | "__aenter__"
                | "__aexit__"
                | "__post_init__"
                | "__getattr__"
                | "__getattribute__"
                | "__setattr__"
                | "__delattr__"
                | "__getitem__"
                | "__setitem__"
                | "__delitem__"
                | "__contains__"
                | "__iter__"
                | "__next__"
                | "__aiter__"
                | "__anext__"
                | "__len__"
                | "__bool__"
                | "__eq__"
                | "__ne__"
                | "__lt__"
                | "__le__"
                | "__gt__"
                | "__ge__"
                | "__hash__"
                | "__call__"
                | "__class_getitem__"
                | "__init_subclass__"
                | "__set_name__"
                | "__init__"
                | "__new__"
                | "__del__"
        ),
        "module" => matches!(name, "__getattr__" | "__dir__"),
        _ => false,
    };
    is_protocol.then_some(EntrypointBase::Protocol)
}

pub(super) fn module_assignment(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if ctx.kind() != "assignment" || !ctx.ancestor(2).is_some_and(|node| node.kind() == "module") {
        return;
    }
    let Some(left) = ctx
        .node
        .child_by_field_name("left")
        .filter(|node| node.kind() == "identifier")
    else {
        return;
    };
    let callee = ctx
        .node
        .child_by_field_name("right")
        .filter(|node| node.kind() == "call")
        .and_then(|node| node.child_by_field_name("function"))
        .map(|node| text(node, ctx.source));
    let name = text(left, ctx.source);
    let module_id: String = facts
        .nodes
        .iter()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module)
        .map(|m| m.id.clone())
        .unwrap_or_else(|| ctx.owner.to_owned());
    if let Some(module) = facts.nodes.iter_mut().find(|node| node.id == module_id) {
        let events = module
            .detail_entry_mut(crate::models::details::NodeDetailKey::ASSIGNMENT_EVENTS)
            .as_array_mut();
        if let Some(events) = events {
            events.push(json!({"name":name,"callee":callee,"line":ctx.line()}));
        } else {
            *module.detail_entry_mut(crate::models::details::NodeDetailKey::ASSIGNMENT_EVENTS) =
                json!([{"name":name,"callee":callee,"line":ctx.line()}]);
        }
    }
}

fn imported_constructor(
    facts: &Facts,
    module_id: &str,
    callee: &str,
    assignment_line: usize,
    modules: &[String],
    constructor: &str,
) -> bool {
    let (alias, direct) = if let Some(alias) = callee.strip_suffix(&format!(".{constructor}")) {
        (alias, false)
    } else if callee
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        (callee, true)
    } else {
        return false;
    };
    let mut imports = facts.references.iter().filter(|reference| {
        reference.kind == "imports"
            && reference.source == module_id
            && reference.alias.as_deref() == Some(alias)
            && reference.line < assignment_line
            && if direct {
                reference.expression == constructor
                    && reference
                        .module
                        .as_ref()
                        .is_some_and(|module| modules.contains(module))
            } else {
                modules.contains(&reference.expression)
                    && reference.module.as_deref() == Some(reference.expression.as_str())
            }
    });
    let Some(import) = imports.next() else {
        return false;
    };
    if imports.next().is_some() {
        return false;
    }
    !facts
        .nodes
        .iter()
        .find(|node| node.id == module_id)
        .and_then(|module| {
            module
                .detail_entry(crate::models::details::NodeDetailKey::ASSIGNMENT_EVENTS)
                .as_array()
        })
        .is_some_and(|events| {
            events.iter().any(|event| {
                event["name"] == alias
                    && event["line"].as_u64().is_some_and(|line| {
                        line > import.line as u64 && line < assignment_line as u64
                    })
            })
        })
}

fn confirmed_instance(
    facts: &Facts,
    module: &Node,
    receiver: &str,
    decorator_line: usize,
    modules: &[String],
    constructor: &str,
) -> bool {
    let Some(events) = module
        .detail_entry(crate::models::details::NodeDetailKey::ASSIGNMENT_EVENTS)
        .as_array()
    else {
        return false;
    };
    let mut bindings = events.iter().filter(|event| {
        event["name"] == receiver
            && event["line"]
                .as_u64()
                .is_some_and(|line| line < decorator_line as u64)
    });
    let Some(first) = bindings.next() else {
        return false;
    };
    let mut latest = first;
    for event in bindings {
        if event["line"].as_u64() >= latest["line"].as_u64() {
            latest = event;
        }
    }
    let (Some(callee), Some(line)) = (latest["callee"].as_str(), latest["line"].as_u64()) else {
        return false;
    };
    imported_constructor(
        facts,
        &module.id,
        callee,
        json_usize(line),
        modules,
        constructor,
    )
}

pub(super) fn registrations(facts: &mut Facts) {
    syntax_operations::with_syntax_rules(|rules| registrations_with_rules(facts, rules));
}

fn register_decorated_candidate(
    facts: &mut Facts,
    module: &Node,
    function: &Node,
    candidate: &serde_json::Value,
    rules: &[SyntaxRule],
    seen_ids: &mut std::collections::HashSet<String>,
) {
    let Some(rule) = rules.iter().find(|rule| {
        candidate["pack"].as_str() == Some(rule.pack.as_str())
            && candidate["rule"].as_str() == Some(rule.id.as_str())
    }) else {
        return;
    };
    let SyntaxOperation::DecoratedRegistration {
        modules,
        constructor,
        provider,
        imported_decorator,
        category,
        ..
    } = &rule.operation
    else {
        return;
    };
    let (Some(receiver), Some(line)) = (candidate["receiver"].as_str(), candidate["line"].as_u64())
    else {
        return;
    };
    let line = json_usize(line);
    let confirmed = if *imported_decorator {
        candidate["callee"].as_str().is_some_and(|callee| {
            imported_constructor(facts, &module.id, callee, line, modules, constructor)
        })
    } else {
        confirmed_instance(facts, module, receiver, line, modules, constructor)
    };
    if !confirmed {
        return;
    }
    let registration_kind = match category {
        RegistrationCategory::Tool => "tool_registration",
        RegistrationCategory::CliCommand => "cli_command_registration",
        RegistrationCategory::EventHandler => "event_handler_registration",
    };
    let name_status = candidate["name_status"].as_str().unwrap_or("dynamic");
    let advertised_name = match name_status {
        "explicit" => candidate["name"].as_str(),
        "default" => Some(function.name.as_str()),
        _ => None,
    };
    let name = advertised_name
        .map(str::to_owned)
        .unwrap_or_else(|| format!("tool@{line}"));
    let id_prefix = if registration_kind == "tool_registration" {
        "tool-registration"
    } else {
        registration_kind
    };
    let id =
        crate::models::NodeId::new(id_prefix, &function.path, line, &function.name).to_string();
    let Some(registration_kind_tag) = crate::models::tags::NodeKind::parse(registration_kind)
    else {
        return;
    };
    if !seen_ids.insert(id.clone()) {
        return;
    }
    facts.push_deferred_node(Node {
        native_semantic: None,
        id: id.clone(),
        kind: registration_kind_tag,
        name: name.clone(),
        qualname: format!("{}.tool.{name}", module.qualname),
        path: function.path.clone(),
        line,
        end_line: line,
        is_test: function.is_test,
        language: crate::models::tags::LanguageId::Python,
        generated: false,
        details: json!({"framework":provider,"pack":rule.pack,"rule":rule.id,"receiver":receiver,"advertised_name":advertised_name,"name_status":name_status,"handler":function.id,"value_flow":crate::semantic::types::model::ValueFlowFacts { framework: Some(Box::new(crate::semantic::types::model::FrameworkScopeFacts { facts: vec![crate::semantic::types::model::FrameworkFact::RuleOrigin(crate::semantic::types::framework_facts::ExtractionRuleOrigin { pack: rule.pack.clone(), rule: rule.id.to_string() })], ..Default::default() })), ..Default::default() }}),
    });
    facts.push_edge(Edge {
        src: module.id.clone(),
        dst: id.clone(),
        kind: "contains".into(),
        path: function.path.clone(),
        line,
        evidence: "configured registration decorator".into(),
        confidence: "exact".into(),
    });
    facts.push_edge(Edge {
        src: id,
        dst: function.id.clone(),
        kind: "handles".into(),
        path: function.path.clone(),
        line,
        evidence: "decorated function".into(),
        confidence: "exact".into(),
    });
}

fn registrations_with_rules(facts: &mut Facts, rules: &[SyntaxRule]) {
    let Some(module) = facts
        .nodes
        .iter()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module)
        .cloned()
    else {
        return;
    };
    let functions: Vec<_> = facts
        .nodes
        .iter()
        .filter(|node| {
            matches!(
                node.kind,
                crate::models::tags::NodeKind::Function
                    | crate::models::tags::NodeKind::Method
                    | crate::models::tags::NodeKind::Property
            ) && node
                .detail_entry(crate::models::details::NodeDetailKey::DECORATED_REGISTRATIONS)
                .is_array()
        })
        .cloned()
        .collect();
    let mut seen_ids: std::collections::HashSet<String> =
        facts.nodes.iter().map(|node| node.id.clone()).collect();
    for function in functions {
        let Some(candidates) = function
            .detail_entry(crate::models::details::NodeDetailKey::DECORATED_REGISTRATIONS)
            .as_array()
        else {
            continue;
        };
        for candidate in candidates {
            register_decorated_candidate(
                facts,
                &module,
                &function,
                candidate,
                rules,
                &mut seen_ids,
            );
        }
    }
}
