use super::string_test_facts::StringTests;
use acdd_core::contracts::facts::NodeDetailKey;
use serde::{Serialize, Serializer};
use serde_json::Value;

#[derive(Clone, Debug, Default)]
#[doc(hidden)]
pub struct NodeSemanticEntry {
    pub bindings: Vec<String>,
    pub rebindings: Vec<String>,
    pub param_types: Vec<(String, String)>,
    pub(crate) admitted: u8,
    /// Typed per-callable string-test facts, projected under [`NodeDetailKey::STRING_TESTS`].
    pub string_tests: Option<StringTests>,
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
            if incoming.string_tests.is_some() {
                self.string_tests = incoming.string_tests;
            }
        }
    };
}

pub(crate) fn take_strings(values: Vec<Value>) -> Vec<String> {
    values
        .into_iter()
        .map(|value| match value {
            Value::String(value) => value,
            _ => unreachable!(),
        })
        .collect()
}

pub(crate) fn take_string_pairs(fields: serde_json::Map<String, Value>) -> Vec<(String, String)> {
    fields
        .into_iter()
        .map(|(key, value)| match value {
            Value::String(value) => (key, value),
            _ => unreachable!(),
        })
        .collect()
}

impl NodeSemanticEntry {
    semantic_fields!("bindings" => 1 => bindings, "rebindings" => 2 => rebindings, "param_types" => 4 => param_types);

    /// Whether the entry carries no admitted field and no typed fact.
    pub(crate) fn is_empty(&self) -> bool {
        self.admitted == 0 && self.string_tests.is_none()
    }

    pub fn binding_names(&self) -> Option<&[String]> {
        self.has(NodeDetailKey::BINDINGS)
            .then_some(self.bindings.as_slice())
    }

    pub fn rebinding_names(&self) -> Option<&[String]> {
        self.has(NodeDetailKey::REBINDINGS)
            .then_some(self.rebindings.as_slice())
    }

    pub fn parameter_types(&self) -> Option<&[(String, String)]> {
        self.has(NodeDetailKey::PARAM_TYPES)
            .then_some(self.param_types.as_slice())
    }

    pub fn with_parameters(param_types: std::collections::BTreeMap<String, String>) -> Self {
        Self {
            param_types: param_types.into_iter().collect(),
            admitted: 4,
            ..Default::default()
        }
    }

    pub fn parameters(&self) -> impl Iterator<Item = (&str, &str)> {
        self.param_types
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
    }

    pub fn view(&self) -> impl Serialize + '_ {
        NodeSemanticDto::new(Some(self)).expect("semantic entry has admitted fields")
    }
}

pub struct ParameterTypesView<'a>(pub &'a NodeSemanticEntry);

impl Serialize for ParameterTypesView<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.parameters())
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub string_tests: Option<&'a StringTests>,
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
            string_tests: entry.string_tests.as_ref(),
        };
        view.has_any().then_some(view)
    }

    fn has_any(&self) -> bool {
        self.bindings.is_some()
            || self.rebindings.is_some()
            || self.param_types.is_some()
            || self.string_tests.is_some()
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
        if base.contains_key(NodeDetailKey::STRING_TESTS) {
            view.string_tests = None;
        }
        view.has_any().then_some(view)
    }
}
