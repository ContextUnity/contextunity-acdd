use super::semantic::NodeSemanticEntry;
pub use acdd_core::contracts::facts::NodeDetailKey;
use serde_json::Value;

/// Detail on a Rust macro node holding its parsed item template (`MacroTemplate`).
pub(crate) const RUST_MACRO_TEMPLATE: &str = "rust_macro_template";
/// Detail on a Rust module node listing module-level macro invocations awaiting cross-module projection.
pub(crate) const RUST_PENDING_MACRO_INVOCATIONS: &str = "rust_pending_macro_invocations";

/// Whether `node` declares `#[macro_use] mod name;`.
pub(crate) fn is_macro_use_module(node: &super::Node) -> bool {
    node.kind == super::tags::NodeKind::ModuleDeclaration
        && node
            .detail_entry(NodeDetailKey::DECORATORS)
            .to_string()
            .contains("\"#[macro_use]\"")
}

/// Whether a file's facts carry cross-module macro projection inputs.
pub(crate) fn carries_macro_projection_state(facts: &super::Facts) -> bool {
    facts.nodes.iter().any(|node| {
        node.detail_get(RUST_MACRO_TEMPLATE).is_some()
            || node.detail_get(RUST_PENDING_MACRO_INVOCATIONS).is_some()
            || is_macro_use_module(node)
    })
}

/// Boolean properties projected from node details.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NodeDetailFlags {
    pub has_entrypoint: bool,
    pub has_impl_trait: bool,
    pub has_trait_default: bool,
    pub has_cfg_test: bool,
    pub has_tool: bool,
    pub has_schema_derive: bool,
    /// Single visibility accessor: extractors write `is_public`; compaction folds default exports in.
    pub is_public: bool,
    pub is_stub: bool,
    pub is_overload: bool,
    /// Number of Rust outer attributes (`#[...]`) recorded as decorators, each occupying the line above the item.
    pub attribute_lines: usize,
}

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
    if e == "test" {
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

fn has_schema_derive_decorator(dec: &str) -> bool {
    let d = dec.trim();
    if d.starts_with("#[serde(") || d.starts_with("#[schemars(") || d.starts_with("#[clap(") {
        return true;
    }
    let Some(inner) = d
        .strip_prefix("#[derive(")
        .and_then(|s| s.strip_suffix(")]"))
    else {
        return false;
    };
    inner.split(',').any(|trait_path| {
        let tail = trait_path.trim().rsplit("::").next().unwrap_or("").trim();
        WIRE_CLI_DERIVES.contains(&tail)
    })
}

impl NodeDetailFlags {
    pub fn from_value(value: &Value) -> Self {
        let present = |key| value.get(key).is_some_and(|v| !v.is_null());
        let mut flags = Self {
            has_entrypoint: present(NodeDetailKey::ENTRYPOINT),
            has_impl_trait: present(NodeDetailKey::IMPL_TRAIT),
            has_trait_default: present(NodeDetailKey::TRAIT_DEFAULT),
            has_schema_derive: value
                .get(NodeDetailKey::RUST_DERIVE_TRAIT)
                .and_then(Value::as_str)
                .is_some_and(|t| WIRE_CLI_DERIVES.contains(&t)),
            is_public: value
                .get(NodeDetailKey::IS_PUBLIC)
                .and_then(Value::as_bool)
                .unwrap_or(false),
            is_stub: value
                .get(NodeDetailKey::IS_STUB)
                .and_then(Value::as_bool)
                .unwrap_or(false),
            is_overload: value
                .get(NodeDetailKey::IS_OVERLOAD)
                .and_then(Value::as_bool)
                .unwrap_or(false),
            ..Self::default()
        };
        if let Some(decorators) = value
            .get(NodeDetailKey::DECORATORS)
            .and_then(Value::as_array)
        {
            for dec in decorators.iter().filter_map(Value::as_str) {
                flags.has_cfg_test |= is_cfg_test_attribute(dec);
                flags.attribute_lines += usize::from(dec.starts_with("#["));
                flags.has_tool |= dec.starts_with("#[tool") || dec.starts_with("#[rmcp::tool");
                flags.has_schema_derive |= has_schema_derive_decorator(dec);
            }
        }
        flags
    }
    pub fn from_json(raw: &str) -> Self {
        if !raw.starts_with('{')
            || ![
                NodeDetailKey::ENTRYPOINT,
                NodeDetailKey::IMPL_TRAIT,
                NodeDetailKey::TRAIT_DEFAULT,
                NodeDetailKey::DECORATORS,
                NodeDetailKey::IS_PUBLIC,
                NodeDetailKey::RUST_DERIVE_TRAIT,
                NodeDetailKey::IS_STUB,
                NodeDetailKey::IS_OVERLOAD,
            ]
            .iter()
            .any(|&key| raw.contains(key))
        {
            return Self::default();
        }
        serde_json::from_str::<Value>(raw)
            .map_or_else(|_| Self::default(), |v| Self::from_value(&v))
    }
}

/// Whether a details entry counts as stored: non-persisted keys, null, empty strings, lists and maps, and a
/// `false` `async`/`default_export` flag are absent; every other value, including other `false` flags, is present.
pub(crate) fn is_present(key: &str, value: &Value) -> bool {
    let present = match value {
        Value::Null => false,
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        Value::Bool(false) => !matches!(key, NodeDetailKey::ASYNC | NodeDetailKey::DEFAULT_EXPORT),
        _ => true,
    };
    present
        && !matches!(
            key,
            NodeDetailKey::VALUE_FLOW
                | NodeDetailKey::COLUMN
                | NodeDetailKey::SEMANTIC_FACTS
                | NodeDetailKey::NAMED_DEFINITION_UNCERTAINTIES
                | NodeDetailKey::NAMED_DEFINITION_UNCERTAINTY_FAULT
        )
}

/// Closed detail keys a persisted details object carries; the live intrinsic `entrypoint_base` stands for `entrypoint`.
pub(crate) fn persisted_detail_keys(details: &Value) -> Vec<NodeDetailKey> {
    details
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, value)| is_present(key, value))
        .filter_map(|(key, _)| {
            NodeDetailKey::parse(match key.as_str() {
                NodeDetailKey::ENTRYPOINT_BASE => NodeDetailKey::ENTRYPOINT,
                other => other,
            })
        })
        .collect()
}

/// Closed detail keys a live node carries once persisted. A raw entry (even blank) outranks the native
/// semantic field, exactly as the storage encoder serializes it; native fields count only when non-empty.
pub(crate) fn live_detail_keys(
    details: &Value,
    semantic: Option<&NodeSemanticEntry>,
) -> Vec<NodeDetailKey> {
    let mut keys = persisted_detail_keys(details);
    let Some(semantic) = semantic else {
        return keys;
    };
    for (key, present) in [
        (
            NodeDetailKey::Bindings,
            semantic.has(NodeDetailKey::BINDINGS) && !semantic.bindings.is_empty(),
        ),
        (
            NodeDetailKey::Rebindings,
            semantic.has(NodeDetailKey::REBINDINGS) && !semantic.rebindings.is_empty(),
        ),
        (
            NodeDetailKey::ParamTypes,
            semantic.has(NodeDetailKey::PARAM_TYPES) && !semantic.param_types.is_empty(),
        ),
        (NodeDetailKey::StringTests, semantic.string_tests.is_some()),
    ] {
        if present && details.get(key.as_str()).is_none() {
            keys.push(key);
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::{is_cfg_test_attribute, NodeDetailFlags};

    #[test]
    fn cfg_test_attribute_and_schema_derive_flags_match_contract() {
        for (attr, expected) in [
            ("#[cfg(test)]", true),
            ("#[cfg(all(test, target_os = \"linux\"))]", true),
            ("#[cfg(any(test, feature = \"nonexistent\"))]", true),
            ("#[cfg(not(test))]", false),
            ("#[cfg(all(not(test), unix))]", false),
            ("#[cfg(feature = \"test\")]", false),
            ("#[cfg_attr(test, allow(dead_code))]", false),
        ] {
            assert_eq!(is_cfg_test_attribute(attr), expected, "{attr}");
        }
        let flags = NodeDetailFlags::from_json(
            r##"{"is_public":true,"decorators":["#[derive(serde::Serialize)]"]}"##,
        );
        assert!(flags.is_public && flags.has_schema_derive);
    }
}
