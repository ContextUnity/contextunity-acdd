//! Mutually exclusive `SavePolicy` variants and terminal `handoff` configuration.

use crate::types::SaveAction;
use schemars::JsonSchema;
use serde::de::Deserializer;
use serde::{Deserialize, Serialize};

/// Scope integration mode for `save: handoff`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HandoffScopeMode {
    /// Allow pre-handoff polish absorption without rejecting on `TASK_NOT_INTEGRATED`.
    #[default]
    Lazy,
    /// Enforce strict candidate tree matching across all integrated tasks.
    Strict,
    /// Skip scope integration checks at handoff.
    Off,
}

/// Worktree-only commit repacking mode for `save: handoff`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HandoffRepackMode {
    /// Preserve commits as integrated without repacking.
    #[default]
    None,
    /// Linearize commits without squash.
    Linear,
    /// Squash commits grouped per task.
    ByTask,
    /// Keep only the final integrated commit.
    Last,
    /// Squash all run commits into one commit.
    Squash,
}

/// Options shared by `readonly`, `snapshot`, and `commit` save variants.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SaveOptions {
    /// Require working tree at submit to match claim tree.
    pub immutable: bool,
    /// Optional workspace-relative report output path rendered on acceptance (`{run_id}`, `{run_name}`, `{gate_id}`, `{spec_id}`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
}

/// Configuration for terminal `save: handoff`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[expect(clippy::struct_excessive_bools, reason = "independent workflow flags")]
pub struct HandoffSaveConfig {
    /// Trigger archive finalization (`root_gate` only).
    pub archive: bool,
    /// Trigger run pruning after archive (`root_gate` only).
    pub prune: bool,
    /// Create a scoped commit on handoff.
    pub commit_scope: bool,
    /// Require working tree at submit to match claim tree.
    pub immutable: bool,
    /// Scope integration mode (`lazy`, `strict`, `off`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_mode: Option<HandoffScopeMode>,
    /// Worktree-only history repack mode (`none`, `linear`, `by_task`, `last`, `squash`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repack: Option<HandoffRepackMode>,
    /// Optional workspace-relative report output path rendered on acceptance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
    /// Optional domain-agnostic glob patterns allowed to change during handoff closure
    /// even when `immutable: true`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_scope: Vec<String>,
}

/// Mutually exclusive persistence variants on a `GateDef` (`none | readonly | snapshot | commit | handoff`).
#[derive(Debug, Clone, PartialEq, Eq, Default, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SavePolicy {
    /// Lock-free non-mutating execution (zero `repo.lock`, zero Git tree snapshot).
    #[default]
    None,
    /// Read-only verification gate (checks tree without creating commits).
    Readonly(SaveOptions),
    /// Parentless scoped Git checkpoint.
    Snapshot(SaveOptions),
    /// Scoped Git commit on the node's branch (produces durable task receipt).
    Commit(SaveOptions),
    /// Terminal run handoff (integration, archive, prune, commit_scope, repack).
    Handoff(HandoffSaveConfig),
}

impl SavePolicy {
    /// Return `true` when this save policy is `None` (lock-free non-mutating).
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }
    /// Return the underlying `SaveAction` (`None`, `Snapshot`, or `Commit`).
    pub fn post_action(&self) -> SaveAction {
        match self {
            Self::None | Self::Readonly(_) => SaveAction::None,
            Self::Snapshot(_) => SaveAction::Snapshot,
            Self::Commit(_) => SaveAction::Commit,
            Self::Handoff(h) => {
                if h.commit_scope {
                    SaveAction::Commit
                } else {
                    SaveAction::None
                }
            }
        }
    }
    /// Return `true` when `immutable: true` is configured.
    pub fn immutable(&self) -> bool {
        match self {
            Self::None => false,
            Self::Readonly(o) | Self::Snapshot(o) | Self::Commit(o) => o.immutable,
            Self::Handoff(h) => h.immutable,
        }
    }
    /// Return `true` when `archive: true` is configured (`handoff` only).
    pub fn archive(&self) -> bool {
        matches!(self, Self::Handoff(h) if h.archive)
    }
    /// Return `true` when `prune: true` is configured (`handoff` only).
    pub fn prune(&self) -> bool {
        matches!(self, Self::Handoff(h) if h.prune)
    }
    /// Return the optional report template path.
    pub fn report(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Readonly(o) | Self::Snapshot(o) | Self::Commit(o) => o.report.as_deref(),
            Self::Handoff(h) => h.report.as_deref(),
        }
    }
    /// Return `true` when passing this gate produces a durable receipt (`Commit` or `Handoff`).
    pub fn produces_receipt(&self) -> bool {
        matches!(self, Self::Commit(_) | Self::Handoff(_))
    }
    /// Clear `immutable` flag for preflight/staleness probe profiles.
    pub(crate) fn clear_immutable(&mut self) {
        match self {
            Self::None => {}
            Self::Readonly(o) | Self::Snapshot(o) | Self::Commit(o) => o.immutable = false,
            Self::Handoff(h) => h.immutable = false,
        }
    }
}

impl serde::Serialize for SavePolicy {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap as _;
        if matches!(self, Self::None) {
            return s.serialize_str("none");
        }
        let mut map = s.serialize_map(Some(1))?;
        match self {
            Self::None => unreachable!(),
            Self::Readonly(o) => map.serialize_entry("readonly", o)?,
            Self::Snapshot(o) => map.serialize_entry("snapshot", o)?,
            Self::Commit(o) => map.serialize_entry("commit", o)?,
            Self::Handoff(h) => map.serialize_entry("handoff", h)?,
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for SavePolicy {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum ScalarKind {
            None,
            Readonly,
            Snapshot,
            Commit,
            Handoff,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields, rename_all = "snake_case")]
        enum MapVariant {
            Readonly(SaveOptions),
            Snapshot(SaveOptions),
            Commit(SaveOptions),
            Handoff(HandoffSaveConfig),
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Helper {
            Scalar(ScalarKind),
            Map(MapVariant),
        }
        Ok(match Helper::deserialize(d)? {
            Helper::Scalar(ScalarKind::None) => Self::None,
            Helper::Scalar(ScalarKind::Readonly) => Self::Readonly(SaveOptions::default()),
            Helper::Scalar(ScalarKind::Snapshot) => Self::Snapshot(SaveOptions::default()),
            Helper::Scalar(ScalarKind::Commit) => Self::Commit(SaveOptions::default()),
            Helper::Scalar(ScalarKind::Handoff) => Self::Handoff(HandoffSaveConfig::default()),
            Helper::Map(MapVariant::Readonly(o)) => Self::Readonly(o),
            Helper::Map(MapVariant::Snapshot(o)) => Self::Snapshot(o),
            Helper::Map(MapVariant::Commit(o)) => Self::Commit(o),
            Helper::Map(MapVariant::Handoff(h)) => Self::Handoff(h),
        })
    }
}
