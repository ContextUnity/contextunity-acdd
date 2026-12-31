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

struct ParsedCallee<'t, 'a> {
    receiver: &'a str,
    terminal: &'a str,
    is_dotted: bool,
    arguments: Option<tree_sitter::Node<'t>>,
}

fn decorator_callee_and_args<'t, 'a>(
    decorator: tree_sitter::Node<'t>,
    source: &'a str,
) -> Option<ParsedCallee<'t, 'a>> {
    let expression = decorator.named_child(0)?;
    let (callee, arguments) = if expression.kind() == "call" {
        (
            expression.child_by_field_name("function")?,
            expression.child_by_field_name("arguments"),
        )
    } else {
        (expression, None)
    };
    let callee_text = text(callee, source);
    let (receiver, terminal, is_dotted) = match callee.kind() {
        "attribute" => {
            let object = text(callee.child_by_field_name("object")?, source).trim();
            let attr = text(callee.child_by_field_name("attribute")?, source).trim();
            (object, attr, true)
        }
        "identifier" => {
            let ident = callee_text.trim();
            (ident, ident, false)
        }
        _ => return None,
    };
    (!callee_text.is_empty() && !terminal.is_empty()).then_some(ParsedCallee {
        receiver,
        terminal,
        is_dotted,
        arguments,
    })
}

fn match_decorator_receiver<'a>(
    parsed: &ParsedCallee<'_, 'a>,
    member: &str,
    imported_decorator: bool,
) -> Option<&'a str> {
    let receiver = if imported_decorator {
        if parsed.is_dotted && parsed.terminal != member {
            return None;
        }
        parsed.receiver.split('.').next()?
    } else {
        if !parsed.is_dotted || parsed.terminal != member {
            return None;
        }
        parsed.receiver
    };
    (!receiver.is_empty()
        && receiver
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_'))
    .then_some(receiver)
}

fn extract_decorator_candidate(
    ctx: &SyntaxContext<'_, '_>,
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    decorator: tree_sitter::Node<'_>,
    parsed: &ParsedCallee<'_, '_>,
    facts: &Facts,
) -> Option<serde_json::Value> {
    let SyntaxOperation::DecoratedRegistration {
        modules,
        constructor,
        member,
        name_keyword,
        imported_decorator,
        ..
    } = &rule.operation
    else {
        return None;
    };
    let receiver = match_decorator_receiver(parsed, member, *imported_decorator)?;
    let callee = if parsed.is_dotted {
        format!("{}.{}", parsed.receiver, parsed.terminal)
    } else {
        parsed.terminal.to_owned()
    };
    let line = decorator.start_position().row + ctx.offset + 1;
    if *imported_decorator {
        let module_id = facts
            .nodes
            .iter()
            .find(|n| n.kind == crate::models::tags::NodeKind::Module)
            .map(|n| n.id.as_str())?;
        if !imported_constructor(facts, module_id, &callee, line, modules, constructor) {
            return None;
        }
    }
    if !decorator_binds_at_module(decorator, ctx.source, receiver) {
        return None;
    }
    let (name, name_status) = decorator_name_argument(parsed.arguments, ctx.source, name_keyword);
    Some(json!({
        "pack": rule.pack,
        "rule": rule.id,
        "receiver": receiver,
        "callee": callee,
        "line": line,
        "name": name,
        "name_status": name_status,
    }))
}

pub(super) fn decorator_candidates(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if ctx.node.kind() != "function_definition" {
        return;
    }
    let syntax = ctx.syntax.expect("Python syntax spec");
    let parsed: Vec<_> = declarations::decorators(ctx.node, syntax)
        .into_iter()
        .filter_map(|decorator| {
            let callee = decorator_callee_and_args(decorator, ctx.source)?;
            Some((decorator, callee))
        })
        .collect();
    if parsed.is_empty() {
        return;
    }
    let mut candidates = Vec::new();
    syntax_operations::for_each_decorated_registration_rule(|rule| {
        for (decorator, callee) in &parsed {
            if let Some(candidate) =
                extract_decorator_candidate(ctx, rule, *decorator, callee, facts)
            {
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
                (modules.contains(&reference.expression)
                    && reference.module.as_deref() == Some(reference.expression.as_str()))
                    || reference.module.as_deref().is_some_and(|module| {
                        modules.iter().any(|m| {
                            m.strip_prefix(module)
                                .and_then(|rest| rest.strip_prefix('.'))
                                == Some(reference.expression.as_str())
                        })
                    })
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
        in_loop: false,
    });
    facts.push_edge(Edge {
        src: id,
        dst: function.id.clone(),
        kind: "handles".into(),
        path: function.path.clone(),
        line,
        evidence: "decorated function".into(),
        confidence: "exact".into(),
        in_loop: false,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decorator_prefilter_matrix_alias_whitespace_and_unrelated_bare() {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_python::LANGUAGE.into())
            .expect("python grammar");
        let rule = SyntaxRule {
            id: acdd_core::contracts::ids::RuleId::new("command").expect("rule id"),
            pack: "click".into(),
            language: "python".into(),
            display: crate::languages::manifests::syntax::SyntaxDisplay::default(),
            package_family: None,
            activation: Vec::new(),
            operation: SyntaxOperation::DecoratedRegistration {
                modules: vec!["click".into()],
                constructor: "command".into(),
                member: "command".into(),
                name_keyword: "name".into(),
                provider: "click".into(),
                imported_decorator: true,
                category: RegistrationCategory::CliCommand,
            },
        };
        let make_module = |events: serde_json::Value| Node {
            id: "py:m".into(),
            kind: crate::models::tags::NodeKind::Module,
            name: "app".into(),
            qualname: "app".into(),
            path: "app.py".into(),
            line: 1,
            end_line: 10,
            is_test: false,
            language: crate::models::tags::LanguageId::Python,
            generated: false,
            details: json!({ crate::models::details::NodeDetailKey::ASSIGNMENT_EVENTS: events }),
            native_semantic: None,
        };
        let cases = [
            (
                "unrelated_bare",
                "def my_dec(f): return f\n@property\n@my_dec\ndef target(): pass\n",
                vec![make_module(json!([]))],
                vec![],
                None,
            ),
            (
                "direct_alias",
                "from click import command as cmd\n@cmd\ndef target(): pass\n",
                vec![make_module(json!([]))],
                vec![crate::models::Reference {
                    source: "py:m".into(),
                    expression: "command".into(),
                    module: Some("click".into()),
                    alias: Some("cmd".into()),
                    kind: "imports".into(),
                    line: 1,
                    column: 0,
                    dynamic: false,
                    receiver_hint: None,
                    in_loop: false,
                }],
                Some("cmd"),
            ),
            (
                "shadowed_alias",
                "from click import command as cmd\ncmd = my_dec\n@cmd\ndef target(): pass\n",
                vec![make_module(
                    json!([{ "name": "cmd", "callee": "my_dec", "line": 2 }]),
                )],
                vec![crate::models::Reference {
                    source: "py:m".into(),
                    expression: "command".into(),
                    module: Some("click".into()),
                    alias: Some("cmd".into()),
                    kind: "imports".into(),
                    line: 1,
                    column: 0,
                    dynamic: false,
                    receiver_hint: None,
                    in_loop: false,
                }],
                None,
            ),
            (
                "attribute_whitespace",
                "import click as cli\n@cli . command()\ndef target(): pass\n",
                vec![make_module(json!([]))],
                vec![crate::models::Reference {
                    source: "py:m".into(),
                    expression: "click".into(),
                    module: Some("click".into()),
                    alias: Some("cli".into()),
                    kind: "imports".into(),
                    line: 1,
                    column: 0,
                    dynamic: false,
                    receiver_hint: None,
                    in_loop: false,
                }],
                Some("cli.command"),
            ),
            (
                "attribute_from_import",
                "from click import sub as cli\n@cli.command()\ndef target(): pass\n",
                vec![make_module(json!([]))],
                vec![crate::models::Reference {
                    source: "py:m".into(),
                    expression: "sub".into(),
                    module: Some("click".into()),
                    alias: Some("cli".into()),
                    kind: "imports".into(),
                    line: 1,
                    column: 0,
                    dynamic: false,
                    receiver_hint: None,
                    in_loop: false,
                }],
                None,
            ),
            (
                "attribute_from_module_shadowed",
                "from django.contrib import admin\nadmin = object()\n@admin.action(description='no')\ndef mark_active(m, r, q): pass\n",
                vec![make_module(
                    json!([{ "name": "admin", "callee": "object", "line": 2 }]),
                )],
                vec![crate::models::Reference {
                    source: "py:m".into(),
                    expression: "admin".into(),
                    module: Some("django.contrib".into()),
                    alias: Some("admin".into()),
                    kind: "imports".into(),
                    line: 1,
                    column: 0,
                    dynamic: false,
                    receiver_hint: None,
                    in_loop: false,
                }],
                None,
            ),
            (
                "admin_action_from_module",
                "from django.contrib import admin\n@admin.action(description='ok')\ndef mark_active(m, r, q): pass\n",
                vec![make_module(json!([]))],
                vec![crate::models::Reference {
                    source: "py:m".into(),
                    expression: "admin".into(),
                    module: Some("django.contrib".into()),
                    alias: Some("admin".into()),
                    kind: "imports".into(),
                    line: 1,
                    column: 0,
                    dynamic: false,
                    receiver_hint: None,
                    in_loop: false,
                }],
                Some("admin.action"),
            ),
            (
                "admin_action_aliased",
                "import django.contrib.admin as a\n@a.action()\ndef mark_active(m, r, q): pass\n",
                vec![make_module(json!([]))],
                vec![crate::models::Reference {
                    source: "py:m".into(),
                    expression: "django.contrib.admin".into(),
                    module: Some("django.contrib.admin".into()),
                    alias: Some("a".into()),
                    kind: "imports".into(),
                    line: 1,
                    column: 0,
                    dynamic: false,
                    receiver_hint: None,
                    in_loop: false,
                }],
                Some("a.action"),
            ),
        ];
        let mut admin_rule = rule.clone();
        admin_rule.operation = SyntaxOperation::DecoratedRegistration {
            modules: vec!["django.contrib.admin".into()],
            constructor: "action".into(),
            member: "action".into(),
            name_keyword: "description".into(),
            provider: "django.contrib.admin".into(),
            imported_decorator: true,
            category: RegistrationCategory::CliCommand,
        };
        let file_state = crate::languages::types::LanguageFileState::default();
        for (label, source, nodes, references, expected_callee) in cases {
            let is_admin =
                label.starts_with("admin_action_") || label == "attribute_from_module_shadowed";
            let active_rule = if is_admin { &admin_rule } else { &rule };
            let tree = parser.parse(source, None).expect("parse python");
            let root = tree.root_node();
            let mut cursor = root.walk();
            let decorated = root
                .named_children(&mut cursor)
                .find(|n| n.kind() == "decorated_definition")
                .expect("decorated_definition");
            let mut dc = decorated.walk();
            let mut got = Vec::new();
            let facts = Facts {
                nodes,
                references,
                ..Default::default()
            };
            let ctx = SyntaxContext::new(decorated, source, "py:target", 0, &file_state);
            for dec in decorated.named_children(&mut dc) {
                if dec.kind() != "decorator" {
                    continue;
                }
                if let Some(parsed) = decorator_callee_and_args(dec, source) {
                    if let Some(cand) =
                        extract_decorator_candidate(&ctx, active_rule, dec, &parsed, &facts)
                    {
                        let callee = cand["callee"].as_str().unwrap_or_default().to_owned();
                        let line = json_usize(cand["line"].as_u64().unwrap_or(0));
                        if label == "attribute_whitespace" {
                            assert!(
                                imported_constructor(
                                    &facts,
                                    "py:m",
                                    &callee,
                                    line,
                                    &["click".into()],
                                    "command",
                                ),
                                "normalized attribute-whitespace callee must pass imported_constructor"
                            );
                        } else if is_admin {
                            assert!(
                                imported_constructor(
                                    &facts,
                                    "py:m",
                                    &callee,
                                    line,
                                    &["django.contrib.admin".into()],
                                    "action",
                                ),
                                "positive {label} callee must pass imported_constructor"
                            );
                        }
                        got.push(callee);
                    }
                }
            }
            let expected: Vec<String> = expected_callee.into_iter().map(str::to_owned).collect();
            assert_eq!(got, expected, "case {label}");
        }
    }
}
