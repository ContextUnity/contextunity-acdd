//! Shared patch wrappers, Git policy, and subsystem patch types for `WorkflowDef`.

use crate::types::{IsolationMode, WorktreeLifecycle};
use acdd_core::subsystems::{SubsystemPreset, SubsystemRegistry};
use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Default maximum gate retry/cycle attempts when omitted on a `GateDef`.
pub(crate) const DEFAULT_MAX_ATTEMPTS: u32 = 3;

/// Three-state patch wrapper distinguishing omitted (`Unset`), explicit `null` (`Clear`), and value (`Set`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PatchField<T> {
    /// Key was omitted in YAML; keep inherited value.
    #[default]
    Unset,
    /// Key was explicitly set to `null`; clear inherited value to `None`/empty.
    Clear,
    /// Key was explicitly set to a non-null value.
    Set(T),
}

impl<T> PatchField<T> {
    /// Returns `true` when this field was omitted in YAML.
    pub fn is_unset(&self) -> bool {
        matches!(self, Self::Unset)
    }

    /// Apply this patch to an `Option<U>` target using `map_fn`.
    pub fn apply_to_option<U>(&self, target: &mut Option<U>, map_fn: impl FnOnce(&T) -> U) {
        match self {
            Self::Unset => {}
            Self::Clear => *target = None,
            Self::Set(val) => *target = Some(map_fn(val)),
        }
    }

    /// Apply this patch to `target`, resetting it to `cleared()` on an explicit `null`.
    pub fn apply(self, target: &mut T, cleared: impl FnOnce() -> T) {
        match self {
            Self::Unset => {}
            Self::Clear => *target = cleared(),
            Self::Set(val) => *target = val,
        }
    }
}

impl<T: Serialize> Serialize for PatchField<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Unset | Self::Clear => serializer.serialize_none(),
            Self::Set(val) => val.serialize(serializer),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for PatchField<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        match Option::<T>::deserialize(deserializer)? {
            None => Ok(Self::Clear),
            Some(v) => Ok(Self::Set(v)),
        }
    }
}

/// Flexible Git isolation and worktree policy (`git:`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GitPolicy {
    /// Workspace isolation strategy (`worktree` or `in_place`).
    pub isolation: IsolationMode,
    /// Worktree lifecycle ownership (`manual` or `managed`).
    pub worktrees: WorktreeLifecycle,
}

impl GitPolicy {
    /// Applies the effective isolation; `in_place` runs never own managed worktrees.
    pub fn apply_isolation(&mut self, isolation: IsolationMode, worktrees: WorktreeLifecycle) {
        self.isolation = isolation;
        self.worktrees = if isolation == IsolationMode::InPlace {
            WorktreeLifecycle::Manual
        } else {
            worktrees
        };
    }
}

impl Default for GitPolicy {
    fn default() -> Self {
        Self {
            isolation: IsolationMode::Worktree,
            worktrees: WorktreeLifecycle::Manual,
        }
    }
}

/// Field-wise patch representation for `git:`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GitPolicyPatch {
    /// Override `git.isolation`.
    pub isolation: Option<IsolationMode>,
    /// Override `git.worktrees`.
    pub worktrees: Option<WorktreeLifecycle>,
}

/// Field-wise patch for `SubsystemRegistry` (`modules:`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SubsystemRegistryPatch {
    /// Override preset.
    pub preset: Option<SubsystemPreset>,
    /// Replace `enabled` set.
    pub enabled: PatchField<BTreeSet<String>>,
    /// Replace `disabled` set.
    pub disabled: PatchField<BTreeSet<String>>,
    /// Replace `required` set.
    pub required: PatchField<BTreeSet<String>>,
    /// Key-wise merge on `domains` (`null` deletes domain toggle).
    pub domains: BTreeMap<String, Option<bool>>,
}

impl GitPolicy {
    /// Applies the field-wise `git:` overrides.
    pub fn merge(&mut self, patch: GitPolicyPatch) {
        if let Some(v) = patch.isolation {
            self.isolation = v;
        }
        if let Some(v) = patch.worktrees {
            self.worktrees = v;
        }
    }
}

impl SubsystemRegistryPatch {
    /// Returns `base` with this patch applied (`null` clears a set, `domains` merges key-wise).
    pub fn apply(self, base: SubsystemRegistry) -> SubsystemRegistry {
        let SubsystemRegistry {
            preset,
            mut enabled,
            mut disabled,
            mut required,
            mut domains,
        } = base;
        self.enabled.apply(&mut enabled, BTreeSet::new);
        self.disabled.apply(&mut disabled, BTreeSet::new);
        self.required.apply(&mut required, BTreeSet::new);
        for (domain, val) in self.domains {
            match val {
                None => domains.remove(&domain),
                Some(b) => domains.insert(domain, b),
            };
        }
        SubsystemRegistry {
            preset: self.preset.unwrap_or(preset),
            enabled,
            disabled,
            required,
            domains,
        }
    }
}
