//! State, workflow, gate, snapshot, roadmap, and blackboard CLI subcommands.

use clap::Subcommand;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
/// ANSI color policy override for `acdd roadmap --color`.
pub enum CliColorMode {
    /// Enable ANSI colors when stdout is a TTY and `NO_COLOR` is unset.
    Auto,
    /// Always emit ANSI colors (overrides `NO_COLOR` and `acdd.yaml`).
    Always,
    /// Never emit ANSI escape sequences.
    Never,
}

impl From<CliColorMode> for acdd_core::config::schema::RoadmapColorMode {
    fn from(value: CliColorMode) -> Self {
        match value {
            CliColorMode::Auto => Self::Auto,
            CliColorMode::Always => Self::Always,
            CliColorMode::Never => Self::Never,
        }
    }
}

/// Flattened state command family routed to `dispatch_state`.
#[derive(Subcommand, Debug)]
pub enum StateCommand {
    /// Save, restore, list, or delete checkpoints (`--delete`, `--older-than`, `--worktree`).
    Snapshot {
        /// `save`, `restore`, `clear`, `delete`, or `list`.
        action: Option<String>,
        /// Task ref or standalone snapshot name.
        target: Option<String>,
        /// Clear every ref under the resolved prefix.
        #[arg(long)]
        all: bool,
        /// Save, restore, or delete this revision.
        #[arg(long)]
        rev: Option<u32>,
        /// Active run id or name.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Delete checkpoints.
        #[arg(long)]
        delete: bool,
        /// Delete refs older than `<N><s|m|h|d|w>`.
        #[arg(long)]
        older_than: Option<String>,
        /// Git worktree to read and restore.
        #[arg(long)]
        worktree: Option<PathBuf>,
    },
    /// Start a new `Run` from 0..N specs or ephemeral `--goal`.
    Start {
        /// Workspace-relative spec paths or spec IDs (`specs[0]` primary, remaining attached; mutually exclusive with `--goal`).
        #[arg(value_name = "SPEC")]
        specs: Vec<String>,
        /// Ephemeral goal text materializing `.acdd/run/<run_id>/spec.md`.
        #[arg(long)]
        goal: Option<String>,
        /// Optional explicit run name override.
        #[arg(long)]
        name: Option<String>,
        /// Initial scope globs (for `--goal` ephemeral runs).
        #[arg(long = "scope")]
        scope: Vec<String>,
        /// Target integration base branch/ref for worktree isolation runs.
        #[arg(long)]
        target_base: Option<String>,
        /// Create a managed run worktree under `.worktrees/<run_name>`.
        #[arg(long)]
        worktree: bool,
        /// Force `in_place` isolation for this run.
        #[arg(long)]
        in_place: bool,
        /// Explicit worktree path override.
        #[arg(long)]
        worktree_path: Option<PathBuf>,
        /// Optional structured run inputs JSON or `@path` (`input.*` in `when:` / `swarm.over` and `ClaimResp.inputs`).
        #[arg(long)]
        inputs: Option<String>,
        /// Optional triggering event payload JSON or `@path` (`event.*` in `when:`).
        #[arg(long)]
        event: Option<String>,
    },
    /// Draft the next sequentially numbered spec document in a configured spec collection.
    Draft {
        /// Spec key from `acdd.yaml` `specs:` (e.g. `milestones`, `plans`).
        spec: String,
        /// URL/file slug for the drafted spec document.
        slug: String,
        /// Optional prefix override (must belong to `spec.prefixes`).
        #[arg(long)]
        prefix: Option<String>,
        /// Optional human-readable title.
        #[arg(long)]
        title: Option<String>,
    },
    /// Inspect status of an active `Run` (read-only).
    Status {
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
    },
    /// List active runs and optional closed tombstones (read-only).
    List {
        /// Optional workspace filter.
        #[arg(long)]
        workspace: Option<String>,
        /// Optional status filter (`active | completed | cancelled`).
        #[arg(long)]
        status: Option<String>,
        /// Include closed `run_tombstones`.
        #[arg(long)]
        include_tombstones: bool,
        /// Maximum items per page (`1..=100`).
        #[arg(long)]
        limit: Option<usize>,
        /// Zero-based page offset.
        #[arg(long, default_value_t = 0)]
        offset: usize,
        /// Optional `runs.generation` pin for stable pagination.
        #[arg(long)]
        generation: Option<u64>,
    },
    /// Show detailed run or node state, subtasks, and budgeted context preview (read-only).
    Show {
        /// Optional target node cursor (`<gate>`, `<task_ref>`, or `<task_ref>.<gate>`).
        node: Option<String>,
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Include parsed JSON payload for persisted gate artifacts (`proof`, `findings`, `receipt`, or `all`).
        #[arg(long)]
        artifact: Option<String>,
        /// Include `run.profile_json` on node-level `show`.
        #[arg(long)]
        include_profile: bool,
    },
    /// Refresh budgeted claim context without mutating claim state (read-only).
    Context {
        /// Optional target node cursor (`<gate>`, `<task_ref>`, or `<task_ref>.<gate>`).
        node: Option<String>,
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Optional worker filter when auto-selecting the active gate.
        #[arg(long, alias = "worker-id")]
        worker: Option<String>,
        /// Context detail budget (`compact` default <= 24 KiB, or `full` up to 48 KiB).
        #[arg(long)]
        detail: Option<String>,
    },
    /// Show ready node cursors and topological execution waves (read-only).
    Next {
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Optional maximum number of ready cursors.
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Cross-spec roadmap: in-progress runs, dependency waves, and task drill-down (read-only).
    Roadmap {
        /// Optional spec ID filter / drill-down selector.
        spec_id: Option<String>,
        /// Optional spec configuration display filter (overrides `roadmap: false` for that collection).
        #[arg(long)]
        spec: Option<String>,
        /// Include collections configured with `roadmap: false` (e.g. `memories`).
        #[arg(long)]
        all: bool,
        /// Filter specs matching every specified tag (repeatable).
        #[arg(long = "tag", value_name = "TAG")]
        tag: Vec<String>,
        /// Filter specs matching `key=value` schema or core fields (repeatable).
        #[arg(long = "field", value_name = "KEY=VALUE")]
        field: Vec<String>,
        /// Override grouping axis (`wave`, `spec`, or custom schema field name).
        #[arg(long = "group-by", value_name = "AXIS")]
        group_by: Option<String>,
        /// Override ANSI color output (`auto`, `always`, `never`).
        #[arg(long, value_enum, value_name = "MODE")]
        color: Option<CliColorMode>,
        /// Show only Wave 0 ready specs.
        #[arg(long)]
        ready: bool,
        /// Show only in-progress specs (active runs).
        #[arg(long)]
        active: bool,
        /// Include intra-spec task drill-down.
        #[arg(long)]
        tasks: bool,
        /// Restrict spec discovery strictly to the active checkout/worktree.
        #[arg(long)]
        current: bool,
    },
    /// Claim or re-claim a ready/active node and materialize budgeted claim context.
    Claim {
        /// Optional node cursor (omitting auto-selects next ready node).
        node: Option<String>,
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Claiming worker identity.
        #[arg(long, alias = "worker-id", default_value = "cli")]
        worker: String,
        /// Optional explicit session fingerprint override.
        #[arg(long)]
        session_fingerprint: Option<String>,
        /// Force take-over of an existing active claim.
        #[arg(long)]
        force: bool,
        /// Explicitly authorize stealing an active claim from another host/remote session.
        #[arg(long)]
        steal_remote: bool,
        /// Explicit worktree path override.
        #[arg(long)]
        worktree: Option<PathBuf>,
        /// Context detail budget (`compact` default <= 24 KiB, or `full` up to 48 KiB).
        #[arg(long)]
        detail: Option<String>,
    },
    /// Run gate verification (`command:`, `call:`, `checks:`, scope barrier) without advancing state.
    Verify {
        /// Target node cursor.
        node: String,
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Optional claiming worker identity check.
        #[arg(long, alias = "worker-id")]
        worker: Option<String>,
        /// Optional `--test` filter target passed to `{test_filter}` and `code.seam`.
        #[arg(long, alias = "test-target")]
        test: Option<String>,
        /// Optional expected `claim_revision`.
        #[arg(long)]
        claim_revision: Option<u32>,
        /// Explicit worktree path override.
        #[arg(long)]
        worktree: Option<PathBuf>,
    },
    /// Submit `pass` or `reject` for a claimed node.
    Submit {
        /// Target node cursor.
        node: String,
        /// Submission decision (`pass` or `reject`).
        #[arg(long)]
        action: String,
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Submitting worker identity.
        #[arg(long, alias = "worker-id", default_value = "cli")]
        worker: String,
        /// Optional expected `claim_revision`.
        #[arg(long)]
        claim_revision: Option<u32>,
        /// Optional `--test` target forwarded if `submit` auto-triggers `verify`.
        #[arg(long, alias = "test-target")]
        test: Option<String>,
        /// Typed review or custom schema JSON evidence (or `@path` to a confined JSON file).
        #[arg(long)]
        evidence: Option<String>,
        /// Structured rejection findings JSON (or `@path` to a confined JSON file) required for `--action reject` (supports any workflow-declared `kind`, defaulting to `defect`).
        #[arg(long)]
        findings: Option<String>,
        /// Verified invariant IDs attested by this submission.
        #[arg(long = "invariant")]
        invariants: Vec<String>,
        /// Optional human-readable summary for receipt rollups.
        #[arg(long)]
        summary: Option<String>,
        /// Explicitly permit committing onto `main` / `master`.
        #[arg(long)]
        allow_main: bool,
        /// Explicit worktree path override.
        #[arg(long)]
        worktree: Option<PathBuf>,
    },
    /// Extend a task's admitted write scope with a non-empty reason.
    ExtendScope {
        /// Target task or task-gate cursor.
        node: String,
        /// Additional workspace-relative paths or globs to admit.
        #[arg(long = "path", required = true)]
        paths: Vec<String>,
        /// Non-empty justification for the scope extension.
        #[arg(long)]
        reason: String,
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Optional worker identity check.
        #[arg(long, alias = "worker-id")]
        worker: Option<String>,
    },
    /// Reopen a gate or task container (with optional `--cascade`).
    Reopen {
        /// Target gate or task container cursor.
        node: String,
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Cascade-stale `in_progress` / `completed` downstream dependent tasks.
        #[arg(long)]
        cascade: bool,
        /// Optional operator reason recorded on the blackboard.
        #[arg(long)]
        reason: Option<String>,
    },
    /// Synchronize spec edits (and optional `--rebind-workflow` / `--rebind-base`) into an active `Run`.
    Sync {
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Rebind non-completed gates against the latest resolved workflow.
        #[arg(long)]
        rebind_workflow: bool,
        /// Rebind `target_base_commit` to the current commit of `target_base` after rebasing the run branch.
        #[arg(long)]
        rebind_base: bool,
    },
    /// Update a task's subtask status and mandatory terminal evidence.
    Subtask {
        /// Owning task reference.
        task_ref: String,
        /// Target subtask reference.
        subtask_ref: String,
        /// New subtask status (`pending | in_progress | completed | cancelled`).
        #[arg(long)]
        status: String,
        /// Required non-empty evidence when `--status` is `completed` or `cancelled`.
        #[arg(long)]
        evidence: Option<String>,
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
    },
    /// Read from, post to, or wait on the run blackboard (`read | post | wait`).
    Blackboard {
        /// Blackboard action (`read`, `post`, or `wait`).
        #[arg(long, default_value = "read")]
        action: String,
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Optional source node cursor.
        #[arg(long)]
        node: Option<String>,
        /// Optional target recipient node cursor.
        #[arg(long)]
        recipient_node: Option<String>,
        /// Optional subtask reference.
        #[arg(long)]
        subtask_ref: Option<String>,
        /// Optional gate label.
        #[arg(long)]
        gate: Option<String>,
        /// Author identity (for `--action post`).
        #[arg(long)]
        author: Option<String>,
        /// Topic (`draft | notes | findings | blockers | decisions | deferred`).
        #[arg(long)]
        topic: Option<String>,
        /// Message body (for `--action post`).
        #[arg(long)]
        payload: Option<String>,
        /// Optional status filter (`open | acknowledged | resolved | carried_over`) for `read`.
        #[arg(long)]
        status: Option<String>,
        /// Page size (`1..=100`) for `read`.
        #[arg(long)]
        limit: Option<usize>,
        /// Zero-based page offset for `read`.
        #[arg(long, default_value_t = 0)]
        offset: usize,
        /// Optional `runs.generation` pin for `read`.
        #[arg(long)]
        generation: Option<u64>,
        /// Optional container thread cursor (`thread_id`) for `read` or `wait`.
        #[arg(long)]
        thread_id: Option<String>,
        /// Return entries strictly newer than this monotonic sequence number (`seq > since_seq`).
        #[arg(long)]
        since_seq: Option<i64>,
        /// Optional `@mention` recipient filter (`@worker-a`, `@coordinator`, `@agent:<name>`, `@all`).
        #[arg(long)]
        recipient: Option<String>,
        /// Filter exclusively to matching `@mention` entries (defaults to `true` on `wait`, `false` on `read`).
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        mentions_only: Option<bool>,
        /// Mandatory bounded wait timeout in seconds for `--action wait` (`> 0`).
        #[arg(long)]
        timeout: Option<u64>,
    },
    /// Operational swarm control (`claim | pulse | wait`).
    Swarm {
        /// Swarm subcommand.
        #[command(subcommand)]
        command: SwarmCommand,
    },
    /// Clear/cancel an active `Run` into `run_tombstones(terminal_status = 'cleared')`.
    Clear {
        /// Optional run ID or name selector.
        run_id: Option<String>,
        /// Optional run ID or name selector flag.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Optional cancellation reason recorded in the tombstone.
        #[arg(long)]
        reason: Option<String>,
        /// Force cleanup of dirty managed worktrees.
        #[arg(long)]
        force: bool,
        /// Purge an already-cleared tombstone (`terminal_status = 'cleared'`) after manual completion/archival.
        #[arg(long)]
        purge: bool,
    },
    /// Execute automated DAG waves (`--jobs N`, `--dry-run`, `--allow-main`).
    Run {
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Maximum concurrent wave jobs (clamped to `1` for `in_place`).
        #[arg(long)]
        jobs: Option<usize>,
        /// Explicitly permit commits/integration onto `main` / `master`.
        #[arg(long)]
        allow_main: bool,
        /// Dry-run mode computing waves without mutating state.
        #[arg(long)]
        dry_run: bool,
    },
    /// Invoke a plugin tool exposed by an active `DomainProvider` (`<domain>_<name>`).
    Tool {
        /// Full plugin tool name (`<domain>_<name>`).
        tool_name: String,
        /// JSON arguments validated against `DomainToolDef.input_schema`.
        #[arg(long, default_value = "{}")]
        args: String,
        /// Optional active run selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Optional active node cursor.
        #[arg(long)]
        node: Option<String>,
        /// Explicit worktree path override.
        #[arg(long)]
        worktree: Option<PathBuf>,
    },
}

/// Subcommands under `acdd swarm`.
#[derive(Subcommand, Debug, Clone)]
pub enum SwarmCommand {
    /// Atomically claim the next ready shard/gate (optionally scoped to `--container`).
    Claim {
        /// Worker identifier claiming the shard.
        #[arg(long)]
        worker: String,
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Optional explicit shard/gate cursor.
        #[arg(long)]
        node: Option<String>,
        /// Optional container cursor to scope auto-selection.
        #[arg(long)]
        container: Option<String>,
        /// Optional worker session fingerprint.
        #[arg(long)]
        session_fingerprint: Option<String>,
        /// Force lease replacement.
        #[arg(long)]
        force: bool,
        /// Explicit worktree path override.
        #[arg(long)]
        worktree: Option<PathBuf>,
        /// Response detail budget (`compact` default or `full`).
        #[arg(long)]
        detail: Option<String>,
    },
    /// Read-only `< 5 ms` operational swarm status pulse (`SwarmPulseResp`).
    Pulse {
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Optional container cursor filter.
        #[arg(long)]
        container: Option<String>,
    },
    /// Bounded wait until the swarm/container settles or `--timeout` expires.
    Wait {
        /// Optional run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Optional container cursor filter.
        #[arg(long)]
        container: Option<String>,
        /// Mandatory bounded wait timeout in seconds (`> 0`).
        #[arg(long)]
        timeout: Option<u64>,
    },
}

/// Presentation metadata for flattened state commands.
pub(crate) fn presentation(
    command: &StateCommand,
) -> (crate::format::OperationKind, &'static str, Option<bool>) {
    use crate::format::OperationKind;
    use acdd_core::subsystems::{PresentationKey as P, ToolId as T};
    match command {
        StateCommand::Claim { .. } => (OperationKind::Task, T::AcddClaim.as_str(), None),
        StateCommand::Verify { .. } => (OperationKind::Task, T::AcddVerify.as_str(), None),
        StateCommand::Submit { .. } => (OperationKind::Task, T::AcddSubmit.as_str(), None),
        StateCommand::Blackboard { .. } => (OperationKind::Task, T::AcddBlackboard.as_str(), None),
        StateCommand::Swarm { command } => match command {
            SwarmCommand::Claim { .. } => (OperationKind::Task, P::Swarm.as_str(), None),
            SwarmCommand::Pulse { .. } | SwarmCommand::Wait { .. } => {
                (OperationKind::Task, P::Swarm.as_str(), Some(true))
            }
        },
        _ => (OperationKind::Task, T::AcddState.as_str(), None),
    }
}
