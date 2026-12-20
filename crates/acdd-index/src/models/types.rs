use super::details::NodeDetailKey;
use super::semantic::{NodeSemanticDto, NodeSemanticEntry, ParameterTypesView};
use super::tags::{LanguageId, NodeKind};
use crate::semantic::types::primitives::TypeAnnotation;
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(test)]
use std::collections::BTreeMap;

/// Reports that a source file changed after its inventory digest was scanned.
#[derive(Debug)]
pub struct SourceSnapshotMismatch(pub String);

impl std::fmt::Display for SourceSnapshotMismatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for SourceSnapshotMismatch {}

/// Current index semantics version combining the contract epoch and language profile digest.
pub const INDEX_SEMANTICS_VERSION: &str = concat!(
    "20:specs-contract-v1:",
    env!("ACDD_LANGUAGE_PROFILE_DIGEST")
);

#[derive(Debug, Clone, Deserialize)]
/// Indexed source declaration with a stable identity and compact metadata projection.
pub struct Node {
    /// Stable symbol identifier used by graph edges and selectors.
    pub id: String,
    /// Semantic category such as `function`, `method`, or `class`.
    pub kind: NodeKind,
    /// Unqualified declaration name.
    pub name: String,
    /// Fully qualified name within the language namespace.
    pub qualname: String,
    /// Workspace-relative source path.
    pub path: String,
    /// One-based starting source line.
    pub line: usize,
    /// One-based final source line.
    pub end_line: usize,
    /// Whether the declaration belongs to test code.
    pub is_test: bool,
    /// Language profile identifier used for extraction.
    pub language: LanguageId,
    /// Whether the declaration came from generated source.
    pub generated: bool,
    /// Small JSON projection needed for navigation; full AST facts stay separate.
    pub details: Value,
    #[serde(skip)]
    #[doc(hidden)]
    pub native_semantic: Option<Box<NodeSemanticEntry>>,
}

#[cfg(test)]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
/// Typed semantic metadata for declaration bindings, rebindings, and receiver hints.
pub(crate) struct NodeSemanticMeta {
    /// Resolved bindings for the declaration.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<String>,
    /// Resolved rebindings or alias names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rebindings: Vec<String>,
    /// Raw receiver expression (e.g. `(s *Service)` in Go or `self` in Python).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver: Option<String>,
    /// Resolved receiver type name (e.g. `Service` in Go, struct name in Rust, or prototype in TS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver_type: Option<String>,
    /// Optional receiver type hint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver_hint: Option<String>,
    /// Parameter type annotations.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub param_types: BTreeMap<String, TypeAnnotation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
/// Represents a scanned source or documentation file candidate.
pub struct FileEntry {
    /// Workspace-relative path to the file.
    pub path: String,
    /// Content digest of the file bytes.
    pub digest: String,
    /// File size in bytes.
    pub bytes: u64,
    /// Modification time in nanoseconds.
    pub mtime_ns: u128,
    #[serde(default)]
    /// Device, inode, and mtime identity triple.
    pub identity: [u64; 3],
    /// Canonical language profile ID or detected language.
    pub language: String,
    /// Whether the file is indexed as documentation.
    pub is_doc: bool,
    /// Canonical file role persisted as `files.file_role`.
    #[serde(default)]
    pub role: acdd_core::contracts::facts::FileRole,
}

impl FileEntry {
    /// Replaces the classified file role.
    pub fn set_role(&mut self, role: acdd_core::contracts::facts::FileRole) {
        self.role = role;
    }
}

static EMPTY_NODE_DETAILS: std::sync::LazyLock<serde_json::Map<String, Value>> =
    std::sync::LazyLock::new(serde_json::Map::new);
static JSON_NULL: Value = Value::Null;

#[derive(Serialize)]
struct NodeDto<'a> {
    id: &'a str,
    kind: &'a str,
    name: &'a str,
    qualname: &'a str,
    path: &'a str,
    line: usize,
    end_line: usize,
    is_test: bool,
    language: &'a str,
    generated: bool,
    #[serde(serialize_with = "serialize_node_only_details")]
    details: &'a Node,
}

#[derive(Serialize)]
struct NodeOnlyDetailsDto<'a> {
    #[serde(flatten)]
    base: &'a serde_json::Map<String, Value>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    semantic: Option<NodeSemanticDto<'a>>,
}

fn serialize_node_only_details<S: serde::Serializer>(
    node: &&Node,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let base = match &node.details {
        Value::Object(base) => base,
        Value::Null => &EMPTY_NODE_DETAILS,
        value => return value.serialize(serializer),
    };
    match NodeSemanticDto::filtered_for_base(node.native_semantic.as_deref(), base) {
        Some(semantic) => NodeOnlyDetailsDto {
            base,
            semantic: Some(semantic),
        }
        .serialize(serializer),
        None if base.is_empty() => serializer.serialize_unit(),
        None => base.serialize(serializer),
    }
}

impl Serialize for Node {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        NodeDto {
            id: &self.id,
            kind: self.kind.as_str(),
            name: &self.name,
            qualname: &self.qualname,
            path: &self.path,
            line: self.line,
            end_line: self.end_line,
            is_test: self.is_test,
            language: self.language.as_str(),
            generated: self.generated,
            details: self,
        }
        .serialize(serializer)
    }
}

impl Node {
    /// Assign semantic binding and rebinding sets onto `self`.
    pub fn set_bindings(&mut self, bindings: Vec<String>, rebindings: Vec<String>) {
        self.ingest_semantics();
        if bindings.is_empty() && rebindings.is_empty() && self.native_semantic.is_none() {
            if let Some(details) = self.details.as_object_mut() {
                details.remove(NodeDetailKey::BINDINGS);
                details.remove(NodeDetailKey::REBINDINGS);
            }
            return;
        }
        let has_bindings = !bindings.is_empty();
        let has_rebindings = !rebindings.is_empty();
        let entry = self.native_semantic.get_or_insert_with(Default::default);
        entry.bindings = bindings;
        entry.rebindings = rebindings;
        entry.admitted |= 3;
        if let Some(details) = self.details.as_object_mut() {
            for (key, present) in [
                (NodeDetailKey::BINDINGS, has_bindings),
                (NodeDetailKey::REBINDINGS, has_rebindings),
            ] {
                if present
                    && details
                        .get(key)
                        .is_some_and(|value| value.as_array().is_some_and(Vec::is_empty))
                {
                    details.remove(key);
                }
            }
        }
    }
    /// Returns a persisted detail entry using its canonical key.
    pub fn detail_entry(&self, key: &str) -> &Value {
        self.details.get(key).unwrap_or(&JSON_NULL)
    }

    /// Returns the persisted 0-based start column (`0` when absent).
    pub fn column(&self) -> usize {
        self.detail_entry(NodeDetailKey::COLUMN)
            .as_u64()
            .map_or(0, super::json_usize)
    }

    /// Returns a detail if present, preserving the distinction between missing and null.
    pub fn detail_get(&self, key: &str) -> Option<&Value> {
        self.details.get(key)
    }

    /// Returns a mutable detail only when it is already present.
    pub fn detail_get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.details.get_mut(key)
    }

    /// Returns a mutable persisted detail entry using its canonical key.
    pub fn detail_entry_mut(&mut self, key: &str) -> &mut Value {
        if self.details.is_null() {
            self.details = Value::Object(serde_json::Map::new());
        }
        self.details
            .as_object_mut()
            .expect("node details must be a JSON object")
            .entry(key.to_owned())
            .or_insert(Value::Null)
    }

    /// Stores a detail entry using its canonical key.
    pub fn set_detail(&mut self, key: &'static str, value: Value) {
        if !self.details.is_object() {
            self.details = Value::Object(serde_json::Map::new());
        }
        let details = self
            .details
            .as_object_mut()
            .expect("node details must be a JSON object");
        details.insert(key.to_owned(), value);
    }

    /// Removes a detail entry using its canonical key.
    pub fn remove_detail(&mut self, key: &'static str) {
        if let Some(details) = self.details.as_object_mut() {
            details.shift_remove(key);
        }
    }

    /// Returns a string detail when the stored value has the expected shape.
    pub fn detail_str(&self, key: &'static str) -> Option<&str> {
        self.details.get(key).and_then(Value::as_str)
    }

    /// Returns a boolean detail when the stored value has the expected shape.
    pub fn detail_bool(&self, key: &'static str) -> Option<bool> {
        self.details.get(key).and_then(Value::as_bool)
    }

    /// Returns an unsigned integer detail when the stored value has the expected shape.
    pub fn detail_u64(&self, key: &'static str) -> Option<u64> {
        self.details.get(key).and_then(Value::as_u64)
    }

    fn semantic_entry(&self, key: &str) -> Option<&NodeSemanticEntry> {
        self.native_semantic
            .as_deref()
            .filter(|entry| entry.has(key))
    }

    pub fn has_binding_names(&self) -> bool {
        self.semantic_entry(NodeDetailKey::BINDINGS).is_some()
            || self.detail_entry(NodeDetailKey::BINDINGS).is_array()
    }
    pub fn binding_count(&self) -> usize {
        self.semantic_entry(NodeDetailKey::BINDINGS).map_or_else(
            || {
                self.detail_entry(NodeDetailKey::BINDINGS)
                    .as_array()
                    .map_or(0, Vec::len)
            },
            |entry| entry.binding_names().map_or(0, <[String]>::len),
        )
    }
    pub fn rebinding_count(&self) -> usize {
        self.semantic_entry(NodeDetailKey::REBINDINGS).map_or_else(
            || {
                self.detail_entry(NodeDetailKey::REBINDINGS)
                    .as_array()
                    .map_or(0, Vec::len)
            },
            |entry| entry.rebinding_names().map_or(0, <[String]>::len),
        )
    }
    pub fn parameter_count(&self) -> usize {
        self.semantic_entry(NodeDetailKey::PARAM_TYPES).map_or_else(
            || {
                self.detail_entry(NodeDetailKey::PARAM_TYPES)
                    .as_object()
                    .map_or(0, serde_json::Map::len)
            },
            |entry| {
                entry
                    .parameter_types()
                    .map_or(0, <[(String, TypeAnnotation)]>::len)
            },
        )
    }
    pub fn has_parameter(&self, name: &str) -> bool {
        self.semantic_entry(NodeDetailKey::PARAM_TYPES).map_or_else(
            || {
                self.detail_entry(NodeDetailKey::PARAM_TYPES)
                    .get(name)
                    .is_some()
            },
            |entry| entry.param_types.iter().any(|(key, _)| key == name),
        )
    }
    pub fn binding_names(&self) -> impl Iterator<Item = &str> {
        self.semantic_entry(NodeDetailKey::BINDINGS)
            .into_iter()
            .flat_map(|entry| {
                entry
                    .binding_names()
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
            })
            .chain(
                self.detail_entry(NodeDetailKey::BINDINGS)
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            )
    }
    pub fn rebinding_names(&self) -> impl Iterator<Item = &str> {
        self.semantic_entry(NodeDetailKey::REBINDINGS)
            .into_iter()
            .flat_map(|entry| {
                entry
                    .rebinding_names()
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
            })
            .chain(
                self.detail_entry(NodeDetailKey::REBINDINGS)
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            )
    }
    pub fn parameter_types(&self) -> impl Iterator<Item = (&str, &TypeAnnotation)> {
        self.semantic_entry(NodeDetailKey::PARAM_TYPES)
            .into_iter()
            .flat_map(|entry| entry.parameter_types().into_iter().flatten())
            .map(|(name, ty)| (name.as_str(), ty))
    }
    /// Annotation persisted under `key` (`receiver_type`, `impl_trait`, `alias_target`), as declared
    /// and normalised by its profile.
    pub fn type_annotation(&self, key: &str) -> Option<TypeAnnotation> {
        TypeAnnotation::deserialize(self.detail_entry(key)).ok()
    }
    /// Receiver (or impl-target) annotation.
    pub fn receiver_type(&self) -> Option<TypeAnnotation> {
        self.type_annotation(NodeDetailKey::RECEIVER_TYPE)
    }
    /// Receiver (or impl-target) annotation text as declared.
    pub fn receiver_type_text(&self) -> Option<&str> {
        self.detail_entry(NodeDetailKey::RECEIVER_TYPE)["text"].as_str()
    }
    /// Implemented trait annotation text as declared.
    pub fn impl_trait_text(&self) -> Option<&str> {
        self.detail_entry(NodeDetailKey::IMPL_TRAIT)["text"].as_str()
    }
    pub fn parameter_types_value(&self) -> Value {
        if let Some(entry) = self.semantic_entry(NodeDetailKey::PARAM_TYPES) {
            serde_json::to_value(ParameterTypesView(entry)).expect("typed parameters serialize")
        } else {
            self.detail_entry(NodeDetailKey::PARAM_TYPES).clone()
        }
    }
}

/// Rewrites persisted annotation objects (`{text, expr}`) back to their declared text, the public
/// shape of `return_type`, `param_types`, `receiver_type`, `impl_trait`, and `alias_target` in search output.
pub(crate) fn flatten_type_annotations(details: &mut Value) {
    fn declared(value: &mut Value) {
        if let Some(text) = value.get("text").cloned() {
            *value = text;
        }
    }
    let Some(map) = details.as_object_mut() else {
        return;
    };
    for key in [
        NodeDetailKey::RETURN_TYPE,
        NodeDetailKey::RECEIVER_TYPE,
        NodeDetailKey::IMPL_TRAIT,
        NodeDetailKey::ALIAS_TARGET,
    ] {
        if let Some(value) = map.get_mut(key) {
            declared(value);
        }
    }
    if let Some(Value::Object(params)) = map.get_mut(NodeDetailKey::PARAM_TYPES) {
        params.values_mut().for_each(declared);
    }
}

impl Node {
    /// Drops the native semantic entry once it carries nothing.
    pub(crate) fn drop_empty_native_semantic(&mut self) {
        if self
            .native_semantic
            .as_deref()
            .is_some_and(NodeSemanticEntry::is_empty)
        {
            self.native_semantic = None;
        }
    }

    /// Drops an empty details object so it serializes like absent details.
    pub(crate) fn drop_empty_details(&mut self) {
        if self
            .details
            .as_object()
            .is_some_and(serde_json::Map::is_empty)
        {
            self.details = Value::Null;
        }
    }

    /// Moves well-typed semantic details into the native semantic entry, dropping it once empty.
    pub(crate) fn ingest_semantics(&mut self) {
        NodeSemanticEntry::ingest(&mut self.details, &mut self.native_semantic);
        self.drop_empty_native_semantic();
    }

    /// Marks the node as test code, as every node of a test-role file is.
    pub(crate) fn mark_test(&mut self) {
        self.is_test = true;
    }

    /// Replaces the details, returning the previous value.
    pub(crate) fn replace_details(&mut self, details: Value) -> Value {
        std::mem::replace(&mut self.details, details)
    }

    /// Restores stored details beneath the current ones, so updates made since the split win.
    pub(crate) fn restore_details_under(&mut self, mut stored: Value) {
        if let (Some(stored), Some(current)) =
            (stored.as_object_mut(), self.details.as_object_mut())
        {
            stored.extend(std::mem::take(current));
        }
        self.details = stored;
    }

    /// Removes and returns a detail; the last entry takes its slot (`serde_json::Map::remove`).
    pub(crate) fn take_detail(&mut self, key: &str) -> Option<Value> {
        self.details.as_object_mut()?.remove(key)
    }

    /// Keeps only the detail entries whose key `keep` accepts.
    pub(crate) fn retain_details(&mut self, mut keep: impl FnMut(&str) -> bool) {
        if let Some(details) = self.details.as_object_mut() {
            details.retain(|key, _| keep(key));
        }
    }

    /// Makes details an object, so extraction can publish entries into it.
    pub(crate) fn ensure_details_object(&mut self) {
        if !self.details.is_object() {
            self.details = Value::Object(serde_json::Map::new());
        }
    }

    /// Reserves a scope's flow and binding slots; returns whether the flow slot was newly reserved.
    pub(crate) fn reserve_scope_slots(&mut self) -> bool {
        self.ensure_details_object();
        let details = self.details.as_object_mut().expect("details object");
        let reserved = !details.contains_key(NodeDetailKey::VALUE_FLOW);
        details
            .entry(NodeDetailKey::VALUE_FLOW)
            .or_insert(Value::Null);
        for key in [NodeDetailKey::BINDINGS, NodeDetailKey::REBINDINGS] {
            details
                .entry(key)
                .or_insert_with(|| Value::Array(Vec::new()));
        }
        reserved
    }

    /// Absorbs a classic-script fragment of this global scope: its native semantics, bindings,
    /// rebindings, and require imports join this node's.
    pub(crate) fn absorb_classic_fragment(&mut self, fragment: Node) {
        if let Some(incoming) = fragment.native_semantic {
            self.native_semantic
                .get_or_insert_with(Default::default)
                .merge_from(*incoming);
        }
        let mut incoming = fragment.details;
        for key in ["bindings", "rebindings", "require_imports"] {
            let Some(Value::Array(mut values)) = incoming.get_mut(key).map(Value::take) else {
                continue;
            };
            if values.is_empty() {
                continue;
            }
            let slot = self.detail_entry_mut(key);
            if !slot.is_array() {
                *slot = Value::Array(Vec::new());
            }
            slot.as_array_mut()
                .expect("array initialized")
                .append(&mut values);
        }
        self.ingest_semantics();
    }

    /// Drops details that only restate defaults (empty flows and bindings, `false` flags, a
    /// redundant `column`), so every reader sees one compact persisted shape. `shares_line` keeps
    /// the column of a callable declared on a line with other declarations.
    pub(crate) fn compact_details(&mut self, shares_line: bool) {
        let is_field = self.kind == NodeKind::Field;
        let is_callable = matches!(self.kind, NodeKind::Function | NodeKind::Method);
        let Some(details) = self.details.as_object_mut() else {
            return;
        };
        // A default export is public: persist one visibility answer for every reader.
        if details.get(NodeDetailKey::DEFAULT_EXPORT) == Some(&Value::Bool(true)) {
            details.insert(NodeDetailKey::IS_PUBLIC.into(), Value::Bool(true));
        }
        details.retain(|key, value| match key.as_str() {
            "value_flow" => !value.is_null(),
            "bindings" | "rebindings" => !value.as_array().is_some_and(|values| values.is_empty()),
            // A persisted field `is_public: false` is the positive module-private fact;
            // producers omit it for restricted or unknown field visibility.
            "is_public" => value != &Value::Bool(false) || is_field,
            k if k == NodeDetailKey::ASYNC
                || k == NodeDetailKey::DEFAULT_EXPORT
                || k == "is_method"
                || k == "is_static" =>
            {
                value != &Value::Bool(false)
            }
            _ => true,
        });
        let keep_column = !is_callable
            || shares_line
            || details.keys().any(|key| key != "column")
            || details
                .get("column")
                .and_then(Value::as_u64)
                .is_some_and(|column| column > 0);
        if !keep_column {
            details.remove("column");
        }
        if details.is_empty() && self.native_semantic.is_none() {
            self.details = Value::Null;
        }
    }

    /// Drops the navigation projection, native semantics, and names kept only for stage storage.
    pub(crate) fn strip_navigation_data(&mut self) {
        self.details = Value::Null;
        self.native_semantic = None;
        self.name = String::new();
        self.qualname = String::new();
    }

    #[cfg(test)]
    fn semantic_field<T: serde::de::DeserializeOwned + Default>(&self, key: &str) -> T {
        self.details
            .get(key)
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default()
    }

    /// Extracts typed semantic metadata from node details.
    #[cfg(test)]
    pub(crate) fn semantic_meta(&self) -> NodeSemanticMeta {
        let bindings = self
            .semantic_entry(NodeDetailKey::BINDINGS)
            .map(|entry| entry.bindings.clone())
            .unwrap_or_else(|| self.semantic_field(NodeDetailKey::BINDINGS));
        let rebindings = self
            .semantic_entry(NodeDetailKey::REBINDINGS)
            .map(|entry| entry.rebindings.clone())
            .unwrap_or_else(|| self.semantic_field(NodeDetailKey::REBINDINGS));
        let receiver = self
            .details
            .get(NodeDetailKey::RECEIVER)
            .and_then(|v| v.as_str().map(str::to_owned));
        let receiver_type = self.receiver_type_text().map(str::to_owned);
        let receiver_hint = self
            .details
            .get(RECEIVER_HINT)
            .and_then(|v| v.as_str().map(str::to_owned));
        let param_types = self
            .semantic_entry(NodeDetailKey::PARAM_TYPES)
            .map(|entry| entry.param_types.iter().cloned().collect())
            .unwrap_or_else(|| self.semantic_field(NodeDetailKey::PARAM_TYPES));
        NodeSemanticMeta {
            bindings,
            rebindings,
            receiver,
            receiver_type,
            receiver_hint,
            param_types,
        }
    }

    /// Applies typed semantic metadata into node details.
    #[cfg(test)]
    pub(crate) fn apply_semantic_meta(&mut self, meta: NodeSemanticMeta) {
        self.native_semantic = None;
        if !self.details.is_object() {
            self.details = serde_json::json!({});
        }
        if let Some(details) = self.details.as_object_mut() {
            for (key, value) in [
                (
                    NodeDetailKey::BINDINGS,
                    (!meta.bindings.is_empty()).then(|| serde_json::json!(meta.bindings)),
                ),
                (
                    NodeDetailKey::REBINDINGS,
                    (!meta.rebindings.is_empty()).then(|| serde_json::json!(meta.rebindings)),
                ),
                (
                    NodeDetailKey::PARAM_TYPES,
                    (!meta.param_types.is_empty()).then(|| serde_json::json!(meta.param_types)),
                ),
                (NodeDetailKey::RECEIVER, meta.receiver.map(Value::String)),
                (
                    NodeDetailKey::RECEIVER_TYPE,
                    meta.receiver_type.map(|text| {
                        serde_json::json!(TypeAnnotation {
                            text,
                            expr: crate::semantic::types::primitives::TypeExpr::Unknown,
                        })
                    }),
                ),
                (RECEIVER_HINT, meta.receiver_hint.map(Value::String)),
            ] {
                if let Some(value) = value {
                    details.insert(key.into(), value);
                } else {
                    details.remove(key);
                }
            }
        }
    }
}

/// Test-only semantic-meta key; no production emitter, so it is not part of the closed detail vocabulary.
#[cfg(test)]
const RECEIVER_HINT: &str = "receiver_hint";

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Directed relationship between two indexed declarations.
pub struct Edge {
    /// Stable identifier of the source declaration.
    pub src: String,
    /// Stable identifier of the target declaration.
    pub dst: String,
    /// Relationship category, such as a call or import.
    pub kind: String,
    /// Workspace-relative path containing the occurrence.
    pub path: String,
    /// One-based source line of the occurrence.
    pub line: usize,
    /// Evidence expression captured at the occurrence.
    pub evidence: String,
    /// Resolution confidence or status.
    pub confidence: String,
}

impl Edge {
    /// Rewrites both endpoints through an old-to-new node id map.
    pub(crate) fn remap_endpoints(&mut self, ids: &std::collections::HashMap<String, String>) {
        for endpoint in [&mut self.src, &mut self.dst] {
            if let Some(id) = ids.get(endpoint.as_str()) {
                endpoint.clone_from(id);
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
/// Syntax evidence that helps resolve a reference or its receiver.
pub enum ReceiverHint {
    /// A typed component field admitted by a source-proven macro rule.
    ConfiguredTypedMember {
        /// Actual effective operation identity.
        origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin,
        /// Exact indexed field identity.
        field_id: crate::models::SymbolNodeId,
    },
    /// A callable result admitted by an existing component macro role.
    ConfiguredMacroCallable {
        /// Actual effective operation identity.
        origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin,
        /// Lexical producer whose shadowing invalidates this evidence.
        producer: String,
    },
    /// A reference whose interpretation was admitted by a finite extraction rule.
    ConfiguredReference {
        /// Actual effective pack and operation identity.
        origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin,
    },
    /// A named route key admitted by an effective extraction rule.
    NamedRoute {
        /// Authoritative originating manifest and rule.
        origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin,
        /// Literal route key, independent of display expression spelling.
        key: String,
    },
    /// Member access on a string literal receiver.
    StringLiteral {
        /// Accessed member name.
        member: String,
    },
    /// Member access on the result of a call.
    CallResult {
        /// Called expression that supplies the receiver.
        callee: String,
        /// Accessed member name.
        member: String,
    },
    /// Member access on a bounded, canonical typed call result.
    TypedCallResult {
        /// Canonical call expression and its original source evidence.
        #[serde(deserialize_with = "crate::semantic::types::validation::deserialize_typed_call")]
        value: crate::semantic::types::model::ValueExpr,
        /// Accessed member.
        member: String,
    },
    /// Member access on an object constructed by a call.
    ConstructorResult {
        /// Constructor expression that supplies the receiver.
        callee: String,
        /// Accessed member name.
        member: String,
    },
    /// Member access through the superclass receiver.
    Super {
        /// Accessed member name.
        member: String,
    },
    /// Vue template identifier declared by the same file's script setup.
    VueSetupBinding,
    /// Custom Vue template element, distinct from a JavaScript expression.
    VueComponentTag,
    /// Vue template member proven by a same-file typed `defineProps` declaration.
    VueTypedPropMember {
        /// Stable ID of the indexed type-literal property.
        field_id: crate::models::SymbolNodeId,
    },
    /// Call through a proven same-file `defineEmits` setup binding.
    VueSetupMacroCallable,
    /// Legacy runtime-callable hint; current runtime admission requires an effective rule.
    VueSetupRuntimeCallable,
    /// TypeScript import binding available only in a type position.
    TypeOnlyImport,
    /// Exact synchronous classic script source declared by an HTML script tag.
    HtmlClassicScriptSource,
    /// Rust call, struct-field, or array-element argument checked for lexical shadowing.
    CallableArg,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Unlinked source reference awaiting cross-file resolution.
pub struct Reference {
    /// Stable identifier of the containing declaration.
    pub source: String,
    /// Referenced source expression.
    pub expression: String,
    /// Reference category used by the linker.
    pub kind: String,
    /// One-based source line.
    pub line: usize,
    #[serde(default)]
    /// Byte column within the source line.
    pub column: usize,
    /// Import alias when the source binds another name.
    pub alias: Option<String>,
    /// Imported module path when known.
    pub module: Option<String>,
    #[serde(default)]
    /// Whether resolution depends on runtime behavior.
    pub dynamic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Syntax-derived receiver evidence, if available.
    pub receiver_hint: Option<ReceiverHint>,
}

impl Reference {
    /// Builds a plain (non-import, non-dynamic) reference fact.
    pub(crate) fn plain(
        source: impl Into<String>,
        expression: impl Into<String>,
        kind: &str,
        line: usize,
        column: usize,
        receiver_hint: Option<ReceiverHint>,
    ) -> Self {
        Self {
            source: source.into(),
            expression: expression.into(),
            kind: kind.into(),
            line,
            column,
            alias: None,
            module: None,
            dynamic: false,
            receiver_hint,
        }
    }

    pub fn position(&self) -> crate::semantic::types::primitives::SourcePosition {
        crate::semantic::types::primitives::SourcePosition {
            line: self.line,
            column: self.column,
        }
    }

    pub fn set_column(&mut self, column: usize) {
        self.column = column;
    }

    /// Marks the reference as resolvable without runtime behavior.
    pub fn mark_static(&mut self) {
        self.dynamic = false;
    }

    /// Records `hint` as the syntax-derived receiver evidence.
    pub fn set_receiver_hint(&mut self, hint: impl Into<Option<ReceiverHint>>) {
        self.receiver_hint = hint.into();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Source-scoped extraction or linking diagnostic.
pub struct Diagnostic {
    /// Workspace-relative source path.
    pub path: String,
    /// One-based source line.
    pub line: usize,
    /// Human-readable diagnostic message.
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Indexed documentation section with extracted invariant and symbol links.
pub struct DocSection {
    /// Stable section identifier.
    pub doc_id: acdd_core::contracts::ids::DocId,
    /// Workspace-relative document path.
    pub path: String,
    /// Heading for this section.
    pub section_title: String,
    /// Document classification.
    pub doc_type: String,
    /// Section body used for search and inspection.
    pub content: String,
    /// Invariant statements extracted from the section.
    pub invariants: Vec<String>,
    /// Symbol references named in the section.
    pub referenced_symbols: Vec<String>,
    /// Source modification time used for freshness checks.
    pub mtime: f64,
    /// Source document size in bytes.
    pub size: u64,
    /// Whether the section expresses an invariant.
    pub is_invariant: bool,
}

impl DocSection {
    /// Moves the stored body (content and invariants) out, leaving a lean section.
    pub fn take_body(&mut self) -> (String, Vec<String>) {
        (
            std::mem::take(&mut self.content),
            std::mem::take(&mut self.invariants),
        )
    }

    /// Puts back a body taken by [`DocSection::take_body`].
    pub fn restore_body(&mut self, content: String, invariants: Vec<String>) {
        self.content = content;
        self.invariants = invariants;
    }

    /// Stamps the modification time in seconds.
    pub fn touch(&mut self, mtime: f64) {
        self.mtime = mtime;
    }
}

/// Normalized AST statement unit extracted inside a callable body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatementFingerprint {
    /// Deterministic 64-bit hash of the normalized AST token sequence (excluding comments/trivia).
    pub hash: u64,
    /// Deterministic 64-bit hash of the literal-masked (`$str`/`$num`) AST token sequence.
    #[serde(default)]
    pub skeleton_hash: u64,
    /// One-based starting source line of the statement.
    pub line: usize,
    /// One-based ending source line of the statement.
    pub end_line: usize,
    /// Number of non-trivia AST tokens in the normalized statement.
    pub token_count: usize,
}

/// Ordered AST statement fingerprints belonging to one indexed callable declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallableFingerprints {
    /// Stable symbol ID of the owning callable (`Node.id`).
    pub node_id: crate::models::SymbolNodeId,
    /// Normalized statements in source order.
    pub statements: Vec<StatementFingerprint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Resolution outcome for an import or reference expression.
pub struct Coverage {
    /// Workspace-relative source path.
    pub path: String,
    /// One-based source line.
    pub line: usize,
    /// Expression evaluated by the linker.
    pub expression: String,
    /// Resolution state such as `resolved`, `external`, or `unresolved`.
    pub status: String,
    /// Evidence for the resolution state.
    pub evidence: String,
}

#[derive(Debug, Clone, Default)]
/// Linked graph and resolution coverage ready for persistence.
pub struct Graph {
    /// Resolved relationships.
    pub edges: Vec<Edge>,
    /// Resolution outcomes for source references.
    pub coverage: Vec<Coverage>,
}

/// Computes the deterministic FNV-1a 64-bit hash used for indexed identifiers.
pub use acdd_core::format::hash::stable_hash64;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn node_semantic_meta_roundtrips_with_node_details() {
        let meta = NodeSemanticMeta {
            bindings: vec!["foo".into(), "bar".into()],
            rebindings: vec!["baz".into()],
            receiver: Some("(s *Service)".into()),
            receiver_type: Some("Service".into()),
            receiver_hint: Some("Service".into()),
            param_types: BTreeMap::from([(
                "arg".into(),
                TypeAnnotation {
                    text: "str".into(),
                    expr: crate::semantic::types::primitives::TypeExpr::Unknown,
                },
            )]),
        };
        let serialized = serde_json::to_vec(&meta).unwrap();
        let deserialized: NodeSemanticMeta = serde_json::from_slice(&serialized).unwrap();
        assert_eq!(meta, deserialized);

        let mut node = Node {
            native_semantic: None,
            id: "func:foo".into(),
            path: "src/foo.go".into(),
            language: crate::models::tags::LanguageId::Go,
            kind: crate::models::tags::NodeKind::Method,
            name: "foo".into(),
            qualname: "Service.foo".into(),
            line: 1,
            end_line: 5,
            is_test: false,
            generated: false,
            details: json!({
                "receiver": "(s *Service)",
                "receiver_type": "Service"
            }),
        };
        node.apply_semantic_meta(meta.clone());
        assert_eq!(node.semantic_meta(), meta);

        node.apply_semantic_meta(NodeSemanticMeta::default());
        assert_eq!(node.semantic_meta(), NodeSemanticMeta::default());
        for key in [
            NodeDetailKey::BINDINGS,
            NodeDetailKey::REBINDINGS,
            NodeDetailKey::RECEIVER,
            NodeDetailKey::RECEIVER_TYPE,
            RECEIVER_HINT,
            NodeDetailKey::PARAM_TYPES,
        ] {
            assert!(node.detail_get(key).is_none());
        }
        node.set_detail(NodeDetailKey::VALUE_FLOW, Value::Null);
        assert_eq!(
            node.detail_get(NodeDetailKey::VALUE_FLOW),
            Some(&Value::Null)
        );
    }
}
