//! TypeScript/JavaScript import, `require`, and default-export extraction, with the per-file facts
//! prepared for the calls and fields that consume them.

use super::commonjs::{
    collect_require_bindings, require_is_shadowed, required_module, stable_module_binding,
};
use super::dom::scope_collection::{collect_scope_facts, has_type_import_modifier};
use super::projections::static_member_callee;
use super::prototypes::has_static_child;
use super::{scope_facts, value_flow};
use crate::ast::syntax::{field, text, Syntax};
use crate::languages::context::FileContext;
use crate::languages::types::SyntaxContext;
use crate::models::{Facts, ReceiverHint};

fn import_clause_names(
    node: Syntax<'_>,
    source: &str,
    values: &mut Vec<(String, Option<String>, bool)>,
) {
    match node.kind() {
        "import_specifier" => {
            let name = field(node, source, "name").unwrap_or_else(|| text(node, source));
            values.push((
                name.into(),
                field(node, source, "alias")
                    .map(str::to_owned)
                    .or_else(|| Some(name.into())),
                has_type_import_modifier(node),
            ));
        }
        "namespace_import" => {
            if let Some(n) = node.named_child(0) {
                values.push(("*".into(), Some(text(n, source).into()), false));
            }
        }
        "identifier" => values.push(("default".into(), Some(text(node, source).into()), false)),
        _ => {
            let mut c = node.walk();
            for n in node.named_children(&mut c) {
                import_clause_names(n, source, values);
            }
        }
    }
}

pub(super) fn extract_import_statement(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    let (node, source) = (ctx.node, ctx.source);
    let before = facts.references.len();
    let module = field(node, source, "source").map(|s| s.trim_matches(['\'', '"']).to_owned());
    let mut names = Vec::new();
    let mut type_only_aliases = Vec::new();
    let mut c = node.walk();
    for n in node.named_children(&mut c) {
        if n.kind() == "import_clause" {
            import_clause_names(n, source, &mut names);
        }
    }
    if names.is_empty() {
        ctx.import(facts, "*".into(), None, module);
    } else {
        for (index, (name, alias, type_only)) in names.into_iter().enumerate() {
            ctx.import(facts, name, alias, module.clone());
            if type_only {
                type_only_aliases.push(before + index);
            }
        }
    }
    let statement_type_only = has_type_import_modifier(node);
    for (index, reference) in facts.references.iter_mut().enumerate().skip(before) {
        if statement_type_only || type_only_aliases.contains(&index) {
            reference.set_receiver_hint(ReceiverHint::TypeOnlyImport);
        }
    }
}

pub(super) fn extract_require_declarator(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    let (node, source) = (ctx.node, ctx.source);
    if !stable_module_binding(node, source) {
        return;
    }
    let Some(module) = node
        .child_by_field_name("value")
        .and_then(|value| required_module(value, source))
    else {
        return;
    };
    if require_is_shadowed(ctx) {
        return;
    }
    let mut imports = Vec::new();
    match node.child_by_field_name("name") {
        Some(pattern) if pattern.kind() == "identifier" => {
            ctx.import(
                facts,
                "*".into(),
                Some(text(pattern, source).into()),
                Some(module),
            );
            return;
        }
        Some(pattern) => collect_require_bindings(pattern, source, &mut imports),
        None => {}
    }
    if imports.is_empty() {
        ctx.import(facts, module.clone(), None, Some(module));
        return;
    }
    for (name, alias) in imports {
        ctx.import(facts, name, alias, Some(module.clone()));
    }
}

pub(super) fn normalize_dynamic_call_reference(
    javascript: bool,
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    reference_count: usize,
) {
    if let Some(reference) = facts
        .references
        .get_mut(reference_count)
        .filter(|reference| {
            reference.dynamic
                && reference.source == ctx.owner
                && reference.kind == "calls"
                && reference.line == ctx.line()
        })
    {
        if let Some(function) = ctx.node.child_by_field_name("function") {
            if let Some(expression) = static_member_callee(function, ctx.source) {
                // Retain the existing direct JavaScript literal/optional
                // normalization; newly admitted nested paths keep raw identity.
                if javascript
                    && function
                        .child_by_field_name("object")
                        .is_some_and(|object| object.kind() == "identifier")
                    && (function.kind() == "subscript_expression"
                        || (function.child_by_field_name("optional_chain").is_some()
                            && expression.rsplit_once('.').is_some_and(|(_, member)| {
                                member.bytes().all(|byte| {
                                    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$')
                                })
                            })))
                {
                    reference.expression = expression;
                }
                reference.dynamic = false;
            }
        }
    }
    if let Some(function) = ctx
        .node
        .child_by_field_name("function")
        .filter(|function| function.kind() == "member_expression")
    {
        if let Some(reference) = facts.references.last_mut() {
            reference.set_receiver_hint(value_flow::expressions::computed_member_hint(
                function, ctx.source, ctx.offset, false,
            ));
        }
    }
}

pub(super) fn mark_static_ts_field(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if !matches!(
        ctx.node.kind(),
        "public_field_definition" | "field_definition"
    ) || !has_static_child(ctx.node)
    {
        return;
    }
    if let (Some(owner), Some(name)) = (
        facts.nodes.iter().find(|node| node.id == ctx.owner),
        ctx.node
            .child_by_field_name("name")
            .map(|name| text(name, ctx.source)),
    ) {
        let qualname = format!("{}.{}", owner.qualname, name);
        let path = owner.path.clone();
        if let Some(field) = facts.nodes.iter_mut().find(|node| {
            node.path == path
                && node.kind == crate::models::tags::NodeKind::Field
                && node.qualname == qualname
        }) {
            field.set_detail(
                crate::models::details::NodeDetailKey::IS_STATIC,
                serde_json::json!(true),
            );
        }
    }
}

pub(super) fn collect_prepare_scope_facts(
    root: Syntax<'_>,
    source: &str,
    javascript: bool,
    file: &mut FileContext,
) {
    let scope_fact_needs = scope_facts::classify_scope_fact_needs(root, source, javascript);
    let needs_dom_scope_facts = scope_fact_needs.dom_scope_facts;
    let needs_array_callback_scope_facts =
        !javascript && scope_fact_needs.array_callback_scope_facts;
    let needs_dom_array_receiver_facts =
        needs_array_callback_scope_facts && scope_fact_needs.dom_array_receiver_facts;
    let needs_full_scope_facts = needs_dom_scope_facts
        || needs_dom_array_receiver_facts
        || scope_fact_needs.commonjs_scope_facts;
    if needs_full_scope_facts {
        collect_scope_facts(root, source, file, !javascript);
    }
    let needs_partial_scope_facts = (javascript
        && (needs_dom_scope_facts || needs_array_callback_scope_facts))
        || (!needs_full_scope_facts
            && needs_array_callback_scope_facts
            && !needs_dom_array_receiver_facts);
    if needs_partial_scope_facts {
        scope_facts::collect_array_callback_scope_facts(root, source, file);
    }
}

fn collect_clause_default_exports(clause: Syntax<'_>, source: &str, file: &mut FileContext) {
    let mut spec_cursor = clause.walk();
    for specifier in clause.named_children(&mut spec_cursor) {
        if field(specifier, source, "alias") == Some("default") {
            if let Some(name) = field(specifier, source, "name") {
                file.state
                    .typescript_mut()
                    .default_exports
                    .insert(name.into());
            }
        }
    }
}

pub(super) fn collect_default_exports(root: Syntax<'_>, source: &str, file: &mut FileContext) {
    let mut c = root.walk();
    for node in root
        .named_children(&mut c)
        .filter(|n| n.kind() == "export_statement" && n.child_by_field_name("source").is_none())
    {
        if text(node, source)
            .trim_start()
            .starts_with("export default")
        {
            if let Some(value) = node
                .child_by_field_name("value")
                .filter(|n| n.kind() == "identifier")
            {
                file.state
                    .typescript_mut()
                    .default_exports
                    .insert(text(value, source).into());
            }
        }
        let mut clause_cursor = node.walk();
        for clause in node
            .named_children(&mut clause_cursor)
            .filter(|n| n.kind() == "export_clause")
        {
            collect_clause_default_exports(clause, source, file);
        }
    }
}
