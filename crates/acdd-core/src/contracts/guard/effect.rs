use crate::contracts::ids::validate_standard_ident;
use crate::errors::AcddError;
use schemars::JsonSchema;
use serde::{de, Deserialize, Deserializer, Serialize};
use std::fmt;
use std::str::FromStr;

macro_rules! guard_enum {
    ($(#[$meta:meta])* $ty:ident, $label:expr, { $($(#[$vmeta:meta])* $variant:ident => $wire:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
        )]
        #[serde(rename_all = "snake_case")]
        pub enum $ty { $($(#[$vmeta])* $variant,)+ }
        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(match self { $(Self::$variant => $wire,)+ })
            }
        }
        impl FromStr for $ty {
            type Err = crate::errors::AcddError;
            fn from_str(raw: &str) -> Result<Self, Self::Err> {
                match raw {
                    $($wire => Ok(Self::$variant),)+
                    other => Err(crate::errors::AcddError::new(
                        crate::errors::ErrorCode::WorkflowSchemaInvalid,
                        format!("unknown {} '{other}'", $label),
                    )),
                }
            }
        }
    };
}
pub(super) use guard_enum;

guard_enum!(
    /// Typed side-effect taxonomy evaluated by the guard PDP.
    GuardEffect,
    "guard effect",
    {
        WorkspaceRead => "workspace_read",
        WorkspaceWrite => "workspace_write",
        ControlPlaneMutation => "control_plane_mutation",
        ProcessExec => "process_exec",
        NetworkEgress => "network_egress",
        PackageInstall => "package_install",
        VcsPush => "vcs_push",
        SkillHookMutation => "skill_hook_mutation",
    }
);

/// Validated non-empty identifier for a guard policy rule (`^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct GuardRuleId(String);

impl TryFrom<String> for GuardRuleId {
    type Error = AcddError;
    fn try_from(raw: String) -> Result<Self, Self::Error> {
        validate_standard_ident(&raw, "guard_rule_id")?;
        Ok(Self(raw))
    }
}

impl FromStr for GuardRuleId {
    type Err = AcddError;
    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::try_from(raw.to_owned())
    }
}

impl AsRef<str> for GuardRuleId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for GuardRuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for GuardRuleId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_from(String::deserialize(deserializer)?).map_err(de::Error::custom)
    }
}

impl JsonSchema for GuardRuleId {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("GuardRuleId")
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        String::json_schema(generator)
    }
}
