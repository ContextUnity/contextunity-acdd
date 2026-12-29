//! In-memory and disk test harness for state transitions and storage invariants.

use crate::machine::graph::build_initial_run_graph;
use crate::machine::inputs::{
    BuildGraphInput, MachineFailRouting, MachineGateDef, MachineGitPolicy, MachineProfileInput,
    MachineProofKind, MachineSpecInput, MachineSubtaskInput, MachineTaskDep, MachineTaskSpec,
};
use crate::store::memory::MemoryStateBackend;
use crate::store::sqlite::migrations::SqliteMeta;
use crate::store::sqlite::{SqliteBackendOptions, SqliteStateBackend};
use crate::store::traits::{StateBackend, StateReader, StateTx};
use crate::types::{
    GateNodeRecord, IsolationMode, NodeKind, NodeStatus, RunGraphSnapshot, RunRecord, RunStatus,
    SaveAction, TaskDependencyRecord,
};
use crate::workflow::schema::{HandoffSaveConfig, SaveOptions};
use crate::workflow::SavePolicy;
use acdd_core::contracts::ids::{
    CommitOid, GateId, GateSelector, RunId, RunName, SubtaskRef, TaskRef, TreeOid,
};
use acdd_core::contracts::schema::SchemaDef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::spec::{InvariantsState, SubtaskStatus};
use acdd_core::{SwarmDef, WithSource};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

enum HarnessBackend {
    Memory(MemoryStateBackend),
    Disk {
        backend: Box<SqliteStateBackend>,
        workspace_root: Option<PathBuf>,
        _temp_dir: Option<ScopedTempDir>,
    },
}

/// Unified test harness wrapping [`MemoryStateBackend`] (`:memory:`, `< 5 ms`) or
/// [`SqliteStateBackend`] (disk WAL + optional backup directory).
pub struct RunHarness {
    inner: HarnessBackend,
}

impl RunHarness {
    /// Construct a fresh in-memory `RunHarness` backed by SQLite `:memory:`.
    pub fn in_memory() -> Result<Self, AcddError> {
        Ok(Self {
            inner: HarnessBackend::Memory(MemoryStateBackend::new()?),
        })
    }

    /// Construct a temporary disk-backed `RunHarness` with isolated workspace, `.acdd/state.sqlite`,
    /// and backup directory `<root>/.git/acdd`.
    ///
    /// Owned temporary directories are removed automatically on drop.
    pub fn on_disk(spec_collection_paths: Vec<String>) -> Result<Self, AcddError> {
        let temp_guard = ScopedTempDir::create("acdd-state-harness").map_err(|err| {
            AcddError::new(
                ErrorCode::ExternalGitDrift,
                format!("failed to create RunHarness tempdir: {err}"),
            )
        })?;
        let root = temp_guard.path();
        let workspace_root = root.join("workspace");
        let backup_dir = root.join("git-common/acdd");
        std::fs::create_dir_all(&workspace_root).map_err(|err| {
            AcddError::new(
                ErrorCode::ExternalGitDrift,
                format!("failed to create harness workspace dir: {err}"),
            )
        })?;
        std::fs::create_dir_all(&backup_dir).map_err(|err| {
            AcddError::new(
                ErrorCode::ExternalGitDrift,
                format!("failed to create harness backup dir: {err}"),
            )
        })?;

        let db_path = workspace_root.join(".acdd/state.sqlite");
        let backend = Self::open_sqlite_with_archive_reconciler(SqliteBackendOptions {
            db_path,
            backup_dir: Some(backup_dir),
            workspace_root: Some(workspace_root.clone()),
            spec_collection_paths,
            spec_collections: BTreeMap::new(),
            is_custom_db: false,
        })?;

        Ok(Self {
            inner: HarnessBackend::Disk {
                backend: Box::new(backend),
                workspace_root: Some(workspace_root),
                _temp_dir: Some(temp_guard),
            },
        })
    }

    /// Return a `dyn StateReader` view over this harness backend.
    pub fn reader(&self) -> &dyn StateReader {
        match &self.inner {
            HarnessBackend::Memory(m) => m,
            HarnessBackend::Disk { backend, .. } => backend.as_ref(),
        }
    }

    /// Return the disk database path when running on disk.
    pub fn db_path(&self) -> Option<&Path> {
        match &self.inner {
            HarnessBackend::Memory(_) => None,
            HarnessBackend::Disk { backend, .. } => Some(backend.db_path()),
        }
    }

    /// Return the workspace root path when configured on disk.
    pub fn workspace_root(&self) -> Option<&Path> {
        match &self.inner {
            HarnessBackend::Memory(_) => None,
            HarnessBackend::Disk { workspace_root, .. } => workspace_root.as_deref(),
        }
    }

    /// Read `_sqlite_meta` counters from the underlying SQLite backend.
    pub fn read_meta(&self) -> Result<SqliteMeta, AcddError> {
        match &self.inner {
            HarnessBackend::Memory(m) => m.read_meta(),
            HarnessBackend::Disk { backend, .. } => backend.read_meta(),
        }
    }

    /// Open a [`SqliteStateBackend`] wired with archive restore reconciliation for `options`.
    pub fn open_sqlite_with_archive_reconciler(
        options: SqliteBackendOptions,
    ) -> Result<SqliteStateBackend, AcddError> {
        let workspace_root = options.workspace_root.clone();
        let spec_collection_paths = options.spec_collection_paths.clone();
        let spec_collections = options.spec_collections.clone();
        SqliteStateBackend::open_with_reconciler(options, |runs| {
            crate::usecases::lifecycle::reconcile_restored_runs_with_archives(
                runs,
                workspace_root.as_deref(),
                &spec_collection_paths,
                &spec_collections,
                &acdd_core::platform::clock::SystemClock,
            )
        })
    }

    /// Seed a run graph atomically via `StateTx::insert_run_graph`.
    pub fn seed_run(&self, graph: &RunGraphSnapshot) -> Result<(), AcddError> {
        self.exec_tx(|tx| tx.insert_run_graph(graph))
    }

    fn sample_run_record(
        run_id: RunId,
        run_name: RunName,
        workspace: &str,
        isolation: IsolationMode,
        worktree: Option<&str>,
    ) -> Result<RunRecord, AcddError> {
        let dummy_commit = CommitOid::new("0123456789abcdef0123456789abcdef01234567")?;
        let spec_path = format!("docs/milestones/{run_name}.md");
        let branch = format!("milestone/{run_name}");
        Ok(RunRecord {
            run_id,
            run_name,
            collection: Some("milestones".to_owned()),
            workspace: workspace.to_owned(),
            profile_id: acdd_core::contracts::ids::ProfileId::new("code")?,
            profile_json: r#"{"version":2}"#.to_owned(),
            spec_path: Some(spec_path),
            spec_id: None,
            spec_digest: "deadbeef".repeat(8),
            attached_specs: Vec::new(),
            is_ephemeral: false,
            isolation,
            target_base: Some("main".to_owned()),
            target_base_commit: Some(dummy_commit),
            branch: Some(branch),
            worktree: worktree.map(str::to_owned),
            trace_id: "0123456789abcdef0123456789abcdef"
                .parse()
                .expect("valid trace id"),
            status: RunStatus::Active,
            cancellation_reason: None,
            root_cycle_count: 0,
            generation: 1,
            created_at: "2026-11-17T10:00:00.000Z".to_owned(),
            completed_at: None,
        })
    }

    /// Build a minimal valid [`RunGraphSnapshot`] with `task_refs` (`task:<ref>` + `build` gate).
    pub fn build_sample_graph(
        run_id: &str,
        run_name: &str,
        workspace: &str,
        worktree: Option<&str>,
        task_refs: &[&str],
    ) -> Result<RunGraphSnapshot, AcddError> {
        let rid = RunId::new(run_id)?;
        let rname = RunName::new(run_name)?;
        let dummy_tree = TreeOid::new("fedcba9876543210fedcba9876543210fedcba98")?;
        let run = Self::sample_run_record(
            rid.clone(),
            rname.clone(),
            workspace,
            IsolationMode::Worktree,
            worktree,
        )?;

        let mut nodes = vec![GateNodeRecord {
            run_id: rid.clone(),
            node_id: acdd_core::contracts::ids::NodeId::new("tasks#0")?,
            parent_id: None,
            kind: NodeKind::Container,
            task_ref: None,
            gate_id: acdd_core::contracts::ids::NodeGateId::new("tasks#0")?,
            seq_order: 0,
            status: NodeStatus::Ready,
            node_version: 1,
            isolation: IsolationMode::Worktree,
            attempt: 0,
            cycle_count: 0,
            max_attempts: 3,
            claim_revision: 0,
            contract_revision: 1,
            worker_id: None,
            session_fingerprint: None,
            branch: None,
            worktree: None,
            baseline_commit: None,
            claim_tree: None,
            accepted_tree: None,
            accepted_definition_digest: None,
            tags: vec!["default".to_owned()],
            invariants: InvariantsState::default(),
            scope: Vec::new(),
            extended_scope: Vec::new(),
            active_span_id: None,
            last_session_id: None,
            reuse_count: 0,
            last_context_tokens: None,
        }];

        let mut seq = 1u32;
        for &tref in task_refs {
            let task_ref = TaskRef::new(tref)?;
            let task_node_id = format!("task:{tref}");
            nodes.push(GateNodeRecord {
                run_id: rid.clone(),
                node_id: acdd_core::contracts::ids::NodeId::new(task_node_id.clone())?,
                parent_id: Some(acdd_core::contracts::ids::NodeId::new("tasks#0")?),
                kind: NodeKind::Container,
                task_ref: Some(task_ref.clone()),
                gate_id: acdd_core::contracts::ids::NodeGateId::task_container(),
                seq_order: seq,
                status: NodeStatus::Ready,
                node_version: 1,
                isolation: IsolationMode::Worktree,
                attempt: 0,
                cycle_count: 0,
                max_attempts: 3,
                claim_revision: 0,
                contract_revision: 1,
                worker_id: None,
                session_fingerprint: None,
                branch: Some(format!("task/{run_name}-{tref}")),
                worktree: None,
                baseline_commit: None,
                claim_tree: None,
                accepted_tree: None,
                accepted_definition_digest: None,
                tags: vec!["default".to_owned()],
                invariants: InvariantsState::default(),
                scope: vec![format!("src/{tref}.rs")],
                extended_scope: Vec::new(),
                active_span_id: None,
                last_session_id: None,
                reuse_count: 0,
                last_context_tokens: None,
            });
            seq += 1;

            nodes.push(GateNodeRecord {
                run_id: rid.clone(),
                node_id: acdd_core::contracts::ids::NodeId::new(format!("task:{tref}:build"))?,
                parent_id: Some(acdd_core::contracts::ids::NodeId::new(task_node_id)?),
                kind: NodeKind::Gate,
                task_ref: Some(task_ref),
                gate_id: acdd_core::contracts::ids::NodeGateId::new("build")?,
                seq_order: seq,
                status: NodeStatus::Ready,
                node_version: 1,
                isolation: IsolationMode::Worktree,
                attempt: 0,
                cycle_count: 0,
                max_attempts: 3,
                claim_revision: 0,
                contract_revision: 1,
                worker_id: None,
                session_fingerprint: None,
                branch: Some(format!("task/{run_name}-{tref}")),
                worktree: None,
                baseline_commit: None,
                claim_tree: Some(dummy_tree.clone()),
                accepted_tree: None,
                accepted_definition_digest: None,
                tags: vec!["default".to_owned()],
                invariants: InvariantsState::default(),
                scope: vec![format!("src/{tref}.rs")],
                extended_scope: Vec::new(),
                active_span_id: None,
                last_session_id: None,
                reuse_count: 0,
                last_context_tokens: None,
            });
            seq += 1;
        }

        Ok(RunGraphSnapshot {
            run,
            nodes,
            dependencies: Vec::<TaskDependencyRecord>::new(),
            subtasks: Vec::new(),
            claims: Vec::new(),
            traces: Vec::new(),
            artifacts: Vec::new(),
        })
    }

    /// Construct a canonical [`MachineTaskSpec`] fixture for state-machine tests.
    pub fn make_sample_task(
        name: &str,
        tags: &[&str],
        scope: &[&str],
        deps: &[&str],
        run_id: &RunId,
    ) -> MachineTaskSpec {
        MachineTaskSpec {
            task_ref: TaskRef::new(name).expect("valid task_ref"),
            tags: tags.iter().map(|s| (*s).to_owned()).collect(),
            scope: scope.iter().map(|s| (*s).to_owned()).collect(),
            extended_scope: Vec::new(),
            invariants: vec!["INV-1".to_owned()],
            depends_on: deps
                .iter()
                .map(|d| MachineTaskDep {
                    depends_on_workspace: "/repo".to_owned(),
                    depends_on_run_id: run_id.clone(),
                    depends_on_ref: acdd_core::contracts::ids::DepTaskTarget::Task(
                        TaskRef::new(*d).expect("valid dep task_ref"),
                    ),
                })
                .collect(),
            subtasks: vec![MachineSubtaskInput {
                subtask_ref: SubtaskRef::new("S1").expect("valid subtask_ref"),
                title: "Implement core".to_owned(),
                status: SubtaskStatus::Completed,
                evidence: Some("implemented and tested".to_owned()),
            }],
        }
    }

    /// Build the canonical [`MachineProfileInput`] fixture used by state-machine integration tests.
    pub fn canonical_machine_profile(isolation: IsolationMode) -> MachineProfileInput {
        let gate_id = |s: &str| GateId::new(s).expect("valid gate_id");
        let selector = |s: &str| s.parse::<GateSelector>().expect("valid selector");
        let mut bp_schema = SchemaDef::object();
        bp_schema
            .properties
            .insert("tasks".to_owned(), SchemaDef::object());
        bp_schema.required = vec!["tasks".to_owned()];
        let review_schema: SchemaDef = serde_json::from_value(serde_json::json!({
            "type": "object",
            "required": ["decision", "summary", "contours"],
            "additionalProperties": false,
            "properties": {
                "decision": { "type": "string", "enum": ["pass"] },
                "summary": { "type": "string", "minLength": 1 },
                "notes": { "type": "string" },
                "contours": {
                    "type": "object",
                    "minProperties": 1,
                    "additionalProperties": {
                        "type": "object",
                        "required": ["applicable", "evidence"],
                        "additionalProperties": false,
                        "properties": {
                            "applicable": { "type": "boolean" },
                            "evidence": { "type": "string", "minLength": 1 }
                        }
                    }
                }
            }
        }))
        .expect("valid canonical review schema");

        let synthesize = MachineGateDef {
            agent: Some("architect".to_owned()),
            proof: MachineProofKind::CustomSchema("blueprint".to_owned()),
            pass: Some("review".to_owned()),
            ..MachineGateDef::minimal(gate_id("synthesize"))
        };
        let bp_review = MachineGateDef {
            agent: Some("independent_reviewer".to_owned()),
            proof: MachineProofKind::CustomSchema("review".to_owned()),
            contours: vec![
                "claims".to_owned(),
                "project_isolation".to_owned(),
                "administration".to_owned(),
            ],
            independent_from: vec![selector("synthesize")],
            fail: Some(MachineFailRouting::Scalar("synthesize".to_owned())),
            save: SavePolicy::Readonly(SaveOptions {
                immutable: true,
                ..Default::default()
            }),
            ..MachineGateDef::minimal(gate_id("review"))
        };
        let blueprint_synthesis = MachineGateDef {
            children: vec![synthesize, bp_review],
            ..MachineGateDef::minimal(gate_id("blueprint_synthesis"))
        };

        let build = MachineGateDef {
            agent: Some("builder".to_owned()),
            proof: MachineProofKind::Command,
            command: Some("build_check".to_owned()),
            pass: Some("review".to_owned()),
            save: SavePolicy::None,
            ..MachineGateDef::minimal(gate_id("build"))
        };
        let task_review = MachineGateDef {
            agent: Some("independent_reviewer".to_owned()),
            proof: MachineProofKind::CustomSchema("review".to_owned()),
            contours: vec!["paths".to_owned(), "claims".to_owned()],
            independent_from: vec![selector("build")],
            need: vec![crate::workflow::schema::NeedRequirement::Single(selector(
                "build",
            ))],
            pass: Some("deliver".to_owned()),
            fail: Some(MachineFailRouting::Scalar("build".to_owned())),
            save: SavePolicy::Readonly(SaveOptions {
                immutable: true,
                ..Default::default()
            }),
            ..MachineGateDef::minimal(gate_id("review"))
        };
        let deliver_save = if isolation == IsolationMode::InPlace {
            SavePolicy::None
        } else {
            SavePolicy::Commit(SaveOptions {
                immutable: true,
                ..Default::default()
            })
        };
        let deliver = MachineGateDef {
            agent: Some("independent_reviewer".to_owned()),
            independent_from: vec![selector("build")],
            need: vec![
                crate::workflow::schema::NeedRequirement::Single(selector("build")),
                crate::workflow::schema::NeedRequirement::Single(selector("review")),
            ],
            fail: Some(MachineFailRouting::Scalar("build".to_owned())),
            save: deliver_save,
            ..MachineGateDef::minimal(gate_id("deliver"))
        };

        let verify_root = MachineGateDef {
            proof: MachineProofKind::Command,
            command: Some("verify_all".to_owned()),
            pass: Some("integration_review".to_owned()),
            fail: Some(MachineFailRouting::Scalar("polish".to_owned())),
            max_attempts: 3,
            ..MachineGateDef::minimal(gate_id("verify"))
        };
        let polish = MachineGateDef {
            agent: Some("builder".to_owned()),
            proof: MachineProofKind::Command,
            command: Some("verify_all".to_owned()),
            scope: vec!["docs/**".to_owned(), ".acdd/workflows/**".to_owned()],
            pass: Some("verify".to_owned()),
            max_attempts: 3,
            ..MachineGateDef::minimal(gate_id("polish"))
        };
        let integration_review = MachineGateDef {
            agent: Some("independent_reviewer".to_owned()),
            proof: MachineProofKind::CustomSchema("review".to_owned()),
            contours: vec!["paths".to_owned(), "claims".to_owned()],
            independent_from: vec![selector("polish"), selector("tasks.build")],
            need: vec![crate::workflow::schema::NeedRequirement::Single(selector(
                "verify",
            ))],
            pass: Some("handoff".to_owned()),
            fail: Some(MachineFailRouting::Scalar("polish".to_owned())),
            save: SavePolicy::Readonly(SaveOptions {
                immutable: true,
                ..Default::default()
            }),
            ..MachineGateDef::minimal(gate_id("integration_review"))
        };
        let handoff = MachineGateDef {
            agent: Some("independent_reviewer".to_owned()),
            need: vec![
                crate::workflow::schema::NeedRequirement::Single(selector("verify")),
                crate::workflow::schema::NeedRequirement::Single(selector("integration_review")),
            ],
            fail: Some(MachineFailRouting::Scalar("polish".to_owned())),
            save: SavePolicy::Handoff(HandoffSaveConfig {
                immutable: true,
                archive: true,
                prune: true,
                commit_scope: isolation != IsolationMode::InPlace,
                ..Default::default()
            }),
            ..MachineGateDef::minimal(gate_id("handoff"))
        };
        let tasks_container = MachineGateDef {
            swarm: Some(SwarmDef {
                over: WithSource::Expr("spec.tasks".to_owned()),
                gates: vec![build, task_review, deliver],
                max_concurrency: None,
                supervisor: None,
            }),
            ..MachineGateDef::minimal(gate_id("tasks"))
        };

        MachineProfileInput {
            profile_id: acdd_core::contracts::ids::ProfileId::new("default")
                .expect("valid default profile_id"),
            profile_json: "{}".to_owned(),
            git: MachineGitPolicy {
                isolation,
                ..Default::default()
            },
            default_save: SaveAction::Commit,
            protected_paths: vec!["Cargo.toml".to_owned(), "build.rs".to_owned()],
            tags: BTreeSet::from(["code".to_owned(), "docs".to_owned(), "urgent".to_owned()]),
            proof_schemas: BTreeMap::from([
                ("blueprint".to_owned(), bp_schema),
                ("review".to_owned(), review_schema),
            ]),
            max_review_cycles: 3,
            gates: vec![
                blueprint_synthesis,
                tasks_container,
                verify_root,
                polish,
                integration_review,
                handoff,
            ],
        }
    }

    /// Build a full profile-driven [`RunGraphSnapshot`] (`T1`, `T2 -> T1`, `T3`) for machine tests.
    pub fn build_machine_sample_graph(
        isolation: IsolationMode,
        with_pre_task: bool,
    ) -> (MachineProfileInput, RunGraphSnapshot) {
        let mut profile = Self::canonical_machine_profile(isolation);
        if !with_pre_task {
            profile.gates.remove(0);
        }

        let run_id = RunId::new("run-1").expect("valid run_id");
        let run_name = RunName::new("AC-100").expect("valid run_name");
        let base_run = Self::sample_run_record(
            run_id.clone(),
            run_name.clone(),
            "/repo",
            isolation,
            Some("/repo/.worktrees/AC-100"),
        )
        .expect("valid sample run record");
        let input = BuildGraphInput {
            run_id: run_id.clone(),
            run_name,
            collection: base_run.collection,
            workspace: base_run.workspace,
            spec_path: base_run.spec_path,
            is_ephemeral: base_run.is_ephemeral,
            target_base: base_run.target_base,
            target_base_commit: base_run.target_base_commit,
            branch: base_run.branch,
            worktree: base_run.worktree,
            trace_id: base_run.trace_id,
            created_at: "2026-11-17T09:00:00.000Z".to_owned(),
            spec: MachineSpecInput {
                tasks: vec![
                    Self::make_sample_task("T1", &["code"], &["crates/a/**"], &[], &run_id),
                    Self::make_sample_task("T2", &["code"], &["crates/b/**"], &["T1"], &run_id),
                    Self::make_sample_task("T3", &["docs"], &["docs/guide/**"], &[], &run_id),
                ],
                spec_digest: "spec-sha".to_owned(),
            },
        };
        let snap = build_initial_run_graph(&profile, &input).expect("valid machine sample graph");
        (profile, snap)
    }

    /// Execute a [`StateCommand`] against this harness backend.
    pub fn execute(
        &self,
        config: &crate::usecases::StateEngineConfig,
        provider: &acdd_core::ports::CompositeDomainProvider,
        cmd: crate::usecases::StateCommand,
    ) -> Result<crate::usecases::StateCommandOutput, AcddError> {
        crate::usecases::execute_on(config, self, provider, cmd)
    }
}

crate::store::impl_state_reader_delegate!(RunHarness, |s| s.reader());

impl StateBackend for RunHarness {
    fn exec_tx_dyn(
        &self,
        f: &mut dyn FnMut(&mut dyn StateTx) -> Result<(), AcddError>,
    ) -> Result<(), AcddError> {
        match &self.inner {
            HarnessBackend::Memory(m) => m.exec_tx_dyn(f),
            HarnessBackend::Disk { backend, .. } => backend.exec_tx_dyn(f),
        }
    }

    fn after_commit_maintenance(&self) -> Result<(), AcddError> {
        match &self.inner {
            HarnessBackend::Memory(m) => m.after_commit_maintenance(),
            HarnessBackend::Disk { backend, .. } => backend.after_commit_maintenance(),
        }
    }
}
