//! Budget test-fact request/response types and the host capability that computes them.

use crate::contracts::ids::TreeOid;
use crate::path_policy::WorkspacePathPolicy;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Inputs for [`BudgetSpansProvider::budget_test_facts`]: the exact baseline and candidate a budget is measured on.
pub struct BudgetFactsReq {
    /// Worktree whose Git objects hold the baseline and candidate trees.
    pub worktree: PathBuf,
    /// Baseline commit the budget is measured from.
    pub baseline: String,
    /// Candidate tree the budget is measured on.
    pub candidate_tree: TreeOid,
    /// Admitted task scope patterns.
    pub scope: Vec<String>,
    /// Workspace path policy deciding which changed paths count.
    pub path_policy: WorkspacePathPolicy,
    /// Alternate Git object directory holding `candidate_tree` objects, when external to the worktree.
    pub alt_object_dir: Option<PathBuf>,
}

/// Test facts of the changed scoped files, read from the exact baseline and candidate blobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetTestFacts {
    /// Candidate tree the facts were computed for; a mismatch at enforcement discards them.
    pub candidate_tree: TreeOid,
    /// Inline test line spans per path in the baseline blobs (applied to deleted lines).
    pub baseline_spans: crate::file_roles::TestLineSpans,
    /// Inline test line spans per path in the candidate blobs (applied to added lines).
    pub candidate_spans: crate::file_roles::TestLineSpans,
    /// Changed paths whose configured file role is test.
    pub test_files: BTreeSet<String>,
}

/// Host capability computing [`BudgetTestFacts`] outside `repo.lock`; `None` means the facts are unavailable.
pub trait BudgetSpansProvider: Send + Sync {
    /// Test facts of the files changed between `req.baseline` and `req.candidate_tree`.
    fn budget_test_facts(&self, req: &BudgetFactsReq) -> Option<BudgetTestFacts>;
}
