//! The `settings:` override layer: lint-file decoding, migration hints, and the single settings validator.

mod common;
mod decl;

#[cfg(test)]
pub(super) use common::EffectiveSettingValue;
pub use common::{CommonSettings, EffectiveSetting, ResolvedRule, RuleOverride};
pub use decl::{
    BuiltinRuleId, BuiltinRuleKind, RuleDecl, RuleOption, DUPLICATE_HINT_PERCENT,
    DUPLICATE_MIN_LINES, DUPLICATE_SIMILAR_PERCENT,
};

use acdd_core::errors::{AcddError, ErrorCode};
use decl::OptionKind;
pub use decl::OptionValue;
use decl::REMOVED_KEYS;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_yaml::Mapping;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;

/// Decode one lint file's `settings:` mapping into overrides keyed by built-in rule id.
///
/// Decoding validates rule ids via [`BuiltinRuleId::resolve`]; [`RuleSettings::validate`] validates options, types, and bounds.
pub(crate) fn parse_settings(
    source: &str,
    raw: BTreeMap<String, Mapping>,
) -> Result<BTreeMap<BuiltinRuleId, RuleOverride>, AcddError> {
    let mut out = BTreeMap::new();
    for (id, mapping) in raw {
        let rule_id = BuiltinRuleId::resolve(&id)?;
        let ctx = format!("settings.{id} in '{source}'");
        let (common, mut rest) = CommonSettings::split(mapping).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid {ctx}: {err}"),
            )
        })?;
        let examples = rest
            .remove("examples")
            .map(serde_yaml::from_value)
            .transpose()
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("invalid {ctx}.examples: {err}"),
                )
            })?;
        let mut options = BTreeMap::new();
        for (key, value) in rest {
            let name = key.as_str().unwrap_or_default().to_owned();
            let value = serde_yaml::from_value(value).unwrap_or(OptionValue::Invalid);
            options.insert(name, value);
        }
        let source = source.to_owned();
        out.insert(
            rule_id,
            RuleOverride {
                common,
                options,
                examples,
                source,
            },
        );
    }
    Ok(out)
}

/// Return the migration hint for a removed top-level lint key.
pub(crate) fn removed_key_hint(key: &str) -> Option<&'static str> {
    REMOVED_KEYS
        .iter()
        .find(|(removed, _)| *removed == key)
        .map(|(_, hint)| *hint)
}

/// Built-in rule overrides from `settings:` keyed by [`BuiltinRuleId`]; resolves declared defaults plus overrides.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct RuleSettings(BTreeMap<BuiltinRuleId, RuleOverride>);

impl From<BTreeMap<BuiltinRuleId, RuleOverride>> for RuleSettings {
    fn from(map: BTreeMap<BuiltinRuleId, RuleOverride>) -> Self {
        Self(map)
    }
}

impl Deref for RuleSettings {
    type Target = BTreeMap<BuiltinRuleId, RuleOverride>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl RuleSettings {
    /// Resolve the declared defaults and repository override of built-in rule `id`.
    pub fn rule(&self, id: BuiltinRuleId) -> ResolvedRule<'_> {
        ResolvedRule {
            decl: id.decl(),
            over: self.0.get(&id),
        }
    }

    /// Invariant ids bound by explicit overrides of enabled built-in rules.
    pub fn override_invariants(&self) -> impl Iterator<Item = &str> + '_ {
        let enabled = self.0.iter().filter(|(&id, _)| self.rule(id).enabled());
        enabled
            .filter_map(|(_, over)| over.common.invariant.as_deref().map(str::trim))
            .filter(|inv| !inv.is_empty())
    }

    /// `(rule id, option name, zone)` of every zone named by a zone-list option of an override.
    pub fn zone_refs(&self) -> impl Iterator<Item = (&'static str, &'static str, &str)> + '_ {
        self.0.keys().copied().flat_map(move |id| {
            let options = id.decl().options.iter();
            let zones = options.filter(|opt| opt.kind == OptionKind::Zones);
            zones.flat_map(move |opt| {
                let names = self.rule(id).names(opt.name);
                names
                    .iter()
                    .map(move |zone| (id.as_str(), opt.name.as_str(), zone.as_str()))
            })
        })
    }

    /// Check that every zone-list option names a zone of `known`, listing the declared zones otherwise.
    pub fn validate_zones(&self, known: &BTreeSet<String>) -> Result<(), AcddError> {
        let mut undeclared = self
            .zone_refs()
            .filter(|(_, _, zone)| !known.contains(*zone));
        let Some((id, option, zone)) = undeclared.next() else {
            return Ok(());
        };
        let mut declared = known
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        if declared.is_empty() {
            declared = "(none)".to_owned();
        }
        let source = id
            .parse::<BuiltinRuleId>()
            .ok()
            .and_then(|key| self.0.get(&key))
            .map_or("", |over| over.source.as_str());
        Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("settings.{id}.{option} in '{source}' names undeclared zone '{zone}'; declared zones: {declared}")))
    }

    /// Validate every override against its declaration (options, types, bounds, constraints).
    ///
    /// The single settings validator: lint file loading and the persisted adapter both end here.
    pub fn validate(&self) -> Result<(), AcddError> {
        for (&rule_id, over) in &self.0 {
            let id = rule_id.as_str();
            let decl = rule_id.decl();
            let ctx = format!("settings.{id} in '{}'", over.source);
            for (name, value) in &over.options {
                let opt = decl.require_option(name, &ctx)?;
                if !opt.accepts(value) {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("{ctx}.{name} must be {}", opt.expected()),
                    ));
                }
            }
            over.common.validate(&ctx)?;
            if over.common.axis.is_some() {
                return Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("{ctx}.axis is declared by the built-in rule catalog; only repository rules set it")));
            }
            if let Some(examples) = &over.examples {
                examples.validate(&format!("{ctx}.examples"))?;
            }
            self.rule(rule_id).validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::decl::{OptionKind, BUILTIN_RULES};
    use super::*;
    use acdd_core::subsystems::SUBSYSTEMS;
    #[test]
    fn validation_is_the_single_gate_for_ids_options_and_types() {
        assert!(BuiltinRuleId::resolve("syntax.nope")
            .unwrap_err()
            .to_string()
            .contains("not a built-in rule id"));
        for (id, option, value, expected) in [
            (
                BuiltinRuleId::CyclesScc,
                "bogus",
                OptionValue::Count(1),
                "unknown option 'bogus'",
            ),
            (
                BuiltinRuleId::DesignDepthTangle,
                "max_members",
                OptionValue::Invalid,
                "an integer in 1..=",
            ),
            (
                BuiltinRuleId::DesignDepthTangle,
                "max_members",
                OptionValue::Count(0),
                "an integer in 1..=",
            ),
            (
                BuiltinRuleId::DeadTailsUnreachable,
                "public_surface_roots",
                OptionValue::Names(vec!["".to_owned()]),
                "a list of non-empty strings",
            ),
            (
                BuiltinRuleId::DeadTailsPhantomTested,
                "public_surface_roots",
                OptionValue::Count(1),
                "a list of non-empty strings",
            ),
            (
                BuiltinRuleId::CyclesScc,
                "public_surface_roots",
                OptionValue::Names(vec!["api".to_owned()]),
                "unknown option 'public_surface_roots'",
            ),
        ] {
            let over = RuleOverride {
                options: BTreeMap::from([(option.to_owned(), value)]),
                source: "t.yaml".to_owned(),
                ..Default::default()
            };
            let err = RuleSettings::from(BTreeMap::from([(id, over)])).validate();
            assert!(
                err.unwrap_err().to_string().contains(expected),
                "{id}.{option}"
            );
        }
        assert!(RuleSettings::default()
            .rule(BuiltinRuleId::DeadTailsUnreachable)
            .names(RuleOption::PublicSurfaceRoots)
            .is_empty());
        let valid = RuleSettings::from(BTreeMap::from([(
            BuiltinRuleId::DeadTailsUnreachable,
            RuleOverride {
                options: BTreeMap::from([(
                    "public_surface_roots".to_owned(),
                    OptionValue::Names(vec!["pkg.api".to_owned()]),
                )]),
                source: "t.yaml".to_owned(),
                ..Default::default()
            },
        )]));
        assert!(valid.validate().is_ok());
        assert_eq!(
            valid
                .rule(BuiltinRuleId::DeadTailsUnreachable)
                .names(RuleOption::PublicSurfaceRoots),
            ["pkg.api"]
        );
    }

    #[test]
    fn builtin_declarations_are_unique_and_resolve_defaults() {
        let settings = RuleSettings::default();
        assert_eq!(BuiltinRuleId::ALL.len(), BUILTIN_RULES.len());
        let mut seen = std::collections::BTreeSet::new();
        for (index, decl) in BUILTIN_RULES.iter().enumerate() {
            assert!(seen.insert(decl.id), "duplicate built-in id {}", decl.id);
            let id = BuiltinRuleId::ALL[index];
            assert_eq!(id.decl().id, id.as_str(), "typed handle {id} out of order");
            assert_eq!(id.as_str().parse::<BuiltinRuleId>().ok(), Some(id));
            let rule = settings.rule(id);
            assert_eq!(rule.enabled(), decl.enabled);
            for opt in decl.options {
                if let OptionKind::Count(default) | OptionKind::Percent(default) = opt.kind {
                    assert_eq!(rule.limit(opt.name), default, "{}", decl.id);
                    assert!(opt.accepts(&OptionValue::Count(default)), "{}", decl.id);
                }
            }
            for &(upper, floor) in decl.at_least {
                assert!(
                    decl.options.iter().any(|o| o.name == upper)
                        && decl.options.iter().any(|o| o.name == floor)
                );
            }
        }
        assert!(RuleDecl::namespaces().all(|ns| ns.ends_with('.')));
        assert!(SUBSYSTEMS.iter().all(|decl| {
            let checks = decl.checks.iter().map(|check| check.name);
            checks
                .chain(decl.lenses.iter().copied())
                .chain(decl.retired_keys.iter().copied())
                .all(|key| {
                    let token = format!("{}.{key}", decl.name);
                    RuleDecl::is_non_rule_key(&token) && RuleDecl::find(&token).is_none()
                })
        }));
    }
}
