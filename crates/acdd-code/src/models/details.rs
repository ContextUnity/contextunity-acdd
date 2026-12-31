use super::semantic::NodeSemanticEntry;
pub use acdd_core::contracts::facts::NodeDetailKey;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Roles a language profile derives from a declaration's attributes or decorators at extraction time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each role is an independent profile verdict"
)]
pub struct AttributeRoles {
    /// Declaration compiles only into test builds.
    pub test_only: bool,
    /// Declaration is a wire, schema, or CLI-parsing type.
    pub wire_schema: bool,
    /// Declaration is a tool entrypoint exposed to a protocol runtime.
    pub tool: bool,
    /// Module declaration whose macros stay visible to later modules.
    pub macro_use: bool,
    /// Declaration is a language-designated pass-through (e.g., property, setter, abstract, override).
    pub pass_through_exempt: bool,
    /// Attribute lines occupying the rows above the declaration.
    pub lines: usize,
}

impl AttributeRoles {
    /// Reads the persisted attribute-role fact from a details object.
    pub(crate) fn of(details: &Value) -> Self {
        details
            .get(NodeDetailKey::ATTRIBUTE_ROLES)
            .and_then(|roles| Self::deserialize(roles).ok())
            .unwrap_or_default()
    }
}

/// Whether `node` declares `#[macro_use] mod name;`.
pub(crate) fn is_macro_use_module(node: &super::Node) -> bool {
    node.kind == super::tags::NodeKind::ModuleDeclaration
        && AttributeRoles::of(&node.details).macro_use
}

/// Whether a file's facts carry cross-module macro projection inputs.
pub(crate) fn carries_macro_projection_state(facts: &super::Facts) -> bool {
    facts.nodes.iter().any(|node| {
        node.detail_get(NodeDetailKey::RUST_MACRO_TEMPLATE)
            .is_some()
            || node
                .detail_get(NodeDetailKey::RUST_PENDING_MACRO_INVOCATIONS)
                .is_some()
            || is_macro_use_module(node)
    })
}

/// Boolean properties projected from node details.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag mirrors one independent node-details key; any combination is valid"
)]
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

impl NodeDetailFlags {
    pub fn from_value(value: &Value) -> Self {
        let present = |key| value.get(key).is_some_and(|v| !v.is_null());
        let roles = AttributeRoles::of(value);
        Self {
            has_entrypoint: present(NodeDetailKey::ENTRYPOINT),
            has_impl_trait: present(NodeDetailKey::IMPL_TRAIT),
            has_trait_default: present(NodeDetailKey::TRAIT_DEFAULT),
            has_cfg_test: roles.test_only,
            has_tool: roles.tool,
            has_schema_derive: roles.wire_schema,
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
            attribute_lines: roles.lines,
        }
    }
    pub fn from_json(raw: &str) -> Self {
        if !raw.starts_with('{')
            || ![
                NodeDetailKey::ENTRYPOINT,
                NodeDetailKey::IMPL_TRAIT,
                NodeDetailKey::TRAIT_DEFAULT,
                NodeDetailKey::ATTRIBUTE_ROLES,
                NodeDetailKey::IS_PUBLIC,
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
    ] {
        if present && details.get(key.as_str()).is_none() {
            keys.push(key);
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::NodeDetailFlags;

    #[test]
    fn flags_read_persisted_attribute_roles() {
        let flags = NodeDetailFlags::from_json(
            r#"{"is_public":true,"attribute_roles":{"test_only":true,"wire_schema":true,"lines":2}}"#,
        );
        assert!(
            flags.is_public && flags.has_cfg_test && flags.has_schema_derive && !flags.has_tool
        );
        assert_eq!(flags.attribute_lines, 2);
    }
}

#[cfg(test)]
mod role_tests {
    #[test]
    fn python_profile_derives_wire_schema_role() {
        let python = crate::languages::by_id("python").unwrap();
        for (decorators, bases, wire_schema) in [
            (vec!["@dataclass"], None, true),
            (vec!["@dataclasses.dataclass(frozen=True)"], None, true),
            (vec![], Some("(BaseModel)"), false),
            (vec![], Some("(models.Model)"), false),
            (vec!["@cached"], Some("(Base)"), false),
        ] {
            let decorators: Vec<String> = decorators.into_iter().map(Into::into).collect();
            assert_eq!(
                python.attribute_roles(&decorators, bases).wire_schema,
                wire_schema
            );
        }
    }
}
