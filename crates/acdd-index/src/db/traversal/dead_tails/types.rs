use crate::languages::dependency_registry::StoredExportName;
use crate::models::NodeDetailFlags;
use std::collections::{HashMap, HashSet};

pub(crate) struct DeadTailsNode {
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
    pub(super) bases_raw: Option<String>,
    pub(super) exports_raw: Vec<StoredExportName>,
}

pub(crate) struct DanglingCall {
    pub(crate) path: String,
    pub(crate) symbol: String,
    pub(crate) kind: String,
    pub(crate) resolution: String,
}

pub(crate) struct DeadTailsReport {
    pub(crate) nodes: HashMap<i64, DeadTailsNode>,
    pub(crate) fwd: HashMap<i64, Vec<i64>>,
    pub(crate) dead: HashSet<i64>,
    pub(crate) test_callers: HashMap<i64, Vec<i64>>,
    pub(crate) phantom_nodes: Vec<(i64, i64)>,
    pub(crate) dead_tail_nodes: Vec<(i64, i64)>,
    pub(crate) dangling: Vec<DanglingCall>,
}

pub(super) struct DeadTailsGraph {
    pub(super) nodes: HashMap<i64, DeadTailsNode>,
    pub(super) fwd: HashMap<i64, Vec<i64>>,
    pub(super) candidates: HashSet<i64>,
    pub(super) roots: HashSet<i64>,
    pub(super) node_names: HashSet<String>,
    pub(super) module_names: HashSet<String>,
}

impl DeadTailsNode {
    /// Marks the node as living in test context.
    pub(super) fn mark_test_ctx(&mut self) {
        self.is_test_ctx = true;
    }
}
