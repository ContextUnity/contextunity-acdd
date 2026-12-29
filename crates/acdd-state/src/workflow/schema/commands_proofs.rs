//! Command slots, proof contracts, guidance entries, contours, checks, and context lenses.

use crate::types::RejectionKind;
use acdd_core::contracts::schema::SchemaDef;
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

impl<'de> Deserialize<'de> for CommandDef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        use serde::de::{MapAccess, Visitor};
        use std::fmt;

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct UnboundRepr {
            unbound: bool,
            #[serde(default)]
            description: Option<String>,
        }

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct PatternMapBlock {
            by_pattern: ByPatternPairs,
            #[serde(default)]
            post_command: Option<String>,
            #[serde(default)]
            description: Option<String>,
            #[serde(default)]
            timeout_seconds: Option<u64>,
            #[serde(default)]
            test_filter: Option<TestFilterConfig>,
            #[serde(default)]
            scope_args_by_pattern: BTreeMap<String, String>,
        }

        struct ByPatternPairs(Vec<(String, String)>);

        impl<'de> Deserialize<'de> for ByPatternPairs {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                struct PairsVisitor;
                impl<'de> Visitor<'de> for PairsVisitor {
                    type Value = ByPatternPairs;

                    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        f.write_str("an ordered mapping of glob pattern to command string")
                    }

                    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
                    where
                        A: MapAccess<'de>,
                    {
                        let mut out = Vec::new();
                        while let Some((k, v)) = map.next_entry::<String, String>()? {
                            out.push((k, v));
                        }
                        Ok(ByPatternPairs(out))
                    }
                }
                deserializer.deserialize_map(PairsVisitor)
            }
        }

        let val = serde_yaml::Value::deserialize(deserializer)?;
        match &val {
            serde_yaml::Value::String(s) => Ok(Self::Script(s.clone())),
            serde_yaml::Value::Sequence(_) => {
                let entries: Vec<PatternCommandEntry> =
                    serde_yaml::from_value(val).map_err(de::Error::custom)?;
                Ok(Self::Pattern(entries))
            }
            serde_yaml::Value::Mapping(map) => {
                let has_unbound = map.contains_key(serde_yaml::Value::String("unbound".into()));
                let has_by_pattern =
                    map.contains_key(serde_yaml::Value::String("by_pattern".into()));
                if has_unbound {
                    let u: UnboundRepr = serde_yaml::from_value(val).map_err(de::Error::custom)?;
                    if !u.unbound {
                        return Err(de::Error::custom(
                            "unbound command slot must set 'unbound: true' or provide a command",
                        ));
                    }
                    Ok(Self::Unbound {
                        unbound: u.unbound,
                        description: u.description,
                    })
                } else if has_by_pattern {
                    let block: PatternMapBlock =
                        serde_yaml::from_value(val).map_err(de::Error::custom)?;
                    let mut entries: Vec<PatternCommandEntry> = block
                        .by_pattern
                        .0
                        .into_iter()
                        .map(|(pattern, command)| PatternCommandEntry {
                            pattern,
                            command,
                            description: block.description.clone(),
                            timeout_seconds: block.timeout_seconds,
                            test_filter: block.test_filter.clone(),
                            scope_args_by_pattern: block.scope_args_by_pattern.clone(),
                            post_always: false,
                        })
                        .collect();
                    if let Some(post_cmd) = block.post_command {
                        if !post_cmd.trim().is_empty() {
                            entries.push(PatternCommandEntry {
                                pattern: "**".to_owned(),
                                command: post_cmd,
                                description: block.description.clone(),
                                timeout_seconds: block.timeout_seconds,
                                test_filter: None,
                                scope_args_by_pattern: BTreeMap::new(),
                                post_always: true,
                            });
                        }
                    }
                    Ok(Self::Pattern(entries))
                } else {
                    let detailed: DetailedCommandDef =
                        serde_yaml::from_value(val).map_err(de::Error::custom)?;
                    Ok(Self::Detailed(Box::new(detailed)))
                }
            }
            other => Err(de::Error::custom(format!(
                "invalid command definition: {other:?}"
            ))),
        }
    }
}

/// Built-in closed execution proof kinds admitted in `v2` profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofKind {
    /// No typed proof required beyond gate execution/submission rules.
    None,
    /// Passing command verification proof (`exit_code == 0`).
    Command,
    /// Domain provider `call: <domain>.<action>` proof.
    Call,
}

impl ProofKind {
    /// Wire name of this proof kind.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Command => "command",
            Self::Call => "call",
        }
    }

    fn from_name(raw: &str) -> Option<Self> {
        match raw {
            "none" => Some(Self::None),
            "command" => Some(Self::Command),
            "call" => Some(Self::Call),
            _ => None,
        }
    }
}

/// Gate proof specification (`none`, `command`, `call`, catalog name, or `{ scheme }`).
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
            Self::Named(name) => serializer.serialize_str(name),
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
                    Some(kind) => Ok(Self::Kind(kind)),
                    None => Ok(Self::Named(name.to_owned())),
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
    /// Collect the effective set of rejection kinds declared by this proof definition.
    pub fn effective_rejection_kinds(
        &self,
        catalog: &BTreeMap<String, ProofCatalogDef>,
    ) -> BTreeSet<String> {
        let kinds = match self {
            Self::Kind(ProofKind::None | ProofKind::Command | ProofKind::Call) => {
                return BTreeSet::new()
            }
            Self::Named(name) => catalog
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

/// Validated qualified domain check identifier (`<domain>.<check>`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DomainCheckId {
    qualified: String,
    dot: usize,
}

impl DomainCheckId {
    /// Parse a `<domain>.<check>` identifier into a typed `DomainCheckId`.
    pub fn parse(raw: impl Into<String>) -> Result<Self, acdd_core::errors::AcddError> {
        let qualified = raw.into();
        let dot = qualified
            .find('.')
            .filter(|&idx| idx > 0 && idx + 1 < qualified.len())
            .ok_or_else(|| {
                acdd_core::errors::AcddError::new(
                    acdd_core::errors::ErrorCode::WorkflowSchemaInvalid,
                    format!("check '{qualified}' must be qualified as '<domain>.<check>'"),
                )
            })?;
        Ok(Self { qualified, dot })
    }

    /// Full qualified `<domain>.<check>` string.
    pub fn as_str(&self) -> &str {
        &self.qualified
    }

    /// Domain prefix before the first `.`.
    pub fn domain(&self) -> &str {
        &self.qualified[..self.dot]
    }

    /// Check name suffix after the first `.`.
    pub fn name(&self) -> &str {
        &self.qualified[self.dot + 1..]
    }
}

impl std::ops::Deref for DomainCheckId {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        self.as_str()
    }
}

impl AsRef<str> for DomainCheckId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl std::fmt::Display for DomainCheckId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl PartialEq<&str> for DomainCheckId {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<str> for DomainCheckId {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl std::str::FromStr for DomainCheckId {
    type Err = acdd_core::errors::AcddError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for DomainCheckId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for DomainCheckId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(de::Error::custom)
    }
}

impl JsonSchema for DomainCheckId {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("DomainCheckId")
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        String::json_schema(generator)
    }
}

/// Domain check reference on a `GateDef` (`"domain.check"` or `{ check, with? }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckRef {
    /// Qualified check name (`<domain>.<check>`).
    pub check: DomainCheckId,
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
        struct CheckRefVisitor;

        impl<'de> de::Visitor<'de> for CheckRefVisitor {
            type Value = CheckRef;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a '<domain>.<check>' string or { check, with? } mapping")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(CheckRef {
                    check: DomainCheckId::parse(v).map_err(de::Error::custom)?,
                    with: default_empty_object(),
                })
            }

            fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut check: Option<DomainCheckId> = None;
                let mut with: Option<Value> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "check" => {
                            if check.is_some() {
                                return Err(de::Error::duplicate_field("check"));
                            }
                            check = Some(map.next_value()?);
                        }
                        "with" => {
                            if with.is_some() {
                                return Err(de::Error::duplicate_field("with"));
                            }
                            with = Some(map.next_value()?);
                        }
                        other => return Err(de::Error::unknown_field(other, &["check", "with"])),
                    }
                }
                Ok(CheckRef {
                    check: check.ok_or_else(|| de::Error::missing_field("check"))?,
                    with: with.unwrap_or_else(default_empty_object),
                })
            }
        }

        deserializer.deserialize_any(CheckRefVisitor)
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
