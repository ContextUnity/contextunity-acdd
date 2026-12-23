use super::macros::tokens::{macro_transcription_references, unquote_rust_string};
use super::patterns::collect_use;
use super::visibility::DeclaredVisibility;
use super::{cli_registration, macros, registrations, value_flow, visibility};
use crate::ast::relations;
use crate::ast::syntax::{field, text, Syntax};
use crate::languages::types::SyntaxContext;
use crate::models::Facts;

pub(super) fn rust_method_owner(node: Syntax<'_>) -> Option<Syntax<'_>> {
    let mut parent = node.parent();
    while let Some(ancestor) = parent {
        match ancestor.kind() {
            "declaration_list" => parent = ancestor.parent(),
            "impl_item" | "trait_item" => return Some(ancestor),
            _ => return None,
        }
    }
    None
}

/// The `#[path = "..."]` literal of an out-of-line `mod` (`Some(None)` without one); `None` when
/// another attribute (`cfg_attr`, a macro) could change where the module is, or the literal is
/// not a single static relative path the linker can resolve. Lint, doc, and `cfg` attributes
/// keep the binding; the linker decides from the persisted `cfg` predicates whether it exists.
pub(super) fn static_module_path(node: Syntax<'_>, source: &str) -> Option<Option<String>> {
    let mut path = None;
    for attribute in attribute_items(node) {
        let attribute = attribute.named_child(0)?;
        match text(attribute.named_child(0)?, source) {
            "path" if path.is_none() => {}
            "allow" | "warn" | "deny" | "forbid" | "expect" | "doc" | "cfg" => continue,
            _ => return None,
        }
        let value = unquote_rust_string(attribute.child_by_field_name("value")?, source)?;
        if value.is_empty() || value.starts_with(['/', '\\']) || value.contains(['\0', ':']) {
            return None;
        }
        path = Some(value);
    }
    Some(path)
}

fn is_proven_bound(bound: &str) -> bool {
    bound.split('+').map(str::trim).all(|part| {
        part.is_empty()
            || part.starts_with('\'')
            || matches!(part, "Sized" | "Send" | "Sync" | "Unpin")
            || part.starts_with("Fn(")
            || part.starts_with("FnMut(")
            || part.starts_with("FnOnce(")
    })
}

fn is_conversion_bound(bound: &str) -> bool {
    is_proven_bound(bound)
        || bound.split('+').map(str::trim).all(|part| {
            let clean = part.split('<').next().unwrap_or(part).trim();
            is_proven_bound(part)
                || matches!(
                    clean.rsplit("::").next().unwrap_or(clean),
                    "Into" | "AsRef" | "Borrow" | "ToString" | "Display" | "Debug"
                )
        })
}

fn has_unproven_bounds_with(node: Syntax<'_>, source: &str, check: fn(&str) -> bool) -> bool {
    node.named_children(&mut node.walk()).any(|child| {
        child.kind() == "where_clause"
            && child.named_children(&mut child.walk()).any(|predicate| {
                let raw = text(predicate, source).trim_start();
                !raw.starts_with('\'') && !raw.split_once(':').is_some_and(|(_, rhs)| check(rhs))
            })
    }) || node
        .child_by_field_name("type_parameters")
        .is_some_and(|parameters| {
            parameters
                .named_children(&mut parameters.walk())
                .any(|parameter| {
                    let raw = text(parameter, source).trim_start();
                    !matches!(parameter.kind(), "lifetime" | "lifetime_parameter")
                        && !raw.starts_with('\'')
                        && (raw.contains('=')
                            || raw.split_once(':').is_some_and(|(_, rhs)| !check(rhs)))
                })
        })
}

fn has_unproven_bounds(node: Syntax<'_>, source: &str) -> bool {
    has_unproven_bounds_with(node, source, is_proven_bound)
}

fn has_shadowing_path_item(node: Syntax<'_>, source: &str) -> bool {
    let mut scope = node.parent();
    while let Some(parent) = scope {
        if parent.named_children(&mut parent.walk()).any(|child| {
            matches!(
                child.kind(),
                "struct_item" | "enum_item" | "type_item" | "trait_item" | "mod_item"
            ) && child
                .child_by_field_name("name")
                .is_some_and(|name| matches!(text(name, source), "Path" | "AsRef" | "std"))
        }) {
            return true;
        }
        scope = parent.parent();
    }
    false
}

fn path_reference_parameters(node: Syntax<'_>, source: &str, facts: &Facts) -> bool {
    if node
        .named_children(&mut node.walk())
        .any(|child| child.kind() == "where_clause")
    {
        return false;
    }
    let Some(parameters) = node.child_by_field_name("type_parameters") else {
        return false;
    };
    let mut bounded = false;
    for parameter in parameters.named_children(&mut parameters.walk()) {
        let raw: String = text(parameter, source)
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if raw.contains('=') {
            return false;
        }
        if let Some((_, bound)) = raw.split_once(':') {
            if bound != "AsRef<Path>" {
                return false;
            }
            bounded = true;
        }
    }
    if !bounded
        || !facts.references.iter().any(|reference| {
            reference.kind == "imports"
                && reference.alias.as_deref() == Some("Path")
                && reference.module.as_deref() == Some("std::path::Path")
        })
    {
        return false;
    }
    if facts.references.iter().any(|reference| {
        reference.kind == "imports"
            && match reference.alias.as_deref() {
                Some("AsRef") => reference.module.as_deref() != Some("std::convert::AsRef"),
                Some("Path") => reference.module.as_deref() != Some("std::path::Path"),
                _ => false,
            }
    }) {
        return false;
    }
    !has_shadowing_path_item(node, source)
}

fn uniform_generic_impl(node: Syntax<'_>, source: &str) -> bool {
    let Some(receiver) = node.child_by_field_name("type") else {
        return false;
    };
    if receiver.kind() != "generic_type" || has_unproven_bounds(node, source) {
        return false;
    }
    let Some(arguments) = receiver.child_by_field_name("type_arguments") else {
        return false;
    };
    let is_lifetime = |n: Syntax<'_>| {
        matches!(n.kind(), "lifetime" | "lifetime_parameter")
            || text(n, source).trim_start().starts_with('\'')
    };
    let mut names: Vec<_> = node
        .child_by_field_name("type_parameters")
        .map(|parameters| {
            parameters
                .named_children(&mut parameters.walk())
                .filter(|parameter| !is_lifetime(*parameter))
                .map(|parameter| text(parameter, source))
                .collect()
        })
        .unwrap_or_default();
    if names.iter().any(|name| {
        !name.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
            || !name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    }) {
        return false;
    }
    let mut saw_any_arg = false;
    for argument in arguments.named_children(&mut arguments.walk()) {
        saw_any_arg = true;
        if is_lifetime(argument) {
            continue;
        }
        if argument.kind() != "type_identifier" {
            return false;
        }
        let Some(index) = names
            .iter()
            .position(|name| *name == text(argument, source))
        else {
            return false;
        };
        names.swap_remove(index);
    }
    saw_any_arg && names.is_empty()
}

fn has_non_lifetime_type_params(node: Syntax<'_>, source: &str) -> bool {
    node.child_by_field_name("type_parameters")
        .is_some_and(|params| {
            let mut cursor = params.walk();
            let found = params.named_children(&mut cursor).any(|param| {
                !matches!(param.kind(), "lifetime" | "lifetime_parameter")
                    && !text(param, source).trim_start().starts_with('\'')
            });
            found
        })
}

pub(super) fn set_owner_flag(facts: &mut Facts, owner_id: &str, key: &str) {
    if let Some(owner) = facts.nodes.iter_mut().find(|node| node.id == owner_id) {
        *owner.detail_entry_mut(key) = serde_json::json!(true);
    }
}

pub(super) fn relate_mod_item(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if ctx.node.child_by_field_name("body").is_some() {
        set_owner_flag(
            facts,
            ctx.owner,
            crate::models::details::NodeDetailKey::INLINE_MODULE,
        );
        return;
    }
    let top_level = ctx
        .parent()
        .is_some_and(|parent| parent.kind() == "source_file");
    let in_inline_module = ctx.parent().is_some_and(|parent| {
        parent.kind() == "declaration_list"
            && parent
                .parent()
                .is_some_and(|module| module.kind() == "mod_item")
    });
    if !(top_level || in_inline_module) || ctx.node.has_error() {
        return;
    }
    let Some(path_attr) = static_module_path(ctx.node, ctx.source) else {
        return;
    };
    let Some(declaration) = facts
        .nodes
        .iter()
        .find(|node| node.id == ctx.owner)
        .cloned()
    else {
        return;
    };
    let Some(parent_id) = facts
        .edges
        .iter()
        .find(|edge| edge.kind == "contains" && edge.dst == declaration.id)
        .map(|edge| edge.src.clone())
    else {
        return;
    };
    if let Some(parent_node) = facts.nodes.iter_mut().find(|node| node.id == parent_id) {
        if let Some(scope) = visibility::DeclaredVisibility::of(ctx.node, ctx.source)
            .restricted_scope(&parent_node.qualname, &parent_node.path)
        {
            let mut exports = visibility::RestrictedExport::of_module(parent_node);
            exports.push(visibility::RestrictedExport {
                module: None,
                name: declaration.name.clone(),
                scope,
            });
            *parent_node
                .detail_entry_mut(crate::models::details::NodeDetailKey::RUST_RESTRICTED_EXPORTS) =
                serde_json::to_value(exports).expect("Rust export visibility serializes");
        }
    }
    // A `#[path]` binding stays `self::` (relative to its declaring module, also inline) and
    // carries the literal as its expression: the linker resolves it against the declaring
    // module's directory instead of the module layout.
    let root = top_level
        && path_attr.is_none()
        && (declaration.path.ends_with("/src/lib.rs")
            || declaration.path.ends_with("/src/main.rs")
            || matches!(declaration.path.as_str(), "src/lib.rs" | "src/main.rs"));
    let module = format!(
        "{}::{}",
        if root { "crate" } else { "self" },
        declaration.name
    );
    facts.push_reference(crate::models::Reference {
        source: parent_id,
        expression: path_attr.unwrap_or_else(|| module.clone()),
        kind: "imports".into(),
        line: ctx.line(),
        column: ctx.node.start_position().column,
        alias: Some(declaration.name),
        module: Some(module),
        dynamic: false,
        receiver_hint: None,
        in_loop: false,
    });
}

fn is_unproven_deref_impl(node: Syntax<'_>, source: &str, trait_name: &str) -> bool {
    let is_deref = matches!(
        trait_name.trim_start_matches("::"),
        "std::ops::Deref" | "core::ops::Deref"
    ) || !trait_name.contains("::");
    if !is_deref {
        return false;
    }
    let mut ancestor = Some(node);
    let mut attributed = false;
    while let Some(current) = ancestor {
        attributed |= current
            .prev_named_sibling()
            .is_some_and(|previous| previous.kind() == "attribute_item");
        ancestor = current.parent();
    }
    attributed || node.has_error() || has_unproven_bounds(node, source)
}

pub(super) fn relate_impl_item(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if let Some(owner) = facts.nodes.iter_mut().find(|node| node.id == ctx.owner) {
        *owner.detail_entry_mut(crate::models::details::NodeDetailKey::GENERIC_IMPL) =
            serde_json::json!(has_non_lifetime_type_params(ctx.node, ctx.source));
        if uniform_generic_impl(ctx.node, ctx.source) {
            owner.set_detail(
                crate::models::details::NodeDetailKey::UNIFORM_GENERIC_IMPL,
                serde_json::json!(true),
            );
        }
        if let Some(trait_name) = field(ctx.node, ctx.source, "trait") {
            owner.set_detail(
                crate::models::details::NodeDetailKey::IMPL_TRAIT,
                serde_json::json!(super::RUST_TYPE_SYNTAX.annotation(trait_name)),
            );
            if is_unproven_deref_impl(ctx.node, ctx.source, trait_name) {
                owner.set_detail(
                    crate::models::details::NodeDetailKey::DEREF_UNPROVEN,
                    serde_json::json!(true),
                );
            }
        }
        if let Some(receiver) = field(ctx.node, ctx.source, "type") {
            owner.set_detail(
                crate::models::details::NodeDetailKey::RECEIVER_TYPE,
                serde_json::json!(super::RUST_TYPE_SYNTAX.annotation(receiver)),
            );
        }
    }
    if let Some(tr) = ctx.node.child_by_field_name("trait") {
        let tr_text = relations::type_name(tr, ctx.source, super::grammar::RUST_SPEC.type_wrappers);
        let clean = tr_text.split('<').next().unwrap_or(tr_text).trim();
        relations::reference(facts, ctx.owner, clean, "implements", ctx.line());
    }
}

fn extract_function_type_references(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if let Some(parameters) = ctx.node.child_by_field_name("parameters") {
        let mut c = parameters.walk();
        for param in parameters.named_children(&mut c) {
            if let Some(ty) = param.child_by_field_name("type") {
                value_flow::type_references(facts, ctx.owner, ty, ctx.source, ctx.line());
            }
        }
    }
    if let Some(ret) = ctx.node.child_by_field_name("return_type") {
        value_flow::type_references(facts, ctx.owner, ret, ctx.source, ctx.line());
    }
}

pub(super) fn relate_function_item(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if ctx.node.kind() == "function_item" {
        registrations::emission::extract_attribute_registrations(ctx, facts);
        cli_registration::extract_dispatch_registrations(ctx, facts);
    }
    let unproven = has_unproven_bounds(ctx.node, ctx.source)
        && !path_reference_parameters(ctx.node, ctx.source, facts);
    let conversion_bounds_only =
        unproven && !has_unproven_bounds_with(ctx.node, ctx.source, is_conversion_bound);
    let trait_default = ctx.node.kind() == "function_item"
        && rust_method_owner(ctx.node).is_some_and(|owner| owner.kind() == "trait_item");
    if unproven || trait_default {
        if let Some(method) = facts.nodes.iter_mut().find(|node| node.id == ctx.owner) {
            if unproven {
                method.set_detail(
                    crate::models::details::NodeDetailKey::UNPROVEN_BOUNDS,
                    serde_json::json!(true),
                );
            }
            if conversion_bounds_only {
                method.set_detail(
                    crate::models::details::NodeDetailKey::CONVERSION_BOUNDS_ONLY,
                    serde_json::json!(true),
                );
            }
            if trait_default {
                method.set_detail(
                    crate::models::details::NodeDetailKey::TRAIT_DEFAULT,
                    serde_json::json!(true),
                );
            }
        }
    }
    extract_function_type_references(ctx, facts);
}

pub(super) fn relate_macro_definition(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    // Inspect transcription tokens only; matching patterns and metavariables are opaque.
    let mut impl_traits = Vec::new();
    let mut cursor = ctx.node.walk();
    for rule in ctx
        .node
        .named_children(&mut cursor)
        .filter(|node| node.kind() == "macro_rule")
    {
        if let Some(body) = rule.child_by_field_name("right") {
            macro_transcription_references(body, ctx.source, ctx.owner, facts);
            macros::templates::extract_macro_impl_traits(body, ctx.source, &mut impl_traits);
        }
    }
    macros::persist_definition(ctx, impl_traits, facts);
}

pub(super) fn relate_type_item(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if has_non_lifetime_type_params(ctx.node, ctx.source)
        || ctx.node.has_error()
        || ctx
            .node
            .prev_named_sibling()
            .is_some_and(|previous| previous.kind() == "attribute_item")
    {
        set_owner_flag(facts, ctx.owner, "deref_unproven");
    }
    if let Some(ty) = ctx.node.child_by_field_name("type") {
        if let Some(owner) = facts.nodes.iter_mut().find(|node| node.id == ctx.owner) {
            owner.set_detail(
                crate::models::details::NodeDetailKey::ALIAS_TARGET,
                serde_json::json!(super::RUST_TYPE_SYNTAX.annotation(text(ty, ctx.source))),
            );
        }
        value_flow::type_references(facts, ctx.owner, ty, ctx.source, ctx.line());
    }
}
fn extract_serde_callable_references(
    attr: Syntax<'_>,
    source: &str,
    owner: &str,
    facts: &mut Facts,
) {
    let Some(attr_node) = attr.named_child(0).filter(|n| n.kind() == "attribute") else {
        return;
    };
    let mut cursor = attr_node.walk();
    let mut named = attr_node.named_children(&mut cursor);
    let Some(path_node) = named.next() else {
        return;
    };
    let attr_name = text(path_node, source).trim();
    let is_serde = attr_name == "serde" || attr_name.ends_with("::serde");
    let is_schemars = attr_name == "schemars" || attr_name.ends_with("::schemars");
    if !is_serde && !is_schemars {
        return;
    }
    let Some(token_tree) = attr_node
        .child_by_field_name("arguments")
        .or_else(|| named.find(|n| n.kind() == "token_tree"))
        .filter(|n| n.kind() == "token_tree")
    else {
        return;
    };
    let mut tree_cursor = token_tree.walk();
    let tokens: Vec<_> = token_tree
        .children(&mut tree_cursor)
        .filter(|n| !matches!(n.kind(), "line_comment" | "block_comment"))
        .collect();
    let line = attr.start_position().row + 1;
    for window in tokens.windows(3) {
        let [key_node, eq_node, val_node] = window else {
            continue;
        };
        let key_ok = if is_serde {
            matches!(
                text(*key_node, source),
                "default" | "skip_serializing_if" | "serialize_with" | "deserialize_with" | "with"
            )
        } else {
            text(*key_node, source) == "schema_with"
        };
        if !matches!(key_node.kind(), "identifier" | "default")
            || text(*eq_node, source) != "="
            || !matches!(val_node.kind(), "string_literal" | "raw_string_literal")
            || !key_ok
        {
            continue;
        }
        if let Some(path) = unquote_rust_string(*val_node, source) {
            let trimmed = path.trim();
            if !trimmed.is_empty() {
                relations::reference(facts, owner, trimmed, "calls", line);
            }
        }
    }
}

pub(super) fn relate_nominal_item(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    cli_registration::extract_nominal_metadata(ctx, facts);
    if ctx.node.kind() == "struct_item" && has_non_lifetime_type_params(ctx.node, ctx.source) {
        set_owner_flag(facts, ctx.owner, "deref_unproven");
    }
    macros::derives::for_each_preceding_attribute(ctx.node, |attr| {
        extract_serde_callable_references(attr, ctx.source, ctx.owner, facts);
    });
    if let Some(body) = ctx.node.child_by_field_name("body") {
        let mut cursor = body.walk();
        for child in body.named_children(&mut cursor) {
            match child.kind() {
                "attribute_item" => {
                    extract_serde_callable_references(child, ctx.source, ctx.owner, facts);
                }
                "field_declaration" => {
                    if let Some(ty) = child.child_by_field_name("type") {
                        let line = child.start_position().row + 1;
                        value_flow::type_references(facts, ctx.owner, ty, ctx.source, line);
                    }
                }
                "enum_variant" => {
                    if let Some(variant_body) = child.child_by_field_name("body") {
                        relate_variant_fields(ctx, variant_body, facts);
                    }
                }
                _ => {}
            }
        }
    }
    let derives = macros::derives::extract_derives(ctx.node, ctx.source);
    if derives.is_empty() {
        return;
    }
    if let Some(owner) = facts
        .nodes
        .iter()
        .find(|node| node.id == ctx.owner)
        .cloned()
    {
        let synth_owner = macros::derives::SyntheticOwner {
            id: &owner.id,
            qualname: &owner.qualname,
            name: &owner.name,
            path: &owner.path,
            line: ctx.line(),
            end_line: ctx.line(),
            is_public: *owner.detail_entry(crate::models::details::NodeDetailKey::IS_PUBLIC)
                == true,
            is_test: owner.is_test,
        };
        macros::derives::synthesize_derive_methods(&synth_owner, &derives, facts);
    }
}

fn relate_variant_fields(ctx: &SyntaxContext<'_, '_>, variant_body: Syntax<'_>, facts: &mut Facts) {
    let mut cursor = variant_body.walk();
    for field in variant_body.named_children(&mut cursor) {
        if field.kind() == "attribute_item" {
            extract_serde_callable_references(field, ctx.source, ctx.owner, facts);
            continue;
        }
        if matches!(field.kind(), "line_comment" | "block_comment") {
            continue;
        }
        let mut inner_cursor = field.walk();
        for attr in field
            .named_children(&mut inner_cursor)
            .filter(|n| n.kind() == "attribute_item")
        {
            extract_serde_callable_references(attr, ctx.source, ctx.owner, facts);
        }
        if let Some(ty) = field
            .child_by_field_name("type")
            .or_else(|| (field.kind() != "field_declaration").then_some(field))
        {
            let line = field.start_position().row + 1;
            value_flow::type_references(facts, ctx.owner, ty, ctx.source, line);
        }
    }
}

/// The outer attribute items written directly on `declaration` (comments between them
/// skipped), nearest first.
pub(super) fn attribute_items(declaration: Syntax<'_>) -> impl Iterator<Item = Syntax<'_>> {
    std::iter::successors(declaration.prev_named_sibling(), |node| {
        node.prev_named_sibling()
    })
    .take_while(|node| {
        matches!(
            node.kind(),
            "attribute_item" | "line_comment" | "block_comment"
        )
    })
    .filter(|node| node.kind() == "attribute_item")
}

/// Whether `#[cfg(test)]` sits on `declaration` itself rather than on an enclosing item.
pub(super) fn has_own_cfg_test(declaration: Syntax<'_>, source: &str) -> bool {
    attribute_items(declaration)
        .any(|attribute| macros::attributes::is_cfg_test_attribute(text(attribute, source)))
}

pub(super) fn extract_imports(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if ctx.node.kind() == "extern_crate_declaration" {
        let raw = text(ctx.node, ctx.source).trim_end_matches(';');
        let tokens: Vec<&str> = raw.split_whitespace().collect();
        let crate_name = tokens
            .windows(2)
            .find_map(|w| (w[0] == "crate").then_some(w[1]))
            .unwrap_or_default()
            .to_owned();
        let alias = tokens
            .windows(2)
            .find_map(|w| (w[0] == "as").then_some(w[1]))
            .map(ToOwned::to_owned);
        if !crate_name.is_empty() {
            let bound_name = alias.unwrap_or_else(|| crate_name.clone());
            ctx.import(
                facts,
                crate_name.clone(),
                Some(bound_name),
                Some(crate_name),
            );
        }
        return;
    }
    if ctx.node.kind() != "use_declaration" {
        return;
    }
    // `#[cfg(test)] use` in a production module stays out of its bindings; a `use` inside a
    // `#[cfg(test)] mod` binds in that test module.
    if has_own_cfg_test(ctx.node, ctx.source)
        && facts
            .nodes
            .iter()
            .find(|node| node.id == ctx.owner)
            .is_some_and(|owner| {
                matches!(
                    owner.kind,
                    crate::models::tags::NodeKind::Module
                        | crate::models::tags::NodeKind::ModuleDeclaration
                ) && !owner.is_test
            })
    {
        return;
    }
    if let Some(owner) = facts.nodes.iter_mut().find(|node| node.id == ctx.owner) {
        if let Some(scope) = DeclaredVisibility::of(ctx.node, ctx.source)
            .restricted_scope(&owner.qualname, &owner.path)
        {
            if let Some(argument) = ctx.node.child_by_field_name("argument") {
                let mut imports = Vec::new();
                collect_use(argument, ctx.source, "", &mut imports);
                let mut exports = visibility::RestrictedExport::of_module(owner);
                exports.extend(imports.into_iter().map(|(target, name)| {
                    visibility::RestrictedExport {
                        module: (name == "*").then_some(target),
                        name,
                        scope: scope.clone(),
                    }
                }));
                *owner.detail_entry_mut(
                    crate::models::details::NodeDetailKey::RUST_RESTRICTED_EXPORTS,
                ) = serde_json::to_value(exports).expect("Rust export visibility serializes");
            }
        }
    }
    if let Some(argument) = ctx.node.child_by_field_name("argument") {
        let mut imports = Vec::new();
        collect_use(argument, ctx.source, "", &mut imports);
        for (name, alias) in imports {
            ctx.import(facts, name.clone(), Some(alias), Some(name));
        }
    }
}

/// The bindings a module (file root or inline `mod`) re-exports through `pub use` and `pub mod`.
pub(super) fn module_exports(
    root: Syntax<'_>,
    source: &str,
) -> Vec<crate::semantic::types::model::ExportBinding> {
    let container = if root.kind() == "mod_item" {
        if super::has_cfg_test(root, source) {
            return Vec::new();
        }
        let Some(body) = root.child_by_field_name("body") else {
            return Vec::new();
        };
        body
    } else {
        root
    };
    let mut exports = Vec::new();
    let mut cursor = container.walk();
    for declaration in container
        .named_children(&mut cursor)
        .filter(|node| matches!(node.kind(), "use_declaration" | "mod_item"))
    {
        if super::has_cfg_test(declaration, source) {
            continue;
        }
        if declaration.kind() == "mod_item" {
            let is_inline = declaration.child_by_field_name("body").is_some();
            if DeclaredVisibility::exported(declaration, source)
                && !declaration.has_error()
                && (is_inline || static_module_path(declaration, source).is_some())
            {
                if let Some(name) = declaration.child_by_field_name("name") {
                    let name = text(name, source).to_owned();
                    exports.push(crate::semantic::types::model::ExportBinding {
                        local: Some(name.clone()),
                        name,
                        module: None,
                        type_only: false,
                        star: false,
                    });
                }
            }
            continue;
        }
        if !DeclaredVisibility::exported(declaration, source) {
            continue;
        }
        let Some(argument) = declaration.child_by_field_name("argument") else {
            continue;
        };
        let mut imports = Vec::new();
        collect_use(argument, source, "", &mut imports);
        exports.extend(imports.into_iter().map(|(target, name)| {
            let star = name == "*";
            let local = (!star).then(|| name.clone());
            crate::semantic::types::model::ExportBinding {
                name,
                local,
                module: Some(target),
                type_only: false,
                star,
            }
        }));
    }
    exports
}
