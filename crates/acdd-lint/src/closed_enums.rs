//! Closed lint category and severity enums plus the `closed_lint_enum!` generator shared by lint contracts.

use acdd_core::errors::{AcddError, ErrorCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

macro_rules! closed_lint_enum {
    ($(#[$meta:meta])* $vis:vis enum $name:ident { $($(#[$vmeta:meta])* $variant:ident => $wire:literal $(| $alias:literal)?),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        $vis enum $name { $($(#[$vmeta])* #[serde(rename = $wire $(, alias = $alias)?)] $variant),+ }

        impl $name {
            /// All closed variants of this enum in canonical declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            /// Canonical `snake_case` wire identifier.
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $wire),+ }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.as_str()) }
        }

        impl FromStr for $name {
            type Err = AcddError;
            fn from_str(raw: &str) -> Result<Self, Self::Err> {
                match raw {
                    $($wire $(| $alias)? => Ok(Self::$variant),)+
                    other => Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!(
                        "unknown {} '{other}'; expected one of: {}",
                        stringify!($name),
                        Self::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>().join(", ")
                    ))),
                }
            }
        }
    };
}

closed_lint_enum! {
    /// Closed set of lint categories evaluated by the unified lint engine.
    pub enum LintCategory {
        Arch => "arch",
        Duplicates => "duplicates",
        DeadTails => "dead_tails",
        Cycles => "cycles",
        Syntax => "syntax",
        Docs => "docs",
    }
}

impl LintCategory {
    /// Default verification categories enabled when callers omit an explicit category filter.
    pub const DEFAULT_VERIFY: [Self; 3] = [Self::Arch, Self::Syntax, Self::Docs];

    /// `requested` (`None` = engine default) plus the category owning each `<category>.<rule>` rule id, so
    /// `--rule cycles.scc` enables non-default categories; ids without a category prefix add nothing.
    pub fn with_rule_owners(requested: Option<&[Self]>, rule_ids: &[String]) -> Option<Vec<Self>> {
        let owners = rule_ids
            .iter()
            .filter_map(|id| id.trim().split_once('.')?.0.parse::<Self>().ok());
        let mut all = requested.unwrap_or(&Self::DEFAULT_VERIFY).to_vec();
        let base_len = all.len();
        for owner in owners {
            if !all.contains(&owner) {
                all.push(owner);
            }
        }
        (requested.is_some() || all.len() > base_len).then_some(all)
    }

    /// Categories a lint request evaluates under the docs-subsystem gate: `requested` (`None` = engine default) when
    /// docs are enabled or not requested, else the effective set without `Docs` and `true` (docs skipped).
    pub fn gate_docs(requested: Option<&[Self]>, docs_enabled: bool) -> (Option<Vec<Self>>, bool) {
        let effective = requested.unwrap_or(&Self::DEFAULT_VERIFY);
        if docs_enabled || !effective.contains(&Self::Docs) {
            return (requested.map(<[_]>::to_vec), false);
        }
        let kept = effective.iter().copied().filter(|c| *c != Self::Docs);
        (Some(kept.collect()), true)
    }
}

closed_lint_enum! {
    /// Closed diagnostic severity level ordered from lowest (`warn`) to highest (`error`).
    #[derive(Default)]
    pub enum LintSeverity {
        Warn => "warn" | "warning",
        #[default]
        Error => "error",
    }
}

impl LintSeverity {
    /// Return `true` when `self` is at least as severe as `minimum`.
    pub const fn meets_threshold(self, minimum: Self) -> bool {
        (self as u8) >= (minimum as u8)
    }
}
