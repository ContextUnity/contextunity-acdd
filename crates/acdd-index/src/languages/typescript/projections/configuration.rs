use crate::ast::syntax::{text, Syntax};
use crate::languages::context::LanguageContext;
use crate::languages::manifests;
use crate::languages::types::SyntaxContext;
use crate::models::Facts;
use crate::semantic::ValueFlowFacts;
use std::collections::HashMap;

fn is_export_default_config_call(node: Syntax<'_>, source: &str, config_callee: &str) -> bool {
    node.kind() == "call_expression"
        && node.parent().is_some_and(|parent| {
            parent.kind() == "export_statement"
                && text(parent, source)
                    .trim_start()
                    .starts_with("export default")
        })
        && node
            .child_by_field_name("function")
            .is_some_and(|callee| text(callee, source) == config_callee)
}

fn export_default_config_object<'tree>(
    node: Syntax<'tree>,
    source: &str,
    config_callee: &str,
) -> Option<Option<Syntax<'tree>>> {
    if !is_export_default_config_call(node, source, config_callee) {
        return None;
    }
    let Some(args) = node.child_by_field_name("arguments") else {
        return Some(None);
    };
    let mut cursor = args.walk();
    let mut values = args.named_children(&mut cursor);
    let config = values
        .next()
        .filter(|value| value.kind() == "object")
        .filter(|_| values.next().is_none());
    Some(config)
}

fn scan_config_object_pairs<'tree>(
    config: Syntax<'tree>,
    mut visit: impl FnMut(Syntax<'tree>) -> bool,
) -> bool {
    for pair in config.named_children(&mut config.walk()) {
        if pair.kind() == "comment" {
            continue;
        }
        if pair.kind() != "pair" || !visit(pair) {
            return false;
        }
    }
    true
}

pub(super) fn configuration_module_declared(
    node: Syntax<'_>,
    source: &str,
    config_callee: &str,
    modules_key: &str,
    module_name: &str,
) -> bool {
    let Some(Some(config)) = export_default_config_object(node, source, config_callee) else {
        return false;
    };
    let mut modules = None;
    if !scan_config_object_pairs(config, |pair| {
        if pair
            .child_by_field_name("key")
            .is_some_and(|key| text(key, source) == modules_key)
        {
            if modules.is_some() {
                return false;
            }
            modules = pair
                .child_by_field_name("value")
                .filter(|value| value.kind() == "array");
            if modules.is_none() {
                return false;
            }
        }
        true
    }) {
        return false;
    }
    let Some(modules) = modules else {
        return false;
    };
    let mut found = false;
    for item in modules.named_children(&mut modules.walk()) {
        if item.kind() != "string" || text(item, source).contains('\\') {
            return false;
        }
        found |= text(item, source).trim_matches(['\'', '"']) == module_name;
    }
    found
}

pub(super) fn configuration_components_enabled(
    node: Syntax<'_>,
    source: &str,
    config_callee: &str,
    enabled_key: &str,
) -> Option<bool> {
    let config = match export_default_config_object(node, source, config_callee)? {
        Some(config) => config,
        None => return Some(false),
    };
    let mut enabled = true;
    let mut seen = false;
    let valid = scan_config_object_pairs(config, |pair| {
        let Some(key) = pair.child_by_field_name("key") else {
            return false;
        };
        let name = match key.kind() {
            "property_identifier" => text(key, source),
            "string" => text(key, source).trim_matches(['\'', '"']),
            _ => return false,
        };
        if name != enabled_key {
            return true;
        }
        if seen {
            return false;
        }
        seen = true;
        enabled = pair
            .child_by_field_name("value")
            .is_some_and(|value| text(value, source) == "true");
        true
    });
    Some(valid && enabled)
}

fn configuration_callable_imports(
    node: Syntax<'_>,
    source: &str,
    config_callee: &str,
    descriptor: &manifests::syntax::CallableImports,
) -> Option<crate::semantic::CallableImportConfiguration> {
    fn property<'tree>(
        object: Syntax<'tree>,
        source: &str,
        wanted: &str,
    ) -> Option<Option<Syntax<'tree>>> {
        if object.kind() != "object" || object.has_error() {
            return None;
        }
        let mut seen = std::collections::HashSet::new();
        let mut found = None;
        for pair in object.named_children(&mut object.walk()) {
            if pair.kind() == "comment" {
                continue;
            }
            if pair.kind() != "pair" {
                return None;
            }
            let key = pair.child_by_field_name("key")?;
            let raw = text(key, source);
            let name = match key.kind() {
                "property_identifier" => raw,
                "string" if !raw.contains('\\') => {
                    let quote = raw.as_bytes().first().copied()?;
                    if !matches!(quote, b'\'' | b'"')
                        || raw.as_bytes().last().copied() != Some(quote)
                    {
                        return None;
                    }
                    raw.get(1..raw.len().checked_sub(1)?)?
                }
                _ => return None,
            };
            if !seen.insert(name) {
                return None;
            }
            let value = pair.child_by_field_name("value")?;
            if name == wanted {
                found = Some(value);
            }
        }
        Some(found)
    }

    fn path<'tree>(
        object: Syntax<'tree>,
        source: &str,
        key: &str,
    ) -> Option<Option<Syntax<'tree>>> {
        let mut current = Some(object);
        for segment in key.split('.') {
            current = match current {
                Some(object) => property(object, source, segment)?,
                None => return Some(None),
            };
        }
        Some(current)
    }

    fn flag(object: Syntax<'_>, source: &str, key: &str) -> Option<bool> {
        match property(object, source, key)? {
            None => Some(true),
            Some(value) => match value.kind() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            },
        }
    }

    if !is_export_default_config_call(node, source, config_callee) || node.has_error() {
        return None;
    }
    let arguments = node.child_by_field_name("arguments")?;
    let mut cursor = arguments.walk();
    let mut values = arguments
        .named_children(&mut cursor)
        .filter(|value| value.kind() != "comment");
    let config = values.next()?;
    if values.next().is_some() {
        return None;
    }
    // Even absent options require a fully static direct property boundary.
    property(config, source, &descriptor.options_key)?;
    for unsupported in &descriptor.unsupported_keys {
        if path(config, source, unsupported)?.is_some() {
            return None;
        }
    }
    let (enabled, scan) = match property(config, source, &descriptor.options_key)? {
        None => (true, true),
        Some(options) => (
            flag(options, source, &descriptor.enabled_key)?,
            flag(options, source, &descriptor.scan_key)?,
        ),
    };
    Some(crate::semantic::CallableImportConfiguration { enabled, scan })
}

pub(in super::super) fn extract_configuration(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    rules: &LanguageContext,
    projections: &mut HashMap<String, ValueFlowFacts>,
) {
    let Some(module) = facts
        .nodes
        .iter_mut()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module)
    else {
        return;
    };
    for rule in &rules.syntax_rules {
        let Some(fact) = manifests::semantic::rule_operations::execute_configuration_rule(
            rule,
            &module.path,
            |callee, key| configuration_components_enabled(ctx.node, ctx.source, callee, key),
            |callee, key, name| {
                configuration_module_declared(ctx.node, ctx.source, callee, key, name)
            },
            |callee, descriptor| {
                configuration_callable_imports(ctx.node, ctx.source, callee, descriptor)
            },
        ) else {
            continue;
        };
        projections
            .entry(module.id.clone())
            .or_default()
            .push_component_configuration(fact);
    }
}
