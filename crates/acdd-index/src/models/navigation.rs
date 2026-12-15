//! Serialized navigation projection of a node and its documentation details.

use super::details::NodeDetailKey;
use super::semantic::{NodeSemanticEntry, ParameterTypesView};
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
            skip_inline_docs: true,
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
    skip_inline_docs: bool,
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
            if (self.persisted && key == NodeDetailKey::ENTRYPOINT_BASE)
                || (self.clear_entrypoint && key == NodeDetailKey::ENTRYPOINT)
                || (self.skip_inline_docs
                    && matches!(key.as_str(), NodeDetailKey::DOC | NodeDetailKey::DOCSTRING))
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
            map.serialize_entry(key, value)?;
        }
        Ok((return_written, entrypoint_written))
    }

    /// Writes the native semantic fields that no persisted detail already carries.
    fn serialize_semantic_entries<M: serde::ser::SerializeMap>(
        &self,
        semantic: &NodeSemanticEntry,
        details: Option<&serde_json::Map<String, Value>>,
        map: &mut M,
    ) -> Result<(), M::Error> {
        let has_detail = |key: &str| details.is_some_and(|details| details.contains_key(key));
        if semantic.has(NodeDetailKey::BINDINGS) && !has_detail(NodeDetailKey::BINDINGS) {
            map.serialize_entry(NodeDetailKey::BINDINGS, &semantic.bindings)?;
        }
        if semantic.has(NodeDetailKey::REBINDINGS) && !has_detail(NodeDetailKey::REBINDINGS) {
            map.serialize_entry(NodeDetailKey::REBINDINGS, &semantic.rebindings)?;
        }
        if semantic.has(NodeDetailKey::PARAM_TYPES) && !has_detail(NodeDetailKey::PARAM_TYPES) {
            map.serialize_entry(NodeDetailKey::PARAM_TYPES, &ParameterTypesView(semantic))?;
        }
        let tests = semantic.string_tests.as_ref();
        if let Some(tests) = tests.filter(|_| !has_detail(NodeDetailKey::STRING_TESTS)) {
            map.serialize_entry(NodeDetailKey::STRING_TESTS, tests)?;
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
            self.serialize_semantic_entries(semantic, details, &mut map)?;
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
