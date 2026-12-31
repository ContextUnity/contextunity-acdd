//! Core typed data structures for the unified liveness graph.

use crate::languages::dependency_registry::StoredExportName;
use crate::models::NodeDetailFlags;
use crate::spectrum::traversal::callable_roles::CallableRoles;
use crate::spectrum::traversal::framework_conventions::FrameworkConventions;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EdgeStrength {
    Proven,
    Possible,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LivenessEdgeKind {
    Calls,
    References,
    Contains,
    Other,
}

impl LivenessEdgeKind {
    pub(crate) const fn bit(self) -> u8 {
        match self {
            Self::Calls => 1 << 0,
            Self::References => 1 << 1,
            Self::Contains => 1 << 2,
            Self::Other => 1 << 3,
        }
    }

    pub(crate) const fn mask_calls_or_refs() -> u8 {
        Self::Calls.bit() | Self::References.bit()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LivenessEdge {
    pub(crate) dst: i64,
    pub(crate) kind: LivenessEdgeKind,
    pub(crate) strength: EdgeStrength,
}

/// Typed reason why a declaration acts as a production liveness root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub(crate) enum RootReason {
    Entrypoint = 1 << 0,
    /// Reserved with zero producers in LS-016; plain visibility/re-export alone adds no root.
    Export = 1 << 1,
    /// Reserved for future LN-009 public-surface root policies.
    PublicSurface = 1 << 2,
    ContractMember = 1 << 3,
    FrameworkInvoked = 1 << 4,
    DynamicLoad = 1 << 5,
    PlannedSeam = 1 << 6,
    UnresolvedReceiver = 1 << 7,
    DataOwner = 1 << 8,
    GeneratedOwner = 1 << 9,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct RootReasons(u16);

impl RootReasons {
    pub(crate) const EMPTY: Self = Self(0);
    pub(crate) const EXPORT: Self = Self(RootReason::Export as u16);

    pub(crate) const fn insert(&mut self, reason: RootReason) {
        self.0 |= reason as u16;
    }

    pub(crate) const fn contains(self, reason: RootReason) -> bool {
        (self.0 & (reason as u16)) != 0
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(crate) const fn without(self, excluded: Self) -> Self {
        Self(self.0 & !excluded.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SeedClosure {
    pub(crate) reached: Vec<i64>,
    pub(crate) has_possible: bool,
}

pub(crate) struct LivenessNode {
    pub(crate) hash: i64,
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) qualname: String,
    pub(crate) path: String,
    pub(crate) line: i64,
    pub(crate) end_line: i64,
    pub(crate) is_test_ctx: bool,
    pub(crate) generated: bool,
    pub(crate) language: String,
    /// Detail flags (visibility, entrypoint, trait, tool, and schema roots) projected once at load.
    pub(crate) flags: NodeDetailFlags,
    pub(crate) bases_raw: Option<String>,
    pub(super) syntax_bits: u8,
    pub(super) exports_raw: Vec<StoredExportName>,
}

impl LivenessNode {
    pub(super) const BIT_HAS_DECORATORS: u8 = 1 << 0;
    pub(super) const BIT_DEFAULT_EXPORT: u8 = 1 << 1;

    pub(super) const fn has_decorators(&self) -> bool {
        (self.syntax_bits & Self::BIT_HAS_DECORATORS) != 0
    }

    pub(super) const fn is_default_export(&self) -> bool {
        (self.syntax_bits & Self::BIT_DEFAULT_EXPORT) != 0
    }

    /// Marks the node as living in test context.
    pub(super) fn mark_test_ctx(&mut self) {
        self.is_test_ctx = true;
    }
}

/// Unified typed liveness graph shared across dead-tails, score, and lint consumers.
pub(crate) struct Liveness {
    pub(super) nodes: HashMap<i64, LivenessNode>,
    pub(super) edges: HashMap<i64, Vec<LivenessEdge>>,
    pub(super) candidates: HashSet<i64>,
    pub(super) roots: HashMap<i64, RootReasons>,
    pub(super) node_names: HashSet<String>,
    pub(super) module_names: HashSet<String>,
    /// Each callable declared inside another callable, mapped to that enclosing one.
    pub(super) enclosing: HashMap<i64, i64>,
    pub(super) callable_roles: CallableRoles,
    pub(super) conventions: Arc<FrameworkConventions>,
}

impl Liveness {
    /// Precomputed canonical callable roles (`INV-CALLABLE-ROLE-SINGLE-OWNER`).
    pub(crate) fn callable_roles(&self) -> &CallableRoles {
        &self.callable_roles
    }

    /// Precomputed import-proven framework conventions shared with lint rules.
    pub(crate) fn conventions(&self) -> &Arc<FrameworkConventions> {
        &self.conventions
    }

    /// All declaration vertices indexed by `node_hash`.
    pub(crate) fn nodes(&self) -> &HashMap<i64, LivenessNode> {
        &self.nodes
    }

    /// Handwritten production callable candidates (`Function | Method`, `!generated`, `!is_test_ctx`).
    pub(crate) fn candidates(&self) -> &HashSet<i64> {
        &self.candidates
    }

    /// Enclosing callable hash for a nested callable candidate, if any.
    pub(crate) fn enclosing_of(&self, node_hash: i64) -> Option<i64> {
        self.enclosing.get(&node_hash).copied()
    }

    /// Consumes this graph and returns `(nodes, fwd)` with deduplicated `Calls | References` targets.
    pub(crate) fn into_nodes_and_fwd(self) -> (HashMap<i64, LivenessNode>, HashMap<i64, Vec<i64>>) {
        let fwd = self
            .edges
            .into_iter()
            .map(|(k, v)| {
                let mut seen = HashSet::with_capacity(v.len());
                let dsts = v
                    .into_iter()
                    .filter(|e| {
                        matches!(
                            e.kind,
                            LivenessEdgeKind::Calls | LivenessEdgeKind::References
                        ) && seen.insert(e.dst)
                    })
                    .map(|e| e.dst)
                    .collect();
                (k, dsts)
            })
            .collect();
        (self.nodes, fwd)
    }
}
