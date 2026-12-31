//! Common rule settings and the per-rule override layer, with the resolver that merges declared defaults.

use super::decl::{OptionKind, OptionValue, RuleDecl, RuleOption, COMMON_KEYS};
use crate::lint_contract::closed_enums::LintSeverity;
use crate::lint_contract::rule_examples::RuleExamples;
use acdd_core::contracts::facts::ScoreAxisId;
use acdd_core::errors::{AcddError, ErrorCode};
use schemars::JsonSchema;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_yaml::Mapping;
use std::collections::BTreeMap;

/// Decode an optional common setting that, when present, must hold a value (an explicit `null` fails).
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// Common settings (`enabled`, `severity`, `invariant`) held by every rule: built-in `settings:` entries
/// and repository rule entries (`.acdd/lint/` and `acdd-rule` blocks). Unset values take the source's
/// defaults at resolution (the built-in declaration, or enabled error severity for a repository rule).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommonSettings {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub enabled: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub severity: Option<LintSeverity>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub invariant: Option<String>,
    /// Score axis a repository rule charges (built-in rules take theirs from the catalog); unset takes the rule default.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub axis: Option<ScoreAxisId>,
}

impl CommonSettings {
    /// The single validator of common settings for every rule source.
    pub fn validate(&self, ctx: &str) -> Result<(), AcddError> {
        match self.invariant.as_deref() {
            Some(v) if v.trim().is_empty() => Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}.invariant must not be empty when specified"),
            )),
            _ => Ok(()),
        }
    }

    /// Split the common keys out of one flat rule entry and decode them: the single decoder.
    pub(super) fn split(mut entry: Mapping) -> Result<(Self, Mapping), serde_yaml::Error> {
        let mut common = Mapping::new();
        for key in COMMON_KEYS {
            if let Some((key, value)) = entry.remove_entry(key) {
                common.insert(key, value);
            }
        }
        Ok((
            serde_yaml::from_value(serde_yaml::Value::Mapping(common))?,
            entry,
        ))
    }

    /// Deserialize one flat rule entry: common keys through [`CommonSettings`], the rest through `body`.
    pub(crate) fn decode_entry<'de, D: Deserializer<'de>, T>(
        deserializer: D,
        body: fn(serde_yaml::Value) -> Result<T, serde_yaml::Error>,
    ) -> Result<(Self, T), D::Error> {
        let (common, rest) =
            Self::split(Mapping::deserialize(deserializer)?).map_err(D::Error::custom)?;
        let body = body(serde_yaml::Value::Mapping(rest)).map_err(D::Error::custom)?;
        Ok((common, body))
    }
}

/// One `settings:` entry: common overrides, option values, and the declaring lint file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(remote = "Self")]
#[schemars(rename = "RuleOverride")]
pub struct RuleOverride {
    #[serde(flatten, skip_deserializing)]
    pub common: CommonSettings,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, OptionValue>,
    /// Repository-declared `fail` / `pass` / `skip` examples evaluated by `acdd lint eval`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub examples: Option<RuleExamples>,
    pub source: String,
}

impl Serialize for RuleOverride {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for RuleOverride {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (common, over) = CommonSettings::decode_entry(deserializer, Self::deserialize)?;
        Ok(Self { common, ..over })
    }
}

/// Typed value of one effective lint setting emitted without untyped `serde_json::Value`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EffectiveSettingValue {
    Bool(bool),
    Severity(LintSeverity),
    Str(String),
    Count(usize),
    Names(Vec<String>),
}

/// One effective setting value and the lint file that overrides it (`None` = declared default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EffectiveSetting {
    pub name: String,
    pub value: EffectiveSettingValue,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Declared defaults merged with the repository override of one built-in rule.
#[derive(Debug, Clone, Copy)]
pub struct ResolvedRule<'a> {
    pub decl: &'static RuleDecl,
    pub(super) over: Option<&'a RuleOverride>,
}

impl<'a> ResolvedRule<'a> {
    pub fn enabled(&self) -> bool {
        self.over
            .and_then(|o| o.common.enabled)
            .unwrap_or(self.decl.enabled)
    }

    pub fn severity(&self) -> LintSeverity {
        self.over
            .and_then(|o| o.common.severity)
            .unwrap_or(self.decl.severity)
    }

    pub fn invariant(&self) -> Option<&'a str> {
        self.over
            .and_then(|o| o.common.invariant.as_deref())
            .or(self.decl.invariant)
    }

    /// Effective value of a count option (`None` when optional and unset).
    pub fn count(&self, name: RuleOption) -> Option<usize> {
        match self.over.and_then(|o| o.options.get(name.as_str())) {
            Some(OptionValue::Count(n)) => Some(*n),
            _ => match self.decl.options.iter().find(|opt| opt.name == name)?.kind {
                OptionKind::Count(default) | OptionKind::Percent(default) => Some(default),
                _ => None,
            },
        }
    }

    /// Effective value of a count option; an option that is neither configured nor defaulted is unbounded.
    pub fn limit(&self, name: RuleOption) -> usize {
        self.count(name).unwrap_or(usize::MAX)
    }

    /// Repository-declared examples of this rule.
    pub fn examples(&self) -> Option<&'a RuleExamples> {
        self.over.and_then(|o| o.examples.as_ref())
    }

    /// Configured name-list option (empty when unset).
    pub fn names(&self, name: RuleOption) -> &'a [String] {
        match self.over.and_then(|o| o.options.get(name.as_str())) {
            Some(OptionValue::Names(names)) => names,
            _ => &[],
        }
    }

    /// Lint file that explicitly sets `enabled` for this rule (`None` = declared default).
    pub fn enabled_source(&self) -> Option<&'a str> {
        self.over
            .filter(|o| o.common.enabled.is_some())
            .map(|o| o.source.as_str())
    }

    /// Effective enabled state, severity, invariant, and option values with their override sources.
    pub fn effective(&self) -> Vec<EffectiveSetting> {
        let src = |overridden: bool| {
            overridden
                .then(|| self.over.map(|o| o.source.clone()))
                .flatten()
        };
        let common = self.over.map(|o| &o.common);
        let mut out = vec![
            EffectiveSetting {
                name: "enabled".to_owned(),
                value: EffectiveSettingValue::Bool(self.enabled()),
                source: self.enabled_source().map(str::to_owned),
            },
            EffectiveSetting {
                name: "severity".to_owned(),
                value: EffectiveSettingValue::Severity(self.severity()),
                source: src(common.is_some_and(|c| c.severity.is_some())),
            },
        ];
        if let Some(inv) = self.invariant() {
            out.push(EffectiveSetting {
                name: "invariant".to_owned(),
                value: EffectiveSettingValue::Str(inv.to_owned()),
                source: src(common.is_some_and(|c| c.invariant.is_some())),
            });
        }
        for opt in self.decl.options {
            let value = match opt.kind {
                OptionKind::Names | OptionKind::Zones => {
                    Some(EffectiveSettingValue::Names(self.names(opt.name).to_vec()))
                }
                _ => self.count(opt.name).map(EffectiveSettingValue::Count),
            };
            if let Some(value) = value {
                out.push(EffectiveSetting {
                    name: opt.name.as_str().to_owned(),
                    value,
                    source: src(self
                        .over
                        .is_some_and(|o| o.options.contains_key(opt.name.as_str()))),
                });
            }
        }
        out
    }

    pub(super) fn validate(&self) -> Result<(), AcddError> {
        let (id, source) = (self.decl.id, self.over.map_or("", |o| o.source.as_str()));
        if self.enabled() {
            if let Some(opt) = self
                .decl
                .options
                .iter()
                .find(|o| o.kind == OptionKind::CountRequired && self.count(o.name).is_none())
            {
                return Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("settings '{id}' in '{source}': option '{}' is required when the rule is enabled", opt.name)));
            }
        }
        for &(upper, floor) in self.decl.at_least {
            if let (Some(u), Some(f)) = (self.count(upper), self.count(floor)) {
                if u < f {
                    return Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("settings '{id}' in '{source}': option '{upper}' ({u}) must be >= '{floor}' ({f})")));
                }
            }
        }
        Ok(())
    }
}
