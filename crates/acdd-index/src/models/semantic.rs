use crate::semantic::types::primitives::TypeAnnotation;
use acdd_core::contracts::facts::NodeDetailKey;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;

#[derive(Clone, Debug, Default)]
#[doc(hidden)]
pub struct NodeSemanticEntry {
    pub bindings: Vec<String>,
    pub rebindings: Vec<String>,
    pub param_types: Vec<(String, TypeAnnotation)>,
    pub(crate) admitted: u8,
}

macro_rules! semantic_fields {
    ($($key:literal => $bit:literal => $field:ident),+ $(,)?) => {
        pub(crate) const SEMANTIC_FIELDS: &[(&'static str, u8)] = &[$(($key, $bit)),+];

        pub fn has(&self, key: &str) -> bool {
            match key { $($key => self.admitted & $bit != 0,)+ _ => false }
        }

        pub fn merge_from(&mut self, incoming: Self) {
            $(if incoming.admitted & $bit != 0 {
                self.$field.extend(incoming.$field);
                self.admitted |= $bit;
            })+
        }
    };
}

fn take_strings(values: Vec<Value>) -> Vec<String> {
    values
        .into_iter()
        .map(|value| match value {
            Value::String(value) => value,
            _ => unreachable!(),
        })
        .collect()
}

fn take_annotation_pairs(fields: serde_json::Map<String, Value>) -> Vec<(String, TypeAnnotation)> {
    fields
        .into_iter()
        .map(|(key, value)| {
            (
                key,
                serde_json::from_value(value).expect("admitted annotation"),
            )
        })
        .collect()
}

impl NodeSemanticEntry {
    semantic_fields!("bindings" => 1 => bindings, "rebindings" => 2 => rebindings, "param_types" => 4 => param_types);

    /// Whether the entry carries no admitted field.
    pub(crate) fn is_empty(&self) -> bool {
        self.admitted == 0
    }

    pub fn binding_names(&self) -> Option<&[String]> {
        self.has(NodeDetailKey::BINDINGS)
            .then_some(self.bindings.as_slice())
    }

    pub fn rebinding_names(&self) -> Option<&[String]> {
        self.has(NodeDetailKey::REBINDINGS)
            .then_some(self.rebindings.as_slice())
    }

    pub fn parameter_types(&self) -> Option<&[(String, TypeAnnotation)]> {
        self.has(NodeDetailKey::PARAM_TYPES)
            .then_some(self.param_types.as_slice())
    }

    pub fn with_parameters(
        param_types: std::collections::BTreeMap<String, TypeAnnotation>,
    ) -> Self {
        Self {
            param_types: param_types.into_iter().collect(),
            admitted: 4,
            ..Default::default()
        }
    }

    pub fn parameters(&self) -> impl Iterator<Item = (&str, &TypeAnnotation)> {
        self.param_types
            .iter()
            .map(|(key, value)| (key.as_str(), value))
    }

    pub fn view(&self) -> impl Serialize + '_ {
        NodeSemanticDto::new(Some(self)).expect("semantic entry has admitted fields")
    }
}

pub(crate) struct ParameterTypesView<'a>(pub &'a NodeSemanticEntry);

impl Serialize for ParameterTypesView<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.parameters())
    }
}

/// Compact persisted projection of parameter types: `{ name: { "text": display_text } }`.
pub(crate) struct CompactParameterTypesView<'a>(pub &'a NodeSemanticEntry);

impl Serialize for CompactParameterTypesView<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct TextOnly<'t> {
            text: &'t str,
        }
        serializer.collect_map(self.0.parameters().map(|(name, annotation)| {
            (
                name,
                TextOnly {
                    text: &annotation.text,
                },
            )
        }))
    }
}

#[derive(Serialize)]
pub(crate) struct NodeSemanticDto<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bindings: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rebindings: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub param_types: Option<ParameterTypesView<'a>>,
}

impl<'a> NodeSemanticDto<'a> {
    pub fn new(entry: Option<&'a NodeSemanticEntry>) -> Option<Self> {
        let entry = entry?;
        let view = Self {
            bindings: entry.binding_names(),
            rebindings: entry.rebinding_names(),
            param_types: entry
                .has("param_types")
                .then_some(ParameterTypesView(entry)),
        };
        view.has_any().then_some(view)
    }

    fn has_any(&self) -> bool {
        self.bindings.is_some() || self.rebindings.is_some() || self.param_types.is_some()
    }

    pub fn filtered_for_base(
        entry: Option<&'a NodeSemanticEntry>,
        base: &serde_json::Map<String, Value>,
    ) -> Option<Self> {
        let mut view = Self::new(entry)?;
        if base.contains_key("bindings") {
            view.bindings = None;
        }
        if base.contains_key("rebindings") {
            view.rebindings = None;
        }
        if base.contains_key("param_types") {
            view.param_types = None;
        }
        view.has_any().then_some(view)
    }
}

impl NodeSemanticEntry {
    /// Moves well-typed semantic entries of `details` into `native`; ill-typed ones stay in `details`
    /// and withdraw the matching native field.
    pub(crate) fn ingest(details: &mut Value, native: &mut Option<Box<Self>>) {
        let Some(details) = details.as_object_mut() else {
            return;
        };
        for &(key, bit) in Self::SEMANTIC_FIELDS {
            let Some(value) = details.remove(key) else {
                continue;
            };
            if value.is_null() && native.as_deref().is_some_and(|entry| entry.has(key)) {
                continue;
            }
            if !Self::admits(key, &value) {
                details.insert(key.to_owned(), value);
                if let Some(entry) = native.as_mut() {
                    entry.revoke(key, bit);
                }
                continue;
            }
            let empty = value.as_array().is_some_and(Vec::is_empty)
                || value.as_object().is_some_and(serde_json::Map::is_empty);
            if empty && native.is_none() {
                details.insert(key.to_owned(), value);
                continue;
            }
            native
                .get_or_insert_with(Default::default)
                .admit(key, bit, value);
        }
    }

    /// Whether a semantic detail value has the typed shape this entry stores.
    fn admits(key: &str, value: &Value) -> bool {
        match (key, value) {
            (NodeDetailKey::PARAM_TYPES, Value::Object(fields)) => fields
                .values()
                .all(|value| TypeAnnotation::deserialize(value).is_ok()),
            (NodeDetailKey::BINDINGS | NodeDetailKey::REBINDINGS, Value::Array(values)) => {
                values.iter().all(Value::is_string)
            }
            _ => false,
        }
    }

    /// Withdraws an admitted field whose detail value no longer has its typed shape.
    fn revoke(&mut self, key: &str, bit: u8) {
        self.admitted &= !bit;
        match key {
            NodeDetailKey::BINDINGS => self.bindings.clear(),
            NodeDetailKey::REBINDINGS => self.rebindings.clear(),
            _ => self.param_types.clear(),
        }
    }

    /// Admits a detail value that [`Self::admits`] accepted.
    fn admit(&mut self, key: &str, bit: u8, value: Value) {
        self.admitted |= bit;
        match (key, value) {
            (NodeDetailKey::PARAM_TYPES, Value::Object(fields)) => {
                self.param_types = take_annotation_pairs(fields)
            }
            (NodeDetailKey::BINDINGS, Value::Array(values)) => self.bindings = take_strings(values),
            (NodeDetailKey::REBINDINGS, Value::Array(values)) => {
                self.rebindings = take_strings(values)
            }
            _ => unreachable!(),
        }
    }
}
