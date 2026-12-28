//! Rust attribute roles: `cfg(test)` evaluation, wire-schema derives, tool entrypoints, and `macro_use`.

use crate::models::details::AttributeRoles;

const WIRE_CLI_DERIVES: &[&str] = &[
    "Serialize",
    "Deserialize",
    "JsonSchema",
    "Parser",
    "Args",
    "Subcommand",
    "ValueEnum",
];

fn split_top_level_cfg_args(expr: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_quotes = false;
    let mut escaped = false;
    let mut start = 0usize;
    for (idx, ch) in expr.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quotes {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        match ch {
            '"' => in_quotes = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(expr[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = expr[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn eval_cfg_is_test_only(expr: &str) -> bool {
    let e = expr.trim();
    if e == "test" || e == r#"feature="test-support""# {
        return true;
    }
    if let Some(inner) = e
        .strip_prefix("all")
        .map(str::trim)
        .and_then(|r| r.strip_prefix('('))
        .and_then(|r| r.strip_suffix(')'))
    {
        return split_top_level_cfg_args(inner)
            .into_iter()
            .any(eval_cfg_is_test_only);
    }
    if let Some(inner) = e
        .strip_prefix("any")
        .map(str::trim)
        .and_then(|r| r.strip_prefix('('))
        .and_then(|r| r.strip_suffix(')'))
    {
        let args = split_top_level_cfg_args(inner);
        return args.iter().any(|arg| arg.trim() == "test")
            || (!args.is_empty() && args.into_iter().all(eval_cfg_is_test_only));
    }
    false
}

pub(crate) fn is_cfg_test_attribute(dec: &str) -> bool {
    let compact: String = dec.chars().filter(|c| !c.is_whitespace()).collect();
    let Some(body) = compact.strip_prefix("#[").and_then(|s| s.strip_suffix(']')) else {
        return false;
    };
    let Some(inner) = body.strip_prefix("cfg(").and_then(|s| s.strip_suffix(')')) else {
        return false;
    };
    eval_cfg_is_test_only(inner)
}

/// Whether a derive trait name marks a wire, schema, or CLI-parsing type.
pub(super) fn is_wire_derive(trait_name: &str) -> bool {
    WIRE_CLI_DERIVES.contains(&trait_name)
}

fn is_wire_schema_attribute(attribute: &str) -> bool {
    let attribute = attribute.trim();
    if ["#[serde(", "#[schemars(", "#[clap("]
        .iter()
        .any(|prefix| attribute.starts_with(prefix))
    {
        return true;
    }
    attribute
        .strip_prefix("#[derive(")
        .and_then(|rest| rest.strip_suffix(")]"))
        .is_some_and(|inner| {
            inner
                .split(',')
                .any(|path| is_wire_derive(crate::languages::types::last_any(path.trim()).trim()))
        })
}

/// Strips Rust's `#[...]` and `#![...]` attribute delimiters while preserving inner arguments.
pub(crate) fn normalize(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix("#![")
        .or_else(|| trimmed.strip_prefix("#["))
        .and_then(|rest| rest.strip_suffix(']'))
        .map(str::trim)
        .unwrap_or(trimmed)
}

/// Whether `node` carries a preceding `#[test]`, `#[tokio::test]`, or `#[async_std::test]` attribute.
pub(crate) fn is_test_attribute(node: tree_sitter::Node<'_>, source: &str) -> bool {
    let mut matched = false;
    super::derives::for_each_preceding_attribute(node, |sibling| {
        if matched {
            return;
        }
        let raw = crate::ast::syntax::text(sibling, source);
        if raw.contains("test") {
            let value = raw.replace(' ', "");
            if value == "#[test]"
                || value.starts_with("#[tokio::test")
                || value.starts_with("#[async_std::test")
            {
                matched = true;
            }
        }
    });
    matched
}

/// Roles of a declaration's outer attributes.
pub(crate) fn roles(attributes: &[String]) -> AttributeRoles {
    let mut roles = AttributeRoles::default();
    for attribute in attributes.iter().filter(|a| a.starts_with("#[")) {
        roles.lines += 1;
        roles.test_only |= is_cfg_test_attribute(attribute);
        roles.tool |= attribute.starts_with("#[tool") || attribute.starts_with("#[rmcp::tool");
        roles.wire_schema |= is_wire_schema_attribute(attribute);
        roles.macro_use |= attribute == "#[macro_use]";
    }
    roles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attribute_roles_match_contract() {
        for (attribute, test_only) in [
            ("#[cfg(test)]", true),
            ("#[cfg(all(test, target_os = \"linux\"))]", true),
            ("#[cfg(any(test, feature = \"nonexistent\"))]", true),
            ("#[cfg(all(test, feature = \"x\"))]", true),
            ("#[cfg(not(test))]", false),
            ("#[cfg(all(not(test), unix))]", false),
            ("#[cfg(feature = \"test-support\")]", true),
            ("#[cfg(feature = \"foo\")]", false),
            ("#[cfg(feature = \"test\")]", false),
            ("#[cfg_attr(test, allow(dead_code))]", false),
        ] {
            assert_eq!(
                roles(&[attribute.into()]).test_only,
                test_only,
                "{attribute}"
            );
        }
        let flags = |attribute: &str| roles(&[attribute.into()]);
        assert!(flags("#[derive(serde::Serialize)]").wire_schema);
        assert!(flags("#[tool(description = \"x\")]").tool && flags("#[rmcp::tool]").tool);
        assert!(flags("#[macro_use]").macro_use);
        assert_eq!(
            roles(&["#[a]".into(), "decorate".into(), "#[b]".into()]).lines,
            2
        );
    }
}
