//! Command slots, proof contracts, guidance entries, contours, checks, and context lenses.

use crate::types::RejectionKind;
use acdd_core::schema::SchemaDef;
use schemars::JsonSchema;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Configuration of test-target filtering (`test_filter:`) on a command definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum TestFilterConfig {
    /// Explicitly enable (`true`, using `"{test}"`) or disable (`false`) `--test`.
    Enabled(bool),
    /// Filter template containing `{test}` (e.g. `"-- {test}"` or `"{test}"`).
    Template(String),
}

impl<'de> Deserialize<'de> for TestFilterConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Helper {
            Bool(bool),
            Str(String),
        }

        match Helper::deserialize(deserializer)? {
            Helper::Bool(b) => Ok(Self::Enabled(b)),
            Helper::Str(s) => Ok(Self::Template(s)),
        }
    }
}

/// Detailed shell command configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailedCommandDef {
    /// Shell command template (may contain at most one `{test_filter}`).
    pub command: String,
    /// Optional human-readable description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Optional per-command timeout override in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    /// Optional `--test` filter template or boolean flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_filter: Option<TestFilterConfig>,
    /// Optional path-pattern to `{scope_target}` argument mappings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scope_args_by_pattern: BTreeMap<String, String>,
}

/// Pattern-matched command entry preserving YAML declaration order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternCommandEntry {
    /// Workspace-relative glob pattern matched against node scope paths.
    pub pattern: String,
    /// Shell command template executed when this pattern wins.
    pub command: String,
    /// Optional description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Optional timeout override in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    /// Optional `--test` filter template or boolean flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_filter: Option<TestFilterConfig>,
    /// Optional path-pattern to `{scope_target}` argument mappings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scope_args_by_pattern: BTreeMap<String, String>,
    /// When `true`, runs once after all matched pattern invocations instead of competing per path.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub post_always: bool,
}

/// Command slot definition (`unbound: true`, `Script`, `Detailed`, or `Pattern`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum CommandDef {
    /// Abstract command slot declared in `code.yaml` requiring project override before run binding.
    Unbound {
        /// Must be `true`.
        unbound: bool,
        /// Optional description explaining what command to bind.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
    },
    /// Simple shell command string.
    Script(String),
    /// Structured command configuration.
    Detailed(Box<DetailedCommandDef>),
    /// Ordered pattern-matched command entries (selected by glob specificity, then YAML order).
    Pattern(Vec<PatternCommandEntry>),
}

/// Built-in closed proof kinds admitted in `v2` profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofKind {
    /// No typed proof required beyond gate execution/submission rules.
    None,
    /// Passing command verification proof (`exit_code == 0`).
    Command,
    /// Domain provider `call: <domain>.<action>` proof.
    Call,
    /// Independent cognitive review proof requiring `role` + non-empty `contours`.
    Review,
}

impl ProofKind {
    /// Wire name of this proof kind.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Command => "command",
            Self::Call => "call",
            Self::Review => "review",
        }
    }

    fn from_name(raw: &str) -> Result<Option<Self>, &'static str> {
        match raw {
            "none" => Ok(Some(Self::None)),
            "command" => Ok(Some(Self::Command)),
            "call" => Ok(Some(Self::Call)),
            "review" => Ok(Some(Self::Review)),
            "contract" => Err(
                "legacy proof kind 'contract' is removed in v0.6.2 (author seam tests in build)",
            ),
            "seam_test" | "delivery" => {
                Err("legacy proof kinds 'seam_test' and 'delivery' are removed in v2 profiles")
            }
            _ => Ok(None),
        }
    }
}

/// Gate proof specification (`none`, `command`, `call`, `review`, catalog name, or `{ scheme }`).
#[derive(Debug, Clone, PartialEq)]
pub enum ProofDef {
    /// Built-in proof behavior (defaults to `ProofKind::None`).
    Kind(ProofKind),
    /// Inline recursive JSON schema (`proof: { scheme: ..., rejection_kinds?: [...] }`).
    Scheme {
        /// Evidence schema validated against `--evidence`.
        scheme: Box<SchemaDef>,
        /// Optional rejection kinds emitted by gates using this inline proof.
        rejection_kinds: Vec<RejectionKind>,
    },
    /// Reference to a named schema in `profile.proofs`.
    Named(String),
    /// Catalog proof resolved during profile resolution.
    ResolvedNamed {
        /// Catalog entry name.
        name: String,
        /// Resolved schema from `profile.proofs`.
        schema: Box<SchemaDef>,
    },
}

impl Default for ProofDef {
    fn default() -> Self {
        Self::Kind(ProofKind::None)
    }
}

impl Serialize for ProofDef {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Kind(k) => serializer.serialize_str(k.as_str()),
            Self::Named(name) | Self::ResolvedNamed { name, .. } => serializer.serialize_str(name),
            Self::Scheme {
                scheme,
                rejection_kinds,
            } => {
                use serde::ser::SerializeMap;
                let len = if rejection_kinds.is_empty() { 1 } else { 2 };
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("scheme", scheme)?;
                if !rejection_kinds.is_empty() {
                    map.serialize_entry("rejection_kinds", rejection_kinds)?;
                }
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for ProofDef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct SchemeRepr {
            scheme: Box<SchemaDef>,
            #[serde(default)]
            rejection_kinds: Vec<RejectionKind>,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Null,
            Name(String),
            Scheme(SchemeRepr),
        }

        match Repr::deserialize(deserializer)? {
            Repr::Null => Ok(Self::Kind(ProofKind::None)),
            Repr::Name(raw) => {
                let name = raw.trim();
                if name.is_empty() {
                    return Err(de::Error::custom("proof name cannot be empty"));
                }
                match ProofKind::from_name(name) {
                    Ok(Some(kind)) => Ok(Self::Kind(kind)),
                    Ok(None) => Ok(Self::Named(name.to_owned())),
                    Err(msg) => Err(de::Error::custom(msg)),
                }
            }
            Repr::Scheme(SchemeRepr {
                scheme,
                rejection_kinds,
            }) => Ok(Self::Scheme {
                scheme,
                rejection_kinds,
            }),
        }
    }
}

impl ProofDef {
    /// Built-in default rejection kinds admitted by `proof: review`.
    pub const REVIEW_REJECTION_KINDS: [&'static str; 2] = ["defect", "architectural_drift"];

    /// Collect the effective set of rejection kinds declared by this proof definition.
    pub fn effective_rejection_kinds(
        &self,
        catalog: &BTreeMap<String, ProofCatalogDef>,
    ) -> BTreeSet<String> {
        let kinds = match self {
            Self::Kind(ProofKind::Review) => {
                return Self::REVIEW_REJECTION_KINDS
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
            }
            Self::Kind(ProofKind::None | ProofKind::Command | ProofKind::Call) => {
                return BTreeSet::new()
            }
            Self::Named(name) | Self::ResolvedNamed { name, .. } => catalog
                .get(name)
                .map(|e| e.rejection_kinds.as_slice())
                .unwrap_or(&[]),
            Self::Scheme {
                rejection_kinds, ..
            } => rejection_kinds.as_slice(),
        };
        kinds.iter().map(|k| k.as_str().to_owned()).collect()
    }
}

/// Reusable schema definition in `profile.proofs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProofCatalogDef {
    /// Human-readable purpose description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Evidence schema definition.
    pub schema: SchemaDef,
    /// Optional rejection kinds declared by this proof schema for `fail:` map validation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejection_kinds: Vec<RejectionKind>,
}

/// Guidance slot content in `profile.guidance`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GuidanceEntry {
    /// Plain text guidance string.
    Text(String),
    /// Structured guidance with description and operational criteria.
    Structured(StructuredGuidance),
}

/// Structured guidance entry with description and criteria list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StructuredGuidance {
    /// Short purpose statement.
    pub description: String,
    /// Concrete operational criteria.
    #[serde(default)]
    pub criteria: Vec<String>,
}

impl GuidanceEntry {
    /// Render this guidance entry deterministically into Markdown (`###` heading + bullets).
    pub fn render(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Structured(s) => {
                if s.criteria.is_empty() {
                    return format!("### {}", s.description);
                }
                let mut out = format!("### {}\n", s.description);
                for criterion in &s.criteria {
                    out.push_str("\n- ");
                    out.push_str(criterion);
                }
                out
            }
        }
    }
}

/// Guidance item declared on a `GateDef`: either a strict slot key or `{ inline: "..." }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GateGuidanceRef {
    /// Strict key lookup into `profile.guidance`.
    Slot(String),
    /// Explicit inline guidance string.
    Inline(InlineGuidance),
}

/// Inline guidance payload `{ inline: "..." }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InlineGuidance {
    /// Inline guidance text.
    pub inline: String,
}

/// Review contour criteria definition in `profile.contours`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContourDef {
    /// Short contour description.
    pub description: String,
    /// Concrete inspection criteria for this contour.
    pub criteria: Vec<String>,
}

/// Domain check reference on a `GateDef` (`"domain.check"` or `{ check, with? }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckRef {
    /// Qualified check name (`<domain>.<check>`).
    pub check: String,
    /// Optional parameters validated against `CheckCapability.input_schema`.
    #[serde(default = "default_empty_object")]
    pub with: Value,
}

fn default_empty_object() -> Value {
    Value::Object(serde_json::Map::new())
}

impl<'de> Deserialize<'de> for CheckRef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct MapRepr {
            check: String,
            #[serde(default = "default_empty_object")]
            with: Value,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Helper {
            Str(String),
            Map(MapRepr),
        }

        match Helper::deserialize(deserializer)? {
            Helper::Str(check) => Ok(Self {
                check,
                with: default_empty_object(),
            }),
            Helper::Map(m) => Ok(Self {
                check: m.check,
                with: m.with,
            }),
        }
    }
}

/// Context lens entry on a `GateDef` (`"domain.lens"` shorthand or `{ context, with? }` object).
#[derive(Debug, Clone, PartialEq, Eq, JsonSchema)]
pub struct ContextEntry {
    /// Qualified context reference (`paths.<name>`, `specs.<name>`, or `<domain>.<name>`).
    pub context: String,
    /// Optional parameters validated against `ContextCapability.input_schema`.
    pub with: Value,
}

impl ContextEntry {
    /// Construct a shorthand `ContextEntry` with empty object parameters.
    pub fn new(context: impl Into<String>) -> Self {
        Self {
            context: context.into(),
            with: default_empty_object(),
        }
    }

    /// Return the qualified context reference string.
    pub fn as_str(&self) -> &str {
        &self.context
    }

    /// Return `true` when `with` is null or an empty JSON object `{}`.
    pub fn has_empty_params(&self) -> bool {
        self.with.is_null() || self.with.as_object().is_some_and(serde_json::Map::is_empty)
    }
}

impl From<&str> for ContextEntry {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

impl From<String> for ContextEntry {
    fn from(s: String) -> Self {
        Self::new(s)
    }
}

impl PartialEq<str> for ContextEntry {
    fn eq(&self, other: &str) -> bool {
        self.context == other && self.has_empty_params()
    }
}

impl PartialEq<&str> for ContextEntry {
    fn eq(&self, other: &&str) -> bool {
        self == *other
    }
}

impl PartialEq<String> for ContextEntry {
    fn eq(&self, other: &String) -> bool {
        &self.context == other && self.has_empty_params()
    }
}

impl Serialize for ContextEntry {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        if self.has_empty_params() {
            serializer.serialize_str(&self.context)
        } else {
            use serde::ser::SerializeMap;
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("context", &self.context)?;
            map.serialize_entry("with", &self.with)?;
            map.end()
        }
    }
}

impl<'de> Deserialize<'de> for ContextEntry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct MapRepr {
            context: String,
            #[serde(default)]
            with: Option<Value>,
        }

        match Value::deserialize(deserializer)? {
            Value::String(context) => Ok(Self {
                context,
                with: default_empty_object(),
            }),
            val @ Value::Object(_) => {
                let m: MapRepr = serde_json::from_value(val).map_err(de::Error::custom)?;
                let with = match m.with {
                    None | Some(Value::Null) => default_empty_object(),
                    Some(other) => other,
                };
                Ok(Self {
                    context: m.context,
                    with,
                })
            }
            _ => Err(de::Error::custom(
                "context entry must be a string or { context, with? } mapping",
            )),
        }
    }
}
