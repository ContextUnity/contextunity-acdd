//! Serialized navigation projection of a node and its documentation details.

use super::details::NodeDetailKey;
use super::semantic::{CompactParameterTypesView, NodeSemanticEntry, ParameterTypesView};
use super::types::Node;
use serde::Serialize;
use serde_json::Value;

impl Node {
    pub(crate) fn navigation_details_with_documentation<'a>(
        &'a self,
        documentation: &'a Value,
    ) -> NavigationDetails<'a> {
        let map = documentation.as_object();
        self.navigation_details(
            map.and_then(|map| map.get(NodeDetailKey::DOC)),
            map.and_then(|map| map.get(NodeDetailKey::DOCSTRING)),
            map.is_some(),
        )
    }

    pub(crate) fn navigation_details_with_doc_fields<'a>(
        &'a self,
        doc: Option<&'a Value>,
        docstring: Option<&'a Value>,
    ) -> NavigationDetails<'a> {
        self.navigation_details(doc, docstring, doc.is_some() || docstring.is_some())
    }

    fn navigation_details<'a>(
        &'a self,
        doc: Option<&'a Value>,
        docstring: Option<&'a Value>,
        has_doc_object: bool,
    ) -> NavigationDetails<'a> {
        NavigationDetails {
            node: self,
            doc,
            docstring,
            has_doc_object,
            return_type: None,
            entrypoint: None,
            persisted: false,
            clear_entrypoint: false,
        }
    }
}

pub(crate) struct NavigationDetails<'a> {
    node: &'a Node,
    doc: Option<&'a Value>,
    docstring: Option<&'a Value>,
    has_doc_object: bool,
    return_type: Option<&'a str>,
    entrypoint: Option<&'a str>,
    persisted: bool,
    clear_entrypoint: bool,
}

impl<'a> NavigationDetails<'a> {
    pub fn persisted(
        mut self,
        return_type: Option<&'a str>,
        entrypoint: Option<&'a str>,
        clear_entrypoint: bool,
    ) -> Self {
        self.return_type = return_type;
        self.entrypoint = entrypoint;
        self.persisted = true;
        self.clear_entrypoint = clear_entrypoint;
        self
    }
}

impl NavigationDetails<'_> {
    fn serialize_details_entries<M: serde::ser::SerializeMap>(
        &self,
        details: &serde_json::Map<String, Value>,
        map: &mut M,
    ) -> Result<(bool, bool), M::Error> {
        let mut return_written = false;
        let mut entrypoint_written = false;
        for (key, value) in details {
            if (self.persisted && persisted_omits_detail(key))
                || (self.clear_entrypoint && key == NodeDetailKey::ENTRYPOINT)
                || matches!(key.as_str(), NodeDetailKey::DOC | NodeDetailKey::DOCSTRING)
                || (!matches!(
                    key.as_str(),
                    NodeDetailKey::BINDINGS
                        | NodeDetailKey::REBINDINGS
                        | NodeDetailKey::PARAM_TYPES
                ) && !include_navigation_detail(key, value))
            {
                continue;
            }
            if key == NodeDetailKey::RETURN_TYPE {
                if let Some(return_type) = self.return_type {
                    map.serialize_entry(key, return_type)?;
                    return_written = true;
                    continue;
                }
            }
            if key == NodeDetailKey::ENTRYPOINT {
                if let Some(entrypoint) = self.entrypoint {
                    map.serialize_entry(key, entrypoint)?;
                    entrypoint_written = true;
                    continue;
                }
            }
            if self.persisted && serialize_compact_persisted_entry(key, value, map)? {
                continue;
            }
            map.serialize_entry(key, value)?;
        }
        Ok((return_written, entrypoint_written))
    }

    /// Writes the native semantic fields that no persisted detail already carries.
    fn serialize_semantic_entries<M: serde::ser::SerializeMap>(
        semantic: &NodeSemanticEntry,
        details: Option<&serde_json::Map<String, Value>>,
        persisted: bool,
        map: &mut M,
    ) -> Result<(), M::Error> {
        let has_detail = |key: &str| details.is_some_and(|details| details.contains_key(key));
        if !persisted {
            if semantic.has(NodeDetailKey::BINDINGS) && !has_detail(NodeDetailKey::BINDINGS) {
                map.serialize_entry(NodeDetailKey::BINDINGS, &semantic.bindings)?;
            }
            if semantic.has(NodeDetailKey::REBINDINGS) && !has_detail(NodeDetailKey::REBINDINGS) {
                map.serialize_entry(NodeDetailKey::REBINDINGS, &semantic.rebindings)?;
            }
        }
        if semantic.has(NodeDetailKey::PARAM_TYPES) && !has_detail(NodeDetailKey::PARAM_TYPES) {
            if persisted {
                map.serialize_entry(
                    NodeDetailKey::PARAM_TYPES,
                    &CompactParameterTypesView(semantic),
                )?;
            } else {
                map.serialize_entry(NodeDetailKey::PARAM_TYPES, &ParameterTypesView(semantic))?;
            }
        }
        Ok(())
    }
}

impl Serialize for NavigationDetails<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let details = self.node.details.as_object();
        let semantic = self.node.native_semantic.as_deref();
        if details.is_none() && !self.has_doc_object && semantic.is_none() {
            if let Some(entrypoint) = self.entrypoint {
                if !self.node.details.is_null() || self.return_type.is_none() {
                    let original = serde_json::to_string(&self.node.details)
                        .map_err(serde::ser::Error::custom)?;
                    let mut map = serializer.serialize_map(Some(2))?;
                    map.serialize_entry(NodeDetailKey::ENTRYPOINT_ORIGINAL_JSON, &original)?;
                    map.serialize_entry(NodeDetailKey::ENTRYPOINT, entrypoint)?;
                    return map.end();
                }
            } else if self.return_type.is_none() || !self.node.details.is_null() {
                return self.node.details.serialize(serializer);
            }
        }
        let mut map = serializer.serialize_map(None)?;
        let (return_written, entrypoint_written) = if let Some(details) = details {
            self.serialize_details_entries(details, &mut map)?
        } else {
            (false, false)
        };
        if let Some(semantic) = semantic {
            Self::serialize_semantic_entries(semantic, details, self.persisted, &mut map)?;
        }
        for (key, value) in [
            (NodeDetailKey::DOC, self.doc),
            (NodeDetailKey::DOCSTRING, self.docstring),
        ] {
            if let Some(value) = value.filter(|value| include_navigation_detail(key, value)) {
                map.serialize_entry(key, value)?;
            }
        }
        if let Some(return_type) = self.return_type.filter(|_| !return_written) {
            map.serialize_entry(NodeDetailKey::RETURN_TYPE, return_type)?;
        }
        if let Some(entrypoint) = self.entrypoint.filter(|_| !entrypoint_written) {
            map.serialize_entry(NodeDetailKey::ENTRYPOINT, entrypoint)?;
        }
        map.end()
    }
}

/// Transient linker payloads and verbose `TypeExpr` ASTs live in `local_facts`, not `nodes.details`.
fn persisted_omits_detail(key: &str) -> bool {
    matches!(
        key,
        NodeDetailKey::ENTRYPOINT_BASE
            | NodeDetailKey::CALL_SITES
            | NodeDetailKey::CALL_SITES_TRUNCATED
            | NodeDetailKey::CALL_SITES_UNRECORDED
            | NodeDetailKey::BINDINGS
            | NodeDetailKey::REBINDINGS
            | NodeDetailKey::ASSIGNMENT_EVENTS
    )
}

const MAX_DECORATOR_LEN: usize = 120;

fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(MAX_DECORATOR_LEN + 8));
    let mut prev_ws = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Bound oversized or multiline decorator arguments while preserving complete callee/marker identity.
/// Bare decorators (no `'('`) and long callee heads (up to and including `'('`) are never truncated.
fn compact_decorator(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() <= MAX_DECORATOR_LEN && !trimmed.contains(['\n', '\r']) {
        return trimmed.to_owned();
    }
    let collapsed = collapse_whitespace(trimmed);
    let Some(open) = collapsed.find('(') else {
        return collapsed;
    };
    let head = &collapsed[..=open];
    let args = &collapsed[open + 1..];
    if args.len() <= MAX_DECORATOR_LEN {
        return collapsed;
    }
    let suffix = if collapsed.ends_with(')') {
        "...)"
    } else {
        "..."
    };
    let cut = floor_char_boundary(args, MAX_DECORATOR_LEN.saturating_sub(suffix.len()));
    let mut out = String::with_capacity(head.len() + cut + suffix.len());
    out.push_str(head);
    out.push_str(&args[..cut]);
    out.push_str(suffix);
    out
}

#[derive(Serialize)]
struct TextOnly<'a> {
    text: &'a str,
}

fn compact_annotation_text(value: &Value) -> Option<&str> {
    value.get("text").and_then(Value::as_str)
}

/// Compact persisted `nodes.details` projection for type annotations and decorators.
/// Leaves `impl_trait` intact for `db/traversal/duplicates/provenance.rs` (`$.impl_trait.expr.segments`).
fn serialize_compact_persisted_entry<M: serde::ser::SerializeMap>(
    key: &str,
    value: &Value,
    map: &mut M,
) -> Result<bool, M::Error> {
    if key == NodeDetailKey::DECORATORS {
        if let Some(items) = value.as_array() {
            struct CompactDecorators<'a>(&'a [Value]);
            impl Serialize for CompactDecorators<'_> {
                fn serialize<S: serde::Serializer>(
                    &self,
                    serializer: S,
                ) -> Result<S::Ok, S::Error> {
                    use serde::ser::SerializeSeq;
                    let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
                    for item in self.0 {
                        if let Some(raw) = item.as_str() {
                            seq.serialize_element(&compact_decorator(raw))?;
                        } else {
                            seq.serialize_element(item)?;
                        }
                    }
                    seq.end()
                }
            }
            map.serialize_entry(key, &CompactDecorators(items))?;
            return Ok(true);
        }
        return Ok(false);
    }
    if key == NodeDetailKey::PARAM_TYPES {
        if let Some(params) = value.as_object() {
            struct CompactParamMap<'a>(&'a serde_json::Map<String, Value>);
            impl Serialize for CompactParamMap<'_> {
                fn serialize<S: serde::Serializer>(
                    &self,
                    serializer: S,
                ) -> Result<S::Ok, S::Error> {
                    use serde::ser::SerializeMap;
                    let mut out = serializer.serialize_map(None)?;
                    for (name, val) in self.0 {
                        if let Some(text) = compact_annotation_text(val) {
                            out.serialize_entry(name, &TextOnly { text })?;
                        } else if val.is_string() {
                            out.serialize_entry(name, val)?;
                        }
                    }
                    out.end()
                }
            }
            map.serialize_entry(key, &CompactParamMap(params))?;
            return Ok(true);
        }
        return Ok(false);
    }
    if matches!(
        key,
        NodeDetailKey::RETURN_TYPE
            | NodeDetailKey::RECEIVER_TYPE
            | NodeDetailKey::ALIAS_TARGET
            | "field_type"
    ) {
        if let Some(text) = compact_annotation_text(value) {
            map.serialize_entry(key, &TextOnly { text })?;
            return Ok(true);
        }
        if value.is_object() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn include_navigation_detail(key: &str, value: &Value) -> bool {
    !matches!(
        key,
        NodeDetailKey::VALUE_FLOW
            | NodeDetailKey::BINDINGS
            | NodeDetailKey::REBINDINGS
            | NodeDetailKey::PARAM_TYPES
            | NodeDetailKey::COLUMN
            | NodeDetailKey::SEMANTIC_FACTS
            | NodeDetailKey::NAMED_DEFINITION_UNCERTAINTIES
            | NodeDetailKey::NAMED_DEFINITION_UNCERTAINTY_FAULT
    ) && !value.is_null()
        && !value.as_str().is_some_and(str::is_empty)
        && !value.as_array().is_some_and(Vec::is_empty)
        && !(matches!(key, NodeDetailKey::ASYNC | NodeDetailKey::DEFAULT_EXPORT)
            && value == &Value::Bool(false))
}
