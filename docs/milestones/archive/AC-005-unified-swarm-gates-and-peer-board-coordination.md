---
id: AC-005-unified-swarm-gates-and-peer-board-coordination
title: 'Unified swarm gates (swarm: executor, mode: linear | parallel), extended when:, operational acdd swarm, and peer blackboard coordination'
doc_type: contract
status: completed
depends_on:
- AR-002-modularize-db-reader-and-traversal
- AR-003-unified-lint-engine-and-documentation-profile
- AC-006-universal-repository-memory-synthesis
guidance:
  hitl: pro
owners:
- .acdd/workflows/
- crates/acdd-core/src/
- crates/acdd-state/src/
- crates/acdd-state/tests/
- src/state_bridge/
- src/format/
- src/cli/
- src/mcp/
- tests/acdd/
- tests/mcp/
- tests/commitment_integrity/state_boundaries.rs
- docs/adr/
- docs/architecture/
- docs/reference/
- docs/runbooks/
- skills/acdd/
- ROADMAP.md
- CHANGELOG.md
- scripts/check-full-repo.sh
- scripts/test-macos-ssh.sh
- docs/milestones/AC-005-unified-swarm-gates-and-peer-board-coordination.md
invariants:
- 'INV-UNIFIED-GATE-MODE: Every GateDef executes with zero special-cased TasksBlock (- tasks:): container gates use mode: linear (default) or mode: parallel, while dynamic sharded gates use first-class swarm: { over, gates, max_concurrency, supervisor? } alongside command: and agent:, addressed by uniform hierarchical cursors (poll[telegram], implement[core-cleanup].build).'
- 'INV-SWARM-OVER-AND-WITH: swarm.over resolves a single reference, pipe-separated fallback chain (spec.tasks | blueprint.tasks), YAML list ([spec.tasks, blueprint.tasks]), { count: N }, or { items, args }, evaluating left-to-right across spec.<field>, input.<field>, and <gate_id>.<field> to the first non-empty collection bounded by max_concurrency; GateDef.with remains strictly for call:/check: parameters.'
- 'INV-EXTENDED-WHEN: Native GateDef.when lifts the root-gate ban in schema.rs/validate.rs and extends workflow/when.rs into a pure boolean predicate (!, &, +, |, parentheses) over tags, spec.*, input.*, <gate_id>.*, item.*, event.*, and diff.*, keeping | strictly boolean OR inside when: while | in swarm.over is left-to-right non-empty collection fallback.'
- 'INV-LOCKFREE-NON-MUTATING-SWARM: repo.lock acquisition and Git TreeOid snapshot checks apply strictly when save != none; save: none parallel branches and dynamic swarm shards execute concurrently under optimistic SQLite BEGIN IMMEDIATE CAS (claim_revision + node_version).'
- 'INV-DISJOINT-MUTATING-PARALLELISM: Concurrent save != none branches under mode: parallel or swarm: enforce disjoint admitted scope globs (failing closed with TASK_SCOPE_CONFLICT) or execute in isolated per-item/per-branch worktrees integrated deterministically via git_ops/integrate.rs.'
- 'INV-BOUNDED-SWARM-BARRIER: A mode: parallel container opens all admitted child gates[] simultaneously up to max_concurrency, waits for in-flight siblings to settle, and aggregates all branch rejection_findings into one consolidated batch before routing once to GateDef.fail; optional lazy swarm.supervisor: { agent, wake_on, interval_seconds?, max_interventions? } stays non-blocking at 0 tokens while shards progress cleanly and closes automatically on settled.'
- 'INV-MENTION-SCOPED-PEER-WAIT: Operational acdd swarm claim | pulse | wait (< 5 ms read-only pulse, mandatory --timeout, optional DomainProvider::swarm_health hooks) stays separate from semantic acdd blackboard messages; acdd_blackboard(action: "wait", since_seq, mentions_only) defaults to mentions_only: true so unrelated traffic incurs zero wakeups, waking immediately on matching SQLite commit/notify (@<worker_id>, @<node_cursor>, @agent:<agent>, @coordinator, @all) with thread_id and monotonic seq.'
- 'INV-GROUPED-SAVE-AND-AGENT-SCHEMA: WorkflowDef v2 renames roles/role to agents/agent (adding built-in coordinator: { mode: inline } and structured AgentReusePolicy: never | on_reject | always | { policy, max_reuses?, max_context_tokens? } backed by persisted gate_nodes last_session_id/reuse_count/last_context_tokens and automatic fresh-session reset) and replaces scattered SavePolicy booleans + receipt flags with mutually exclusive save variants (none | readonly | snapshot | commit | handoff: { archive, prune, commit_scope, immutable, scope_mode?: lazy|strict|off, repack?: none|linear|by_task|last|squash, report? }), where save: handoff integrates only mutating swarm/parallel worktrees, commits admitted self.scope atomically, defaults to scope_mode: lazy (with Acdd-Integrated trailers and non-blocking pre-handoff polish), and supports fail-closed worktree-only Git repacking.'
- 'INV-HIERARCHICAL-GROUP-COORDINATORS: Any linear, parallel, or swarm GateDef acts as a composable group (arbitrarily nested via gates[]) that may bind an optional coordinator: <agent>; each group coordinator binds automatically to thread_id = <container_cursor> and @coordinator/@<group_cursor> mentions, supports bounded hot wait(timeout_seconds) plus persistent session_id handoff, and isolates intra-group chatter from parent or sibling coordinators.'
- 'INV-CORE-LEAF: Keep pure unified-gate, swarm, and blackboard DTOs (GateMode, SwarmDef, SwarmSupervisorDef, AgentReusePolicy, WithSource, NamespaceRoot, BlackboardRecipient, BlackboardWaitReq, SwarmPulseResp) in acdd-core free of SQLite, Git, HTTP, or filesystem I/O.'
- 'INV-DOCS-AND-EXAMPLES-COEVOLUTION: Every AC-005 capability ships in the same milestone with updated ADR-0003, architecture/reference/runbook docs, executable .acdd/workflows/*.yaml and skills/acdd/references/acdd-workflow-examples/*.yaml examples, skills/acdd/SKILL.md, ROADMAP.md, and CHANGELOG.md passing acdd docs check and acdd validate.'
acceptance_criteria:
- 'AC-1: GIVEN any v2 WorkflowDef or embedded workflow (base, code, documentation, .acdd/workflows/default.yaml, .acdd/workflows/hotfix.yaml), WHEN parsed and validated, THEN TasksBlock (- tasks:) is removed in favor of first-class swarm: executors and mode: linear|parallel containers with uniform hierarchical cursors, roles/role are renamed to agents/agent with structured reuse ({ policy, max_reuses?, max_context_tokens? } or shorthand never|on_reject|always, rejecting legacy keys with ACDD_WORKFLOW_SCHEMA_INVALID), SavePolicy + receipt collapse into mutually exclusive save variants (including save: handoff with scope_mode: lazy default and worktree-only repack), and pre-handoff polish commits absorb cleanly without TASK_NOT_INTEGRATED false failures.'
- 'AC-2: GIVEN a swarm: gate declaring swarm.over (single ref, pipe chain spec.tasks | blueprint.tasks, YAML list, { count: N }, or { items, args }), WHEN resolved across spec.<field>, input.<field>, and <gate_id>.<field>, THEN the first non-empty collection materializes deterministic shards in shard order bounded by max_concurrency and propagates typed gate_artifacts into ClaimResp.inputs while keeping GateDef.with strictly for call:/check:; malformed refs or invalid namespaces fail closed with ACDD_WORKFLOW_SCHEMA_INVALID.'
- 'AC-3: GIVEN root, container, or shard gates declaring extended native GateDef.when expressions over tags, spec.*, input.*, <gate_id>.*, item.*, event.*, and diff.*, WHEN evaluated during graph admission or shard materialization, THEN boolean operators (!, &, +, |, parentheses) admit or skip gates deterministically without root-gate bans; invalid syntax or unknown roots fail closed with ACDD_WORKFLOW_SCHEMA_INVALID.'
- 'AC-4: GIVEN a mode: parallel or swarm: container with concurrent children, WHEN save: none branches execute, THEN claim/verify/submit proceed lock-free under SQLite BEGIN IMMEDIATE CAS with zero repo.lock acquisition; WHEN save != none branches overlap in admitted scope without worktree isolation, THEN admission fails closed with TASK_SCOPE_CONFLICT; WHEN branches reject, THEN the barrier waits for in-flight siblings and consolidates all rejection_findings into one fail routing while lazy swarm.supervisor consumes 0 tokens when shards progress cleanly and closes automatically on settled.'
- 'AC-5: GIVEN SQLite state schema migrated v4 -> v5 (apply_v5, CURRENT_SCHEMA_VERSION = 5) with blackboard @mentions, thread_id, and monotonic seq, WHEN a worker calls operational acdd swarm claim|pulse|wait (< 5 ms read-only pulse, mandatory --timeout) or semantic acdd_blackboard(action: "wait", since_seq, mentions_only) (default mentions_only: true), THEN unrelated traffic causes zero wakeups, matching @mentions (@<worker_id>, @<node_cursor>, @agent:<name>, @coordinator, @all) wake immediately with structured payloads, and nested GateDef.coordinator bindings isolate @coordinator pings to the nearest enclosing group.'
- 'AC-6: GIVEN the completed AC-005 tree, WHEN audited and verified, THEN ADR-0003, docs/architecture/, docs/reference/{workflows,tasks,cli,mcp-tools,configuration}.md, docs/runbooks/, .acdd/workflows/*.yaml, skills/acdd/references/acdd-workflow-examples/*.yaml, skills/acdd/SKILL.md, ROADMAP.md, and CHANGELOG.md are updated and pass acdd docs check, acdd validate, commitment_integrity, and operator sign-off.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
- agent-instructions
closure:
  status: completed
  closed_at: 2026-12-06T18:06:34.676Z
  target_base: dev
  target_base_commit: fcef0120829550be915f5e611a70a6d2bbc149e5
  task_receipts:
    adr-docs-skills-and-examples-coevolution:
      run_id: AC-005-unified-swarm-20261205232733-1968170-1
      node_cursor: root:adr-docs-skills-and-examples-coevolution.deliver
      gate_id: deliver
      worker_id: reviewer-w5-1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 7f1f371b36a27e6fd7f5b3340a9a466736f5d4a3
      committed_oid: e46f2264c305f7e764bd7967a86113bceeb7489f
      accepted_at: 2026-12-06T10:49:20.518Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
        review_summary: Deliver Wave 5 (adr-docs-skills-and-examples-coevolution) after passing independent review.
    human-guided-gate-proof-and-logic-audit:
      run_id: AC-005-unified-swarm-20261205232733-1968170-1
      node_cursor: root:human-guided-gate-proof-and-logic-audit.deliver
      gate_id: deliver
      worker_id: reviewer-w6-1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 6086e9dcbb3a9ceaf3e630b97fa72461a78fd285
      committed_oid: 5e7addf85955af0c22b6d15728f7cb6ebfcc10a7
      accepted_at: 2026-12-06T13:20:18.091Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
        review_summary: Delivered human-guided-gate-proof-and-logic-audit after independent review pass.
    parallel-barrier-and-lockfree-cas:
      run_id: AC-005-unified-swarm-20261205232733-1968170-1
      node_cursor: root:parallel-barrier-and-lockfree-cas.deliver
      gate_id: deliver
      worker_id: reviewer-w2-pro-7
      claim_revision: 1
      contract_revision: 2
      candidate_tree: fea6073f5c6f37ef40d6f585c476102234fb4274
      committed_oid: cd1d930c0dae45ddc31af4bee2a6e03cfb2decaf
      accepted_at: 2026-12-06T05:59:37.077Z
      rollup:
        verified_invariants:
          applicable: []
          verified:
          - INV-CORE-LEAF
          - INV-STATE-NO-INDEX
          - INV-STATE-BRIDGE-BOUNDARY
          - INV-STATE-PURE-MACHINE
          - INV-STATE-SQLITE-CONFINED
          - INV-SINGLE-OWNER
          - INV-GIT-SINGLE-OWNER
          - INV-NO-DEAD-CODE-SHIMS
          - INV-LOCKFREE-NON-MUTATING-SWARM
          - INV-DISJOINT-MUTATING-PARALLELISM
          - INV-BOUNDED-SWARM-BARRIER
          - INV-GROUPED-SAVE-AND-AGENT-SCHEMA
        review_summary: Delivered Wave 2 parallel-barrier-and-lockfree-cas after independent review R7 pass (tests/acdd/swarm 15/15, acdd-state 75/75, acdd-core 49/49, contextunity-acdd 43/43, commitment_integrity 11/11, clippy 0 warnings, acdd lint 0 errors).
    sqlite-v4-and-handoff-repack:
      run_id: AC-005-unified-swarm-20261205232733-1968170-1
      node_cursor: root:sqlite-v4-and-handoff-repack.deliver
      gate_id: deliver
      worker_id: reviewer-w1-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 7fd1010a892391d3570d8a2886f0af1705cd0f8c
      committed_oid: 0733ce38cba82e57e26d43c0e271b71b85e3e315
      accepted_at: 2026-12-06T03:41:22.055Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
        review_summary: Deliver Wave 1 sqlite-v4-and-handoff-repack after independent review pass.
    swarm-contract-and-schema-freeze:
      run_id: AC-005-unified-swarm-20261205232733-1968170-1
      node_cursor: root:swarm-contract-and-schema-freeze.deliver
      gate_id: deliver
      worker_id: reviewer-w0-pro-3
      claim_revision: 1
      contract_revision: 14
      candidate_tree: 4cfc86acb82e578a7f54f34adda999ddb472e8c3
      committed_oid: 576e8436eac1560c542311e6ad8db3b0490b6975
      accepted_at: 2026-12-06T03:24:26.117Z
      rollup:
        verified_invariants:
          applicable: []
          verified:
          - INV-CORE-LEAF
          - INV-STATE-NO-INDEX
          - INV-STATE-BRIDGE-BOUNDARY
          - INV-STATE-PURE-MACHINE
          - INV-STATE-SQLITE-CONFINED
          - INV-SINGLE-OWNER
          - INV-GIT-SINGLE-OWNER
          - INV-NO-DEAD-CODE-SHIMS
        review_summary: 'Wave 0 delivered: froze Variant A swarm/blackboard DTOs in acdd-core, completed WorkflowDef v2 cutover (agents/agent, swarm: executor, mutually exclusive SavePolicy variants including Handoff, root-gate when: lift, canonical gate_closes_container), migrated embedded/repo workflows and callers, and registered tests/acdd/swarm.rs with all workspace Clippy, lint, docs, validate, and test suites passing.'
    swarm-executor-coalescing-and-when:
      run_id: AC-005-unified-swarm-20261205232733-1968170-1
      node_cursor: root:swarm-executor-coalescing-and-when.deliver
      gate_id: deliver
      worker_id: reviewer-w3-pro-9
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 99cdcebf6336f0eb90b81736727981781c2f2044
      committed_oid: ab89ab42f8a8713c141933bc1605513d9f869da6
      accepted_at: 2026-12-06T09:25:30.406Z
      rollup:
        verified_invariants:
          applicable: []
          verified:
          - INV-SINGLE-OWNER
          - INV-RUN-SCOPED-SPEC-SSOT
          - INV-SWARM-OVER-AND-WITH
          - INV-EXTENDED-WHEN
          - INV-BOUNDED-SWARM-BARRIER
        review_summary: Deliver Wave 3 swarm-executor-coalescing-and-when after independent R9 review pass (tests/acdd/swarm 19/19, acdd-state 75/75, commitment_integrity 11/11, clippy 0 warnings, acdd lint 0 errors, net prod LOC ~3141 <= 3200).
    swarm-ops-and-peer-blackboard:
      run_id: AC-005-unified-swarm-20261205232733-1968170-1
      node_cursor: root:swarm-ops-and-peer-blackboard.deliver
      gate_id: deliver
      worker_id: reviewer-w4-pro-3
      claim_revision: 1
      contract_revision: 8
      candidate_tree: 87bb21fad525bda45a69f3e265635eddf066ed1f
      committed_oid: c8912005f67712cbcf555697f9c178794541c478
      accepted_at: 2026-12-06T10:39:14.135Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
        review_summary: Deliver Wave 4 swarm-ops-and-peer-blackboard after independent R3 review pass (tests/acdd swarm 21/21, tests/mcp 173/173, submit_blackboard_hints 1/1, acdd-state 75/75, acdd-core 49/49, contextunity-acdd 43/43, commitment_integrity 11/11, clippy 0 warnings, acdd lint 0 errors, net prod LOC ~1142 <= 1200).
  rollup:
    verified_invariants:
      applicable: []
      verified:
      - INV-CORE-LEAF
      - INV-STATE-NO-INDEX
      - INV-STATE-BRIDGE-BOUNDARY
      - INV-STATE-PURE-MACHINE
      - INV-STATE-SQLITE-CONFINED
      - INV-SINGLE-OWNER
      - INV-GIT-SINGLE-OWNER
      - INV-NO-DEAD-CODE-SHIMS
      - INV-LOCKFREE-NON-MUTATING-SWARM
      - INV-DISJOINT-MUTATING-PARALLELISM
      - INV-BOUNDED-SWARM-BARRIER
      - INV-GROUPED-SAVE-AND-AGENT-SCHEMA
      - INV-RUN-SCOPED-SPEC-SSOT
      - INV-SWARM-OVER-AND-WITH
      - INV-EXTENDED-WHEN
    decisions:
    - |-
      AC-005 Blueprint Architectural Decision & AUTHORITY_GAP Notice:

      1. Canonical Owners & Layering:
         - crates/acdd-core/src/: Pure leaf DTOs (GateMode, AgentReusePolicy, WithSource, NamespaceRoot, BlackboardRecipient, BlackboardWaitReq) with zero I/O/SQLite (INV-CORE-LEAF).
         - crates/acdd-state/src/workflow/: Single owner of WorkflowDef v2 schema, inheritance/patching, validation, and extended WhenExpr AST (no TasksBlock/roles fallback shims).
         - crates/acdd-state/src/machine/: Pure functional transition planner (INV-STATE-PURE-MACHINE) for mode: linear|parallel|swarm child admission, barrier consolidation, and topological depends_on waves.
         - crates/acdd-state/src/store/sqlite/: Confined SQLite persistence (INV-STATE-SQLITE-CONFINED). IMPORTANT LIVE FINDING: migrations.rs is already at CURRENT_SCHEMA_VERSION = 3 (apply_v3 added runs.attached_specs_json). AC-005 MUST add idempotent apply_v4 (v3 -> v4, CURRENT_SCHEMA_VERSION = 4) for blackboard @mentions/thread_id/seq and gate_nodes reuse telemetry without rewriting v1/v2/v3.
         - crates/acdd-state/src/usecases/ & git_ops/: Lock-free save: none under SQLite BEGIN IMMEDIATE CAS (zero repo.lock / TreeOid); save != none requires disjoint scope globs (TASK_SCOPE_CONFLICT) or isolated worktree merge; save: handoff owns scope_mode (lazy|strict|off), Acdd-Integrated trailers, post-archive relative link rewriting + docs check, and worktree-only repack.
         - src/cli/ & src/mcp/ & src/format/: Thin transport adapters & ClaimResp.inputs rendering via state_bridge (INV-STATE-BRIDGE-BOUNDARY).

      2. Designs Weighed:
         - Rejected keeping TasksBlock as a compatibility shim in WorkflowDef v2; rejected in favor of hard cutover with fail-closed ACDD_WORKFLOW_SCHEMA_INVALID so there is one orthogonal execution model.
         - Rejected acquiring repo.lock for save: none shards; SQLite BEGIN IMMEDIATE CAS is sufficient and prevents lock contention.

      3. AUTHORITY_GAP Escalation (Pending Operator Review before claiming swarm-contract-and-schema-freeze):
         The spec's Pre-kickoff Simplification Proposal defines three unresolved architectural choices that alter Wave 0-3 schemas/CLI/MCP:
         (a) First-class `swarm: { over, gates, max_concurrency }` executor (keeping `with:` for `call:`/`check:`) vs `GateDef.mode: swarm` + `GateDef.with` coalescing.
         (b) Dedicated operational `acdd swarm claim | pulse | wait` (with <5ms read-only pulse + DomainProvider::swarm_health) vs overloading semantic `acdd blackboard`.
         (c) Lazy `swarm.supervisor` vs `GateDef.observer: true`.
         Additionally, spec task budgets in Waves 0-3 (~650-850 net LOC) exceed the ~400-500 prod LOC guideline and should be confirmed or split if desired.
    - |-
      AC-005 Revised Architectural Decision (Operator-Approved Variant A, Resolving #834):

      1. First-class `swarm:` Executor & `mode: linear | parallel`:
         - Plain `gates: [...]` containers run `mode: linear` (default) or `mode: parallel`.
         - Dynamic sharding uses first-class `swarm: { over, gates, max_concurrency, supervisor?: { agent, wake_on, interval_seconds?, max_interventions? } }` alongside `command:` and `agent:`.
         - `GateDef.with` stays strictly for `call:`/`check:` parameters; `GateDef.observer: true` is removed in favor of lazy `swarm.supervisor` (0 tokens when shards progress cleanly, auto-closes on `settled`).

      2. Operational `acdd swarm` vs Semantic `acdd blackboard`:
         - Operational `acdd swarm claim | pulse | wait` provides `< 5 ms` read-only `pulse`, mandatory `--timeout`, and optional `DomainProvider::swarm_health` hooks.
         - Semantic `acdd blackboard` remains strictly for knowledge messages (`decisions`, `findings`, `blockers`, `notes`) with `@mention` routing, `thread_id`, monotonic `seq`, and zero-token `wait(since_seq, mentions_only: true)`.

      3. Live SQLite Migration Alignment (`v3 -> v4`):
         - Live `crates/acdd-state/src/store/sqlite/schema.rs` is already `CURRENT_SCHEMA_VERSION = 3` (`apply_v3` added `runs.attached_specs_json`). Spec and Wave 1a updated to `apply_v4` (`v3 -> v4`, `CURRENT_SCHEMA_VERSION = 4`) without rewriting `v1`/`v2`/`v3`.

      4. Complete Wave 0 Caller Scope & Task Splits (`max_net_loc <= 480` per task):
         - Wave 0 (`swarm-contract-and-schema-freeze`, 450 LOC) includes all breaking callers from `code_map_impact` (`machine/{inputs,graph}.rs`, `usecases/{run,queries}.rs`, `usecases/lifecycle/{specs,runs}.rs`, `usecases/submit/{mod,post_save}.rs`, `runner/spawner.rs`, `context/tests.rs`, `tests/acdd/{claim_knapsack_and_sql_callers,runner_and_waves,profiles_and_inheritance}.rs`, `tests/acdd/fixtures/`).
         - Split SQLite v4 + `git_ops` handoff/repack into Wave 1 (`sqlite-v4-and-handoff-repack`, 400 LOC), parallel barrier/CAS into Wave 2 (`parallel-barrier-and-lockfree-cas`, 450 LOC), `swarm:` executor + `when:` into Wave 3 (`swarm-executor-coalescing-and-when`, 480 LOC), `acdd swarm` + `acdd blackboard` into Wave 4 (`swarm-ops-and-peer-blackboard`, 450 LOC), docs/examples/skills into Wave 5 (`adr-docs-skills-and-examples-coevolution`, 350 LOC), and operator walkthrough into Wave 6 (`human-guided-gate-proof-and-logic-audit`, 250 LOC).
    - |-
      Wave 0 (`swarm-contract-and-schema-freeze`) Rearchitect Decision (Addressing #841):

      1. Eliminated `machine/` Legacy Shim (`INV-UNIFIED-GATE-MODE`, `INV-NO-DEAD-CODE-SHIMS`):
         - Wave 0 MUST complete the cutover in `crates/acdd-state/src/machine/{inputs,mod,graph,verify}.rs`, `harness.rs`, `usecases/lifecycle/specs.rs`, `usecases/submit/{mod,freshness,post_save}.rs`, and `tests/acdd/spec_schemas/paths.rs`.
         - Remove `MachineTasksBlockDef`, `MachineSavePolicy`, `role`, and `receipt`; replace with uniform `GateMode`, `SwarmDef`, `agent`, `coordinator`, and `SavePolicy` so `to_machine_profile` preserves leaf/container `swarm:` and `handoff` configs without lossy translation.
         - Lift the root-gate `when:` ban in `machine/graph.rs` (`build_initial_run_graph` / `append_root_gate_nodes`) and cover it in `tests/acdd/swarm.rs`.

      2. Frozen DTO & `ids.rs` Contract Reconciliation:
         - Reconcile `GateId`/`NodeCursor`/`GateSelector` `"tasks"` rules in `crates/acdd-core/src/ids.rs` (docs, `GateSelector::from_str`, and unit tests -> 49/49 pass).
         - Add `WithSource::List(Vec<String>)` and `BlackboardRecipient::Agent(String)` in `crates/acdd-core/src/swarm.rs`, re-export all 9 frozen DTOs in `crates/acdd-core/src/lib.rs`, migrate `GateDispatchInfo` (`workflow/schema.rs` + `src/format/lifecycle.rs`) to `agent` + `AgentReusePolicy`, and accept scalar `save: handoff` in `SavePolicy::deserialize`.

      3. Reconciled `owners:` and Wave 0 `scope:` (`blueprint_gap` resolution):
         - Added `tests/mcp/` to `AC-005` `owners:` and updated Wave 0 `scope:` in `docs/milestones/AC-005-unified-swarm-gates-and-peer-board-coordination.md` (synced via `acdd sync`, `spec_digest: 8a710d30ebd5dc72a71eb8fc99c388da43dbbb92b7c49d1fca63eb71f48b0012`) to include: `src/state_bridge/mod.rs`, `src/format/lifecycle.rs`, `.acdd/workflows/{memory_optimize,website_update}.yaml`, `skills/acdd/references/acdd-workflow-examples/{audit,spec_planning}.yaml`, `crates/acdd-state/src/workflow/when.rs` (for `dead_tails.unused_public_api` cleanup on `normalize_optional_when`), the 7 failing `tests/mcp/` files, and all 14 extended `tests/acdd/` / `state_integration/` files.
         - Raised Wave 0 `Budget` to `~500` net LOC (still within `<= 500` guideline).

      4. Builder Verification Gate:
         - Before submitting `build`, pass `cargo test -p acdd-core --lib`, `cargo test -p acdd-state`, `cargo test -p contextunity-acdd --lib`, `cargo test --test mcp`, `cargo test --test acdd`, `cargo test --test commitment_integrity`, and `acdd lint` (0 errors on `crates/acdd-state/src`).
    - '{"approved_max_net_loc": 900, "reason": "Wave 2 legitimately introduces parallel.rs barrier state machine, max_concurrency scheduling, disjoint-scope TASK_SCOPE_CONFLICT, lock-free save:none CAS, and AgentReusePolicy evaluation; pro reviewer will audit for zero overengineering or duplication."}'
    - |-
      Wave 2 (`parallel-barrier-and-lockfree-cas`) Rearchitect Decision (Addressing #850 & #848):

      1. Expanded Wave 2 `scope:` cleanly (`spec_digest: f791f0f2fa18f64d066e83df86d675e2fd014b2568fa77f1b5132692ec0dce5f`, zero concurrent conflict with sequential Waves 3–4):
         - Added `crates/acdd-state/src/types.rs`, `crates/acdd-state/src/store/sqlite/`, `crates/acdd-state/src/context/`, `crates/acdd-state/src/runner/spawner.rs`, `crates/acdd-state/src/usecases/verify.rs`, and `crates/acdd-state/src/usecases/run.rs` (alongside existing `machine/`, `runner/waves.rs`, `usecases/commands/claim.rs`, `usecases/submit/`, `git_ops/`, `tests/acdd/swarm.rs`).
         - Updated Wave 2 budget in spec to `~900` net LOC matching coordinator approval `#849`.

      2. Eliminated Shims & Wired Canonical Owners:
         - **AgentReusePolicy end-to-end**: Remove the `gate_traces.log_relpath` file-read shim in `usecases/commands/claim.rs:393-437`. Wire `last_session_id`, `reuse_count`, and `last_context_tokens` on `GateNodeRecord` (`types.rs`) + `store/sqlite/{reader,tx}.rs`, surface `session_action` (`fresh | reuse` + `reason`) in `ClaimResp` (`context/`), evaluate `AgentReusePolicy` in `runner/waves.rs` + `runner/spawner.rs` + `usecases/run.rs`, and enforce `AgentReuseMode::OnReject` separately from `Always`.
         - **Consolidated parallel findings visibility**: Update `context/tiers.rs::latest_container_findings` to include owning/sibling `NodeKind::Container` findings, and set `reset_gate_id` in `machine/submit/parallel.rs:205` when `target_fail_id` triggers on `ArchitecturalDrift`.
         - **Full lock-free `save: none` + CAS retry**: Route ALL `SavePolicy::None` gates (not just `is_pure_root_save_none`) and lock-free `SubmitAction::Reject` across `claim.rs`, `usecases/verify.rs`, and `usecases/submit/mod.rs` without `repo.lock` or `TreeOid` snapshots; pass `LoadedRunGraph` into `submit_inner` (no double load); add bounded SQLite CAS retry on `BackendConflict` in `claim.rs` for concurrent `node: None` self-claims and sibling claims.
         - **Pure `machine/` barrier, concurrency, & deduplication**:
           - `machine/submit/parallel.rs`: escalate when any parked sibling already hit `max_attempts`; handle `target_fail_id: None` via `parent_node.cycle_count` + `review_cycles.rs` (supporting `RootGate`/`Container`); settle parked/pending siblings on escalation.
           - `machine/submit/mod.rs`: do not call `promote_parallel_window` while `has_barrier_pending_siblings` is true.
           - `machine/claim.rs`: enforce active `InProgress` count `< max_concurrency` across all parallel children.
           - `machine/reopen.rs` & `machine/sync.rs`: handle `GateMode::Parallel` containers cleanly instead of linear-only `idx == 0` / sequential sibling resets.
           - Deduplicate `ArtifactKind::Findings` serialization (`reject.rs` + `parallel.rs`) and parallel-parent checks (`submit/mod.rs` + `reject.rs`).

      3. Test Hygiene (`tests/acdd/swarm.rs`):
         - Convert pure SQLite state tests (`swarm.rs:634-887`) to `RunHarness::in_memory()`; add multi-threaded SQLite CAS race test (`BackendConflict` + concurrent `node: None` self-claim) and assertions for `ClaimResp.unresolved_findings`, barrier escalation, `AgentReuseMode::OnReject`, non-pure `save: none` lock-free execution, and distinct-worktree isolation bypassing `TASK_SCOPE_CONFLICT`.
    - '{"approved_max_net_loc": 1400, "reason": "Wave 2 expanded scope per #851 rearchitect across types.rs, store/sqlite/, context/, usecases/{run,verify,commands/claim,submit/*}, machine/{claim,reopen,sync,inputs,submit/*}, and runner/waves.rs; pro reviewer will audit for zero duplication or overengineering."}'
    - '{"approved_max_net_loc": 1500, "reason": "Wave 2 #855 defect fixes across run.rs, parallel.rs, tiers.rs, submit/mod.rs, reopen.rs, and sync.rs."}'
    - '{"approved_max_net_loc": 1600, "reason": "Wave 2 #859 defect fixes (reset_barrier_subtree, multi-level handle_root_container_completion, post_save unlocked closes_container ref-cleanup lock guard)."}'
    - '{"approved_max_net_loc": 1800, "reason": "Wave 2 #862 nested-Container parallel barrier fixes (subtree in-progress visibility, multi-level parallel completion/window promotion, and recursive escalated subtree settlement)."}'
    - '{"approved_max_net_loc": 1900, "reason": "Wave 2 #865 defect fixes (nested schedule/claim ancestor-descendant checks, container completion & ClaimOutcome::Cancelled, and parent_id receipt run completion guard)."}'
    - '{"approved_max_net_loc": 1150, "reason": "Wave 3 introduces new usecases/swarm.rs executor (swarm.over coalescing, dynamic shards, topological waves, lazy supervisor), extended WhenExpr AST/evaluator, and ClaimResp.inputs propagation; pro reviewer will audit for zero overengineering or duplication."}'
    - |-
      Wave 3 (`swarm-executor-coalescing-and-when`) Rearchitect Decision (Addressing #869):

      1. Expanded Wave 3 `scope:` & Budget (`spec_digest: 8c5e3f12e81bcb10bac759fa63a5c5da88d41c60f2f56901feb33d054aa6202e`):
         - Added `crates/acdd-state/src/machine/`, `crates/acdd-state/src/types.rs`, and `crates/acdd-state/src/store/sqlite/` alongside `workflow/{when,validate}.rs`, `usecases/` (covering `dto.rs`, `mod.rs`), `context/`, and `tests/acdd/swarm.rs` (zero conflict with sequential Waves 4–6).
         - Updated Wave 3 `Budget` in spec to `~950` net LOC.

      2. Single Pure State-Machine Owner (`INV-STATE-PURE-MACHINE`, `INV-SINGLE-OWNER`):
         - Eliminate the split state-machine/transition engine in `usecases/swarm.rs` and the post-submit `apply_sync_plan` transaction.
         - Move `swarm:` shard materialization, uniform hierarchical cursors (`<container>[<item_id>].<gate>`, no `tasks#0` hardcoding or cross-container `task:<shard>` collisions), `max_concurrency` sliding-window shard promotion, owning `swarm:` `Container` closure + `pass:` transitions, `is_post_task_root_node` ordering, and unified `WhenExpr` evaluation (`WhenEvalContext` including `diff.*`) into pure `machine/` inside single atomic transitions.

      3. Eliminate `ArtifactKind::Proof` Sentinels & `phantom_tested` Wrappers (`INV-NO-DEAD-CODE-SHIMS`, `ADR-0006`):
         - Remove `{ "__run_inputs", "__run_event", "__shard_inputs" }` `ArtifactKind::Proof` sentinels so `predecessor_proofs` is never polluted.
         - Add explicit `inputs` and `event` fields to `StartReq` (`usecases/dto.rs`) and `StateCommand::Start`, persist/propagate inputs cleanly without `ArtifactKind::Proof`, add first-class `ClaimResp.inputs: Option<Value>` (`context/types.rs`) with guaranteed `omitted_sections` accounting under ADR-0006, and remove `phantom_tested` wrappers (`StateEngine::start_with_inputs`, `GateContextAssembler::assemble`).

      4. Static Validation & `swarm.supervisor` Wiring (`AC-2`, `AC-3`):
         - Enforce closed `WithSource` namespace roots (`Spec | Input | Gate(known)` -> `ACDD_WORKFLOW_SCHEMA_INVALID`) in `workflow/validate.rs`, recurse `collect_gate_ids_recursive` into `g.swarm.gates`, and validate `sup.wake_on` triggers and `sup.max_interventions >= 1`.
         - Wire `swarm.supervisor` evaluation on `SubmitAction::Reject`, escalation, and terminal settlement, persisting container intervention counts against `sup.max_interventions` and asserting exact wakeup counts in `tests/acdd/swarm.rs`.
    - '{"approved_max_net_loc": 1800, "reason": "Wave 3 #870 rearchitect consolidated state-machine logic into pure machine/swarm.rs (1110 LOC, replacing untracked 785-LOC usecases/swarm.rs), SQLite v5 inputs/supervisor persistence, StartReq/ClaimResp.inputs, and extended WhenExpr; pro reviewer will audit for zero duplication or overengineering."}'
    - '{"approved_max_net_loc": 2100, "reason": "Wave 3 #870 rearchitect measured net LOC (+2031 including inline tests); pro reviewer will audit machine/swarm.rs and when.rs for conciseness and zero overengineering."}'
    - '{"approved_max_net_loc": 2500, "reason": "Wave 3 #875 R2 defect fixes (dynamic seq_order, container-scoped TaskGate/nested swarm, when: activation/trailing completion, supervisor effective statuses, ClaimResp.inputs byte accounting, and machine/swarm/ module split)."}'
    - '{"approved_max_net_loc": 2700, "reason": "Wave 3 #877 defect fixes (leaf swarm pass/fail, dynamic pre-task skip, skipped container descendant completion, propagate_container_completion shared helper, and nested swarm detection)."}'
    - '{"approved_max_net_loc": 2750, "reason": "Wave 3 #880 defect fixes (Task/TaskGate recursion in parallel/claim, parent_id.is_none guard on pre/post-task, top-level lookup priority, mid-run parallel skip window promotion, and run_spec_root)."}'
    - '{"approved_max_net_loc": 2900, "reason": "Wave 3 #883 defect fixes (Managed worktree shard isolation, static spec.tasks + max_concurrency, mid-run when: skip & diff.* observation, container-scoped callers, and reopen Task recursion)."}'
    - '{"approved_max_net_loc": 3050, "reason": "Wave 3 #886 defect fixes in machine/swarm/transitions.rs and patch-aware unlock_eligible_pending_tasks."}'
    - '{"approved_max_net_loc": 3150, "reason": "Wave 3 #889 defect fixes (barrier patch deduplication/merge, deferred static spec.tasks when:, and decoupled diff.* observation on save:none)."}'
    - '{"approved_max_net_loc": 3200, "reason": "Wave 3 #892 defect fixes (shared when-skip helper in transitions.rs, evaluate_pass newly Ready successors, and deferred static spec.tasks when:/namespaces)."}'
    - '{"approved_max_net_loc": 1100, "reason": "Wave 4 implements operational acdd swarm claim|pulse|wait + DomainProvider::swarm_health + semantic @mention/thread_id/seq/wait across acdd-core, acdd-state, CLI, MCP, and formatters with 0 duplicates and 0 lint errors."}'
    - '{"approved_max_net_loc": 1200, "reason": "Wave 4 #897 defect fixes (atomic SwarmClaimReq/handle_swarm_claim_dyn CAS, container-scoped @coordinator routing, settled guard on Pending containers, and nested CLI run_from_cli)."}'
    deferred_findings:
    - '{"summary": "Wave 0 deferred Wave 5 restore items: tests in crates/acdd-state/tests/state_integration/profile.rs, tests/acdd/spec_schemas/{paths.rs,memory.rs}, and tests/acdd/lifecycle_and_state.rs use inline v2 YAML equivalents because skills/acdd/references/acdd-workflow-examples/*.yaml and .acdd/workflows/memory_optimize.yaml are reserved by task:adr-docs-skills-and-examples-coevolution (Wave 5). Wave 5 should restore include_str! / memory_optimize.yaml checks once those files are migrated to agents:/swarm:/save:. Also note crates/acdd-state/src/workflow/when.rs:123 (normalize_optional_when) has dead_tails.unused_public_api warning/error (out of Wave 0 scope, reserved by Wave 3)."}'
    - '{"owner":"wave-3 / wave-5","summary":"Wave 0 review passed (R3); minor non-blocking wording/re-export follow-ups deferred","items":[{"path":"crates/acdd-state/src/validate.rs:665","note":"Update residual ''- tasks:'' text in SpecSchemaInvalid diagnostic to ''swarm:'' container during Wave 3/5."},{"path":"crates/acdd-state/src/workflow/schema.rs:1189","note":"Update residual ''- tasks:'', ''receipt: true'', and ''role: None'' docstrings/comments across schema.rs:1189, ids.rs:417,422, machine/submit/mod.rs:2,960, machine/inputs.rs:398, usecases/dto.rs:209, usecases/run.rs:469 in Wave 5 docs/cleanup."},{"path":"crates/acdd-core/src/lib.rs:22","note":"Add root pub use re-exports for NamespaceRoot, BlackboardRecipient, BlackboardWaitReq, SwarmPulseResp in Waves 3-4 once cross-crate production callers exist (keeping unused_public_api clean)."},{"path":"crates/acdd-state/tests/state_integration/profile.rs","note":"Optional Wave 5 cleanup: switch inline audit/spec_planning/example checks in profile.rs, usecases_e2e.rs, lifecycle_and_state.rs, context/tests.rs, paths.rs, and memory.rs back to direct file/include_str! checks once all remaining workflow examples are migrated."}]}'
    - '{"summary":"Wave 5 deferred items outside task owners/scope","items":["website/pages/{gates_overriding_workflows,gates_workflow_options,gates_workflows_index}.md.in and AGENTS.md:78 are outside AC-005 owners: and still reference roles:/- tasks:/receipt: — reconcile in pre-handoff documentation scan / website_update.","Pre-existing tests/acdd failures observed on unfiltered run: acdd::spec_schemas::items::multi_spec_start_sqlite_v3_and_claim_contract_matrix (asserts schema_version 3 vs live 5) and acdd::cli_worktree_exec::cli_dash_c_worktree_parity_and_env_inheritance — address before run_tests/polish."]}'
  metrics_summary:
    decisions_count: 23
    deferred_findings_count: 3
    failed_traces: 20
    passed_traces: 41
    task_receipts_count: 7
    tasks_cancelled: 2
    tasks_completed: 7
    tasks_total: 9
    total_claims: 91
    total_review_cycles: 4
    total_traces: 67
---

# AC-005: Unified swarm gates, `swarm:` executor, extended `when:`, operational `acdd swarm`, and peer-to-peer blackboard coordination

## Goal & Non-goals

**Goal.** Make `WorkflowDef` (`version: 2`) in `crates/acdd-state` completely uniform for `v0.8.0` (building on [AC-006](AC-006-universal-repository-memory-synthesis.md) universal `spec.<collection>` items and named `paths.*` sets) by replacing special-cased `- tasks:` (`TasksBlock`) machinery with one orthogonal execution model (`mode: linear | parallel` containers plus first-class `swarm:` executor with `over`, `gates`, `max_concurrency`, and lazy `supervisor`), keeping `with:` strictly for `call:`/`check:`, extending native `GateDef.when` predicates, grouping `save:` variants (`save: handoff`), renaming `roles -> agents`, separating operational `acdd swarm claim | pulse | wait` from semantic `acdd blackboard`, and adding `@mention` + zero-token `wait` coordination under [ADR 0003](../../adr/0003-unified-profile-graph-and-state-machine.md) and [ADR 0004](../../adr/0004-domain-provider-spi-and-plugin-tools.md).

**Non-goals.**
- Universal Spec schema parsing, `paths:` resolution, and `spec_deltas` (owned by [AC-006](AC-006-universal-repository-memory-synthesis.md)).
- HTTP/SSE Web UI, Prometheus `/metrics`, or OTLP export (owned by [AC-007](../AC-007-unified-observability-board-otlp-and-metrics.md)).
- Deferred `AgentDef.mode: manual` approvals, claim lease TTLs, SQLite `timers`, `acdd tick`, `inbox`, or `outbox` (owned by [AC-008](../AC-008-always-on-reactive-triggers-and-deferred-approvals.md)).
- Authenticated network/IPC ingress, multi-project hub, or Streamable HTTP MCP (owned by [AC-009](../AC-009-authenticated-ingress-interactive-webui-and-http-mcp.md)).
- Adding new `Cargo.toml` dependencies or violating `INV-CORE-LEAF` / `INV-STATE-NO-INDEX`.

## Agreed contracts

### 1. Unified 5-milestone system architecture (`AC-006` → `AC-005` → `AC-007` + `AC-008` → `AC-009`)

1. **[AC-006](AC-006-universal-repository-memory-synthesis.md)** (`v0.8.0`): Universal `specs:` schemas (`spec.<collection>`), named `paths.*` sets, `spec_deltas`, and `memory` Specs.
2. **`AC-005`** (`v0.8.0`, this milestone): First-class `swarm:` gate executor, `mode: linear | parallel` containers, extended `when:`, `agents:` + grouped `save: handoff`, lock-free `save: none` CAS, operational `acdd swarm`, and `@mention` + zero-token `wait`.
3. **[AC-007](../AC-007-unified-observability-board-otlp-and-metrics.md)**: `acdd mcp` split and single-workspace read-only `acdd serve` (Live Gate Board, Architecture Map, Specs/Roadmap/Docs, task-scoped Diff, Prometheus, OTLP).
4. **[AC-008](../AC-008-always-on-reactive-triggers-and-deferred-approvals.md)**: Zero-daemon reactive core (`AgentDef.mode: manual`, lease TTLs, `timers`, `acdd tick`, `inbox`, `outbox`, secret scrubbing).
5. **[AC-009](../AC-009-authenticated-ingress-interactive-webui-and-http-mcp.md)**: `ADR-0013` security layer, multi-project folder registry, `.acdd/acdd.sock`, `--interactive`, `--incoming`, `acdd mcp --http`, and `acdd up`.

### 2. Core engine contracts in `AC-005` (Operator-Approved Variant A)

- **First-class `swarm:` executor, `GateMode` (`linear | parallel`), & hierarchical cursors**: Plain `gates:` containers run `linear` (default sequential) or `mode: parallel` (simultaneous heterogeneous `gates[]` up to `max_concurrency` joining at one consolidated rejection barrier). Dynamic sharding uses first-class `swarm: { over, gates, max_concurrency, supervisor? }` alongside `command:` and `agent:`. Cursors follow uniform `<container>[<item_id>].<gate>` form (`poll[telegram]`, `implement[core-cleanup].build`).
- **Multi-source `swarm.over` & extended `GateDef.when`**:
  - `swarm.over` evaluates left-to-right across `spec.<field>`, `input.<field>`, `<gate_id>.<field>`, `{ count: N }`, or `{ items, args }` to the first non-empty collection and binds typed payloads into `ClaimResp.inputs`. `GateDef.with` remains strictly for `call:`/`check:` parameters.
  - `when:` lifts the root-gate ban and evaluates pure boolean expressions (`!`, `&`, `+`, `|`, parentheses) over `tags`, `spec.*`, `input.*`, `<gate_id>.*`, `item.*`, `event.*`, and `diff.*`.
- **Agents & grouped `save:` variants**:
  - `roles:` / `role:` rename to `agents:` / `agent:` (adding built-in `coordinator: { mode: inline }`).
  - Mutually exclusive `save:` variants (`none | readonly | snapshot | commit | handoff: { archive, prune, commit_scope, immutable, scope_mode?: lazy|strict|off, repack?: none|linear|by_task|last|squash, report? }`). `save: handoff` integrates only mutating worktrees, stamps `Acdd-Integrated` trailers, absorbs pre-handoff `polish` cleanly under `scope_mode: lazy`, and supports fail-closed worktree-only repacking.
- **Lock-free non-mutating CAS vs. mutating isolation**: `save: none` executes concurrently under SQLite `BEGIN IMMEDIATE` CAS with zero `repo.lock` or Git tree snapshot; `save != none` enforces disjoint `scope` globs (`TASK_SCOPE_CONFLICT`) or isolated worktrees merged via `git_ops/integrate.rs`.
- **Operational `acdd swarm`, lazy `swarm.supervisor`, `GateDef.coordinator`, and SQLite `v3 -> v4` blackboard `wait`**:
  - Operational `acdd swarm claim | pulse | wait` provides `< 5 ms` read-only `pulse`, mandatory `--timeout`, and optional `DomainProvider::swarm_health` hooks, keeping semantic `acdd blackboard` strictly for knowledge messages (`decisions`, `findings`, `blockers`, `notes`).
  - `swarm.supervisor: { agent, wake_on, interval_seconds?, max_interventions? }` consumes `0` tokens when shards progress cleanly and closes automatically on `settled`.
  - Any container may declare `coordinator: <agent>` bound to `thread_id = <container_cursor>`; `@coordinator` resolves `O(depth)` to the nearest enclosing coordinator.
  - SQLite `v3 -> v4` migration (`apply_v4`, bumping `CURRENT_SCHEMA_VERSION = 4` on top of live `apply_v3` in `migrations.rs`) adds blackboard `@mentions`, `thread_id`, and monotonic `seq` plus `gate_nodes` reuse telemetry (`last_session_id`, `reuse_count`, `last_context_tokens`).

### 3. Concise workflow YAML examples (`.acdd/workflows/*.yaml`)

```yaml
# Example 1: Task-driven code milestone (swarm.over: spec.tasks | blueprint.tasks + save: handoff)
version: 2
agents:
  coordinator: { mode: inline }
  architect:   { mode: subagent, reuse: { policy: on_reject, max_reuses: 1, max_context_tokens: 100000 } }
  builder:     { mode: subagent, reuse: { policy: on_reject, max_reuses: 1, max_context_tokens: 100000 } }
  reviewer:    { mode: subagent, reuse: never }
gates:
  - id: blueprint
    agent: architect
    when: "!spec.tasks"
    pass: implement
  - id: implement
    when: "!docs"
    save: none
    swarm:
      over: spec.tasks | blueprint.tasks
      max_concurrency: 4
      gates:
        - { id: build,   agent: builder,  proof: command, save: snapshot, pass: review }
        - { id: review,  agent: reviewer, proof: review,  save: readonly, independent_from: [build], pass: deliver, fail: build }
        - { id: deliver, agent: builder,  save: commit }
    pass: verify
  - id: verify
    agent: builder
    save: readonly
    pass: handoff
  - id: handoff
    agent: coordinator
    need: [verify]
    scope: [specs.memories]
    save:
      handoff: { archive: true, prune: true, commit_scope: true, scope_mode: lazy, repack: last }
```

```yaml
# Example 2: 10-channel reactive monitor (swarm.over: input.channels -> swarm.over: poll.items)
version: 2
agents:
  watcher:   { mode: subagent }
  triager:   { mode: subagent }
  publisher: { mode: subagent }
gates:
  - id: poll
    agent: watcher
    save: none
    swarm:
      over: input.channels
      max_concurrency: 10
    pass: triage
  - id: triage
    agent: triager
    when: "item.is_new & !item.muted"
    context: [specs.memories]
    save: none
    swarm:
      over: poll.items
    pass: review
  - id: review
    mode: parallel
    gates:
      - { id: dedup_check,  agent: triager, save: none }
      - { id: policy_check, agent: triager, save: none }
    pass: publish
  - id: publish
    agent: publisher
    save:
      handoff: { archive: false, prune: true, commit_scope: true }
```

## Consumer & execution path map

| Surface | Canonical owner | Live consumers updated | Fail-closed rejection | Deferred destination |
|---|---|---|---|---|
| `GateMode`, `SwarmDef`, `agents:`, grouped `save: handoff`, SQLite `v4 -> v5` | `crates/acdd-core/src/` + `crates/acdd-state/src/workflow/` + `store/sqlite/migrations.rs` | All 3 embedded workflows (`base`, `code`, `documentation`), `.acdd/workflows/default.yaml`, `.acdd/workflows/hotfix.yaml`, `machine/{inputs,graph}.rs`, `usecases/`, `runner/spawner.rs`, `tests/commitment_integrity/state_boundaries.rs`, `tests/acdd/` | Legacy `- tasks:` or `roles:`/`role:` (`ACDD_WORKFLOW_SCHEMA_INVALID`); non-worktree `repack` (`ExternalGitDrift` / `ACDD_WORKFLOW_SCHEMA_INVALID`) | `AC-007` Web UI DAG renderer; `AC-008` `v5 -> v6` migration |
| Parallel barrier, lock-free CAS & mutating worktree isolation | `crates/acdd-state/src/machine/` + `runner/waves.rs` + `git_ops/` | `usecases/commands/claim.rs`, `usecases/submit/`, `usecases/run.rs` | Overlapping `save != none` scope without worktree (`TASK_SCOPE_CONFLICT`); stale CAS (`BACKEND_CONFLICT`) | `AC-008` `inbox` dispatch into concurrent CAS swarm |
| `swarm.over` coalescing, lazy `supervisor`, & extended `when:` | `crates/acdd-state/src/workflow/{when,validate}.rs` + `usecases/` + `context/` | `ClaimResp.inputs` rendering in `context/markdown.rs` and `src/format/` | Invalid predicate syntax or unknown namespace (`ACDD_WORKFLOW_SCHEMA_INVALID`) | — |
| Operational `acdd swarm` & peer `@mention` routing, `thread_id`, `wait`, `GateDef.coordinator` | `crates/acdd-state/src/store/` + `src/cli/` + `src/mcp/` | `src/cli/dispatch_state.rs`, `src/mcp/tools/state_tools.rs`, `docs/`, `skills/acdd/` | Invalid recipient/cursor or non-existent thread (`ACDD_WORKFLOW_SCHEMA_INVALID`) | `AC-008` cold `session_id` wake-on-mention via `inbox`; `AC-007` SSE thread streaming |

## Operational bounds & failure recovery

- **SQLite migration continuity**: Prior to `AC-005`, `crates/acdd-state/src/store/sqlite/migrations.rs` shipped the Wave 1 `v3 -> v4` baseline (`apply_v4`, `CURRENT_SCHEMA_VERSION = 4`); `AC-005` adds idempotent `apply_v5` (`v4 -> v5`, `CURRENT_SCHEMA_VERSION = 5`) as the live runtime and verification contract without rewriting `v1`/`v2`/`v3`/`v4` steps.
- **Zero busy-polling & bounded `wait`**: Blocking `acdd swarm wait` / `acdd_blackboard(action: "wait")` wakes on SQLite commit/notify or bounded polling with mandatory `--timeout` ceiling; `acdd swarm pulse` is `< 5 ms` read-only; `save: none` shards never acquire `.git/acdd/repo.lock`.
- **Fail-closed Git `repack` & `handoff`**: `repack` executes strictly inside isolated worktrees (refusing dirty/main primary checkouts without `--allow-main`) and preserves tree equivalence (`T_final`) or aborts cleanly without history corruption. When `save: handoff` archives a spec (`archive_spec_with_git`), it MUST atomically rewrite outgoing relative links inside the archived spec (`foo.md` → `../foo.md`, `../...` → `../../...`) and incoming milestone links in `ROADMAP.md` / active `docs/milestones/*.md` in the same handoff commit, and fail closed if post-archive `docs check` detects any broken links.

## Tasks in this milestone

### task: swarm-contract-and-schema-freeze

```yaml
task_ref: swarm-contract-and-schema-freeze
target: Freeze GateMode, SwarmDef, SwarmSupervisorDef, AgentReusePolicy, WithSource, NamespaceRoot, BlackboardRecipient, BlackboardWaitReq, and SwarmPulseResp DTOs in acdd-core; replace TasksBlock (- tasks:), roles/role, and SavePolicy+receipt in WorkflowDef v2 and all embedded/repo profiles; update all breaking callers across machine/usecases/runner/tests; and pre-register tests/acdd/swarm.rs
scope:
- docs/milestones/AC-005-unified-swarm-gates-and-peer-board-coordination.md
- .acdd/workflows/default.yaml
- .acdd/workflows/hotfix.yaml
- .acdd/workflows/memory_optimize.yaml
- .acdd/workflows/website_update.yaml
- crates/acdd-core/src/
- crates/acdd-state/src/workflow/schema.rs
- crates/acdd-state/src/workflow/inherit.rs
- crates/acdd-state/src/workflow/validate.rs
- crates/acdd-state/src/workflow/when.rs
- crates/acdd-state/src/workflow/mod.rs
- crates/acdd-state/src/workflow/embedded/
- crates/acdd-state/src/harness.rs
- crates/acdd-state/src/machine/mod.rs
- crates/acdd-state/src/machine/inputs.rs
- crates/acdd-state/src/machine/graph.rs
- crates/acdd-state/src/machine/submit/mod.rs
- crates/acdd-state/src/machine/verify.rs
- crates/acdd-state/src/usecases/lifecycle/specs.rs
- crates/acdd-state/src/usecases/lifecycle/runs.rs
- crates/acdd-state/src/usecases/lifecycle/workspace.rs
- crates/acdd-state/src/usecases/queries.rs
- crates/acdd-state/src/usecases/run.rs
- crates/acdd-state/src/usecases/submit/mod.rs
- crates/acdd-state/src/usecases/submit/post_save.rs
- crates/acdd-state/src/usecases/submit/archive.rs
- crates/acdd-state/src/usecases/submit/budget.rs
- crates/acdd-state/src/usecases/submit/freshness.rs
- crates/acdd-state/src/usecases/tests.rs
- crates/acdd-state/src/runner/spawner.rs
- crates/acdd-state/src/context/mod.rs
- crates/acdd-state/src/context/budget.rs
- crates/acdd-state/src/context/tiers.rs
- crates/acdd-state/src/context/tests.rs
- crates/acdd-state/src/usecases/commands/start.rs
- crates/acdd-state/src/validate.rs
- crates/acdd-state/tests/
- src/state_bridge/mod.rs
- src/format/lifecycle.rs
- skills/acdd/references/acdd-workflow-examples/audit.yaml
- skills/acdd/references/acdd-workflow-examples/spec_planning.yaml
- tests/commitment_integrity/state_boundaries.rs
- tests/acdd/mod.rs
- tests/acdd/swarm.rs
- tests/acdd/claim_knapsack_and_sql_callers.rs
- tests/acdd/runner_and_waves.rs
- tests/acdd/profiles_and_inheritance.rs
- tests/acdd/fixtures_matrix.rs
- tests/acdd/live_edit_cli_and_context.rs
- tests/acdd/submit_blackboard_hints.rs
- tests/acdd/verification_and_git.rs
- tests/acdd/lint_gate_and_docs_profile.rs
- tests/acdd/cli_worktree_exec.rs
- tests/acdd/lifecycle_and_state.rs
- tests/acdd/blackboard.rs
- tests/acdd/spec_schemas/paths.rs
- tests/acdd/spec_schemas/memory.rs
- tests/acdd/spec_schemas/items.rs
- tests/acdd/spec_schemas/deltas.rs
- tests/acdd/spec_schemas/acceptance.rs
- tests/acdd/fixtures/
- tests/mcp/harness.rs
- tests/mcp/harness_contract.rs
- tests/mcp/test_read.rs
- tests/mcp/context/checkpoints_and_serialization.rs
- tests/mcp/context/sibling_worktrees.rs
- tests/mcp/freshness/manifest_freshness.rs
- tests/mcp/tool_evolution/mcp_boundaries/sql_and_analyze.rs
- tests/mcp/tool_evolution/mcp_boundaries/tasks_and_workspace.rs
extended_scope:
- path: tests/acdd/fixtures_matrix.rs
  reason: Update inline v2 workflow YAML in fixtures_matrix.rs
- path: tests/acdd/live_edit_cli_and_context.rs
  reason: Update inline v2 workflow YAML fixtures
- path: tests/acdd/submit_blackboard_hints.rs
  reason: Update inline v2 workflow YAML fixtures
- path: tests/acdd/verification_and_git.rs
  reason: Update inline v2 workflow YAML fixtures
- path: tests/acdd/lint_gate_and_docs_profile.rs
  reason: Update inline v2 workflow YAML fixtures
- path: tests/acdd/cli_worktree_exec.rs
  reason: Update inline v2 workflow YAML fixtures
- path: tests/acdd/spec_schemas/memory.rs
  reason: Update inline v2 workflow YAML fixtures
- path: tests/acdd/spec_schemas/items.rs
  reason: Update inline v2 workflow YAML fixtures
- path: tests/acdd/spec_schemas/deltas.rs
  reason: Update inline v2 workflow YAML fixtures
- path: tests/acdd/spec_schemas/acceptance.rs
  reason: Update inline v2 workflow YAML fixtures
- path: tests/acdd/lifecycle_and_state.rs
  reason: Update inline v2 workflow YAML fixtures
- path: tests/acdd/blackboard.rs
  reason: Update inline v2 workflow YAML fixtures
- path: crates/acdd-state/tests/state_integration/usecases_queries_lifecycle.rs
  reason: Update inline v2 workflow YAML in state_integration test files for Wave 0 breaking schema change (roles/tasks/save)
- path: crates/acdd-state/tests/state_integration/roadmap_query_waves.rs
  reason: Update inline v2 workflow YAML in state_integration test files for Wave 0 breaking schema change (roles/tasks/save)
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: core-swarm-and-blackboard-dtos
  title: Add pure GateMode (linear|parallel), SwarmDef, SwarmSupervisorDef, AgentReusePolicy (never|on_reject|always|{ policy, max_reuses, max_context_tokens }), WithSource, NamespaceRoot, BlackboardRecipient, BlackboardWaitReq, and SwarmPulseResp DTOs in acdd-core
  status: completed
  evidence: Added GateMode, SwarmDef, SwarmSupervisorDef, AgentReusePolicy, WithSource, NamespaceRoot, BlackboardRecipient, BlackboardWaitReq, SwarmPulseResp in crates/acdd-core/src/swarm.rs; acdd-core --lib 49/49 passed
- subtask_ref: replace-tasks-block-and-save-variants
  title: 'Remove TasksBlock (- tasks:) from GateDef and embedded profiles in favor of swarm: executor and mode: linear|parallel, add optional GateDef.coordinator, rename roles/role -> agents/agent (adding coordinator inline agent and structured reuse policy), group SavePolicy/receipt into mutually exclusive save variants including save: handoff, lift root-gate when: restriction, and update all breaking workflow callers'
  status: completed
  evidence: 'Replaced TasksBlock, roles/role, and SavePolicy+receipt across WorkflowDef v2, machine/, harness.rs, usecases/, state_bridge/, and format/; lifted root-gate when: ban and unified gate_closes_container'
- subtask_ref: replace-tasks-block-and-sqlite-v3
  title: 'Remove TasksBlock (- tasks:) from GateDef and embedded profiles in favor of mode/with/when/max_concurrency, add optional GateDef.coordinator, rename roles/role -> agents/agent (adding coordinator inline agent and structured reuse policy), group SavePolicy/receipt into mutually exclusive save variants including save: handoff, lift root-gate when: restriction, and add SQLite v2->v3 migration for blackboard @mentions/thread_id/seq plus gate_nodes last_session_id/reuse_count/last_context_tokens'
  status: cancelled
  evidence: Superseded by operator-approved Variant A and Wave 0-1 split (#835)
- subtask_ref: align-acdd-profile-and-handoff-scope
  title: 'Update .acdd/workflows/default.yaml, .acdd/workflows/hotfix.yaml, embedded workflows, and state_boundaries.rs to agents:/agent: + grouped save: handoff; simplify verify_tasks_integrated / archive_spec_with_git via scope_mode (lazy | strict | off) + Acdd-Integrated trailers + non-blocking pre-handoff polish + automatic post-archive relative link rewriting (archived spec + ROADMAP.md + active docs/milestones/*.md) with post-archive docs check invariant + fail-closed worktree repack modes (none | linear | by_task | last | squash)'
  status: cancelled
  evidence: Superseded by operator-approved Variant A and Wave 0-1 split (#835)
- subtask_ref: align-profiles-and-register-swarm-tests
  title: Update .acdd/workflows/default.yaml, .acdd/workflows/hotfix.yaml, embedded workflows, state_boundaries.rs, and tests/acdd/swarm.rs with compiling schema seam matrices
  status: completed
  evidence: Migrated embedded/repo workflows, tests/acdd/swarm.rs, tests/mcp/ (172/172), state_integration (56/56), and commitment_integrity (11/11); acdd validate 20/20 passed
- subtask_ref: swarm-seam-registration
  title: Register tests/acdd/swarm.rs in tests/acdd/mod.rs with compiling schema and migration seam matrices
  status: cancelled
  evidence: Superseded by operator-approved Variant A and Wave 0-1 split (#835)
receipt:
  run_id: AC-005-unified-swarm-20261205232733-1968170-1
  node_cursor: root:swarm-contract-and-schema-freeze.deliver
  gate_id: deliver
  worker_id: reviewer-w0-pro-3
  claim_revision: 1
  contract_revision: 14
  candidate_tree: 4cfc86acb82e578a7f54f34adda999ddb472e8c3
  committed_oid: 576e8436eac1560c542311e6ad8db3b0490b6975
  accepted_at: 2026-12-06T03:24:26.117Z
  rollup:
    verified_invariants:
      applicable: []
      verified:
      - INV-CORE-LEAF
      - INV-STATE-NO-INDEX
      - INV-STATE-BRIDGE-BOUNDARY
      - INV-STATE-PURE-MACHINE
      - INV-STATE-SQLITE-CONFINED
      - INV-SINGLE-OWNER
      - INV-GIT-SINGLE-OWNER
      - INV-NO-DEAD-CODE-SHIMS
    review_summary: 'Wave 0 delivered: froze Variant A swarm/blackboard DTOs in acdd-core, completed WorkflowDef v2 cutover (agents/agent, swarm: executor, mutually exclusive SavePolicy variants including Handoff, root-gate when: lift, canonical gate_closes_container), migrated embedded/repo workflows and callers, and registered tests/acdd/swarm.rs with all workspace Clippy, lint, docs, validate, and test suites passing.'
```

- **Wave**: `0` | **Budget**: `~500` net LOC.
- **Seam & mutation proof (`AC-1`)**: `tests/acdd/swarm.rs` + `tests/commitment_integrity` prove all 3 embedded workflows and `.acdd/workflows/default.yaml` parse under `agents:`, `swarm:`, and grouped `save: handoff`, and supplying legacy `- tasks:` or `roles:` fails closed with `ACDD_WORKFLOW_SCHEMA_INVALID`.

### task: sqlite-v4-and-handoff-repack

```yaml
task_ref: sqlite-v4-and-handoff-repack
target: 'Add idempotent SQLite v3->v4 migration (apply_v4, CURRENT_SCHEMA_VERSION = 4) and implement save: handoff scope_mode, Acdd-Integrated trailers, post-archive relative link rewriting + docs check, and fail-closed worktree-only repack'
scope:
- crates/acdd-state/src/store/sqlite/migrations.rs
- crates/acdd-state/src/store/sqlite/schema.rs
- crates/acdd-state/src/git_ops/integrate.rs
- crates/acdd-state/src/git_ops/commit.rs
- crates/acdd-state/src/usecases/submit/mod.rs
- crates/acdd-state/src/usecases/submit/post_save.rs
- tests/acdd/swarm.rs
depends_on:
- swarm-contract-and-schema-freeze
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: sqlite-v3-to-v4-migration
  title: Add idempotent apply_v4 (CURRENT_SCHEMA_VERSION = 4) for blackboard @mentions/thread_id/seq plus gate_nodes last_session_id/reuse_count/last_context_tokens without rewriting v1-v3
  status: completed
  evidence: Added idempotent apply_v4 and bumped CURRENT_SCHEMA_VERSION=4 in schema.rs/migrations.rs; verified v3->v4 migration and idempotent reopen in tests/acdd/swarm.rs
- subtask_ref: handoff-scope-link-rewrite-and-repack
  title: Simplify verify_tasks_integrated / archive_spec_with_git via scope_mode (lazy | strict | off) + Acdd-Integrated trailers + non-blocking pre-handoff polish + automatic post-archive relative link rewriting (archived spec + ROADMAP.md + active docs/milestones/*.md) with post-archive docs check invariant + fail-closed worktree repack modes (none | linear | by_task | last | squash)
  status: completed
  evidence: Implemented verify_tasks_integrated_with_mode (lazy|strict|off), repack_run_worktree (none|linear|by_task|last|squash), and archive_spec_with_git link rewriting + post-archive docs check, wired into usecases/submit/{mod,post_save}.rs and verified via tests/acdd/swarm.rs + acdd_verify
receipt:
  run_id: AC-005-unified-swarm-20261205232733-1968170-1
  node_cursor: root:sqlite-v4-and-handoff-repack.deliver
  gate_id: deliver
  worker_id: reviewer-w1-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 7fd1010a892391d3570d8a2886f0af1705cd0f8c
  committed_oid: 0733ce38cba82e57e26d43c0e271b71b85e3e315
  accepted_at: 2026-12-06T03:41:22.055Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    review_summary: Deliver Wave 1 sqlite-v4-and-handoff-repack after independent review pass.
```

- **Wave**: `1` | **Budget**: `~400` net LOC.
- **Seam & mutation proof (`AC-1`, `AC-5`)**: `tests/acdd/swarm.rs` proves SQLite upgrades cleanly `v3 -> v4` idempotently, pre-handoff `polish` commits absorb without `TASK_NOT_INTEGRATED`, post-archive links rewrite atomically, and non-worktree `repack` fails closed.

### task: parallel-barrier-and-lockfree-cas

```yaml
task_ref: parallel-barrier-and-lockfree-cas
target: 'Implement GateDef.mode: linear | parallel simultaneous child admission up to max_concurrency, AgentReusePolicy telemetry & session reset, consolidated barrier rejection, lock-free save: none SQLite CAS, and disjoint-scope or worktree isolation for save != none'
scope:
- crates/acdd-state/src/types.rs
- crates/acdd-state/src/harness.rs
- crates/acdd-state/src/machine/
- crates/acdd-state/src/store/sqlite/
- crates/acdd-state/src/context/
- crates/acdd-state/src/runner/waves.rs
- crates/acdd-state/src/runner/spawner.rs
- crates/acdd-state/src/usecases/commands/claim.rs
- crates/acdd-state/src/usecases/archive_notes.rs
- crates/acdd-state/src/usecases/verify.rs
- crates/acdd-state/src/usecases/run.rs
- crates/acdd-state/src/usecases/submit/
- crates/acdd-state/src/git_ops/
- src/state_bridge/docs_domain/tests.rs
- tests/acdd/swarm.rs
extended_scope:
- path: tests/acdd/claim_knapsack_and_sql_callers.rs
  reason: Update GateNodeRecord struct literals in existing tests for v4 telemetry fields
- path: tests/acdd/spec_schemas/paths.rs
  reason: Update GateNodeRecord struct literals in existing tests for v4 telemetry fields
- path: crates/acdd-state/tests/state_integration/common.rs
  reason: Update GateNodeRecord struct literals in existing tests for v4 telemetry fields
- path: crates/acdd-state/tests/state_integration/machine/reopen_sync.rs
  reason: Update GateNodeRecord struct literals in existing tests for v4 telemetry fields
- path: crates/acdd-state/tests/state_integration/validate.rs
  reason: Update GateNodeRecord struct literals in existing tests for v4 telemetry fields
depends_on:
- sqlite-v4-and-handoff-repack
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: parallel-claim-and-barrier-join
  title: 'Expose all admitted child gates up to max_concurrency in acdd_state(next) under mode: parallel, support atomic worker self-claim of explicit or next unclaimed ready shards under SQLite CAS, enforce AgentReusePolicy (parsing optional runner JSON usage.input_tokens -> last_context_tokens, resetting session_id when reuse_count >= max_reuses or last_context_tokens > max_context_tokens, surfacing session_action fresh|reuse + reason in dispatch/ClaimResp, and falling back to max_reuses when token telemetry is absent), and join branches at container barrier with consolidated rejection_findings'
  status: completed
  evidence: Implemented GateMode::Parallel simultaneous child admission up to max_concurrency, sliding-window promotion, consolidated barrier rejection in machine/submit/{mod,parallel,reject}.rs, and AgentReusePolicy + usage.input_tokens evaluator in runner/waves.rs + usecases/commands/claim.rs; verified by tests/acdd/swarm.rs and acdd_verify.
- subtask_ref: lockfree-save-none-and-disjoint-git
  title: 'Gate repo.lock and Git TreeOid snapshots strictly on save != none while running save: none branches lock-free under SQLite CAS, and enforce disjoint scope globs (TASK_SCOPE_CONFLICT) or isolated worktree integration via git_ops/integrate.rs'
  status: completed
  evidence: Implemented lock-free save:none SQLite BEGIN IMMEDIATE CAS bypassing repo.lock and Git TreeOid snapshots in usecases/commands/claim.rs and usecases/submit/mod.rs, plus TASK_SCOPE_CONFLICT enforcement on overlapping save!=none parallel branches in machine/claim.rs; verified by tests/acdd/swarm.rs.
- subtask_ref: mutating-parallel-worktree-integration
  title: Enforce disjoint scope globs (failing closed with TASK_SCOPE_CONFLICT) or isolate concurrent save != none branches into worktrees merged via git_ops/integrate.rs
  status: completed
  evidence: Enforced disjoint scope globs (TASK_SCOPE_CONFLICT) or distinct worktree isolation for concurrent save!=none branches in machine/claim.rs; verified by tests/acdd/swarm.rs::parallel_save_non_none_overlapping_scope_conflicts_while_disjoint_succeeds.
receipt:
  run_id: AC-005-unified-swarm-20261205232733-1968170-1
  node_cursor: root:parallel-barrier-and-lockfree-cas.deliver
  gate_id: deliver
  worker_id: reviewer-w2-pro-7
  claim_revision: 1
  contract_revision: 2
  candidate_tree: fea6073f5c6f37ef40d6f585c476102234fb4274
  committed_oid: cd1d930c0dae45ddc31af4bee2a6e03cfb2decaf
  accepted_at: 2026-12-06T05:59:37.077Z
  rollup:
    verified_invariants:
      applicable: []
      verified:
      - INV-CORE-LEAF
      - INV-STATE-NO-INDEX
      - INV-STATE-BRIDGE-BOUNDARY
      - INV-STATE-PURE-MACHINE
      - INV-STATE-SQLITE-CONFINED
      - INV-SINGLE-OWNER
      - INV-GIT-SINGLE-OWNER
      - INV-NO-DEAD-CODE-SHIMS
      - INV-LOCKFREE-NON-MUTATING-SWARM
      - INV-DISJOINT-MUTATING-PARALLELISM
      - INV-BOUNDED-SWARM-BARRIER
      - INV-GROUPED-SAVE-AND-AGENT-SCHEMA
    review_summary: Delivered Wave 2 parallel-barrier-and-lockfree-cas after independent review R7 pass (tests/acdd/swarm 15/15, acdd-state 75/75, acdd-core 49/49, contextunity-acdd 43/43, commitment_integrity 11/11, clippy 0 warnings, acdd lint 0 errors).
```

- **Wave**: `2` | **Budget**: `~900` net LOC (per coordinator approval `#849`).
- **Seam & mutation proof (`AC-4`)**: `tests/acdd/swarm.rs` proves concurrent `save: none` claims succeed while holding an external `.git/acdd/repo.lock`, overlapping `save != none` branches reject with `TASK_SCOPE_CONFLICT`, and two rejecting parallel branches merge into one consolidated `rejection_findings` batch.

### task: swarm-executor-coalescing-and-when

```yaml
task_ref: swarm-executor-coalescing-and-when
target: 'Implement first-class swarm: executor (swarm.over multi-source coalescing, dynamic shards with uniform cursors, topological depends_on waves, lazy swarm.supervisor), extended boolean when: predicates, and ClaimResp.inputs propagation while keeping GateDef.with strictly for call:/check:'
scope:
- crates/acdd-state/src/types.rs
- crates/acdd-state/src/workflow/when.rs
- crates/acdd-state/src/workflow/validate.rs
- crates/acdd-state/src/machine/
- crates/acdd-state/src/store/mod.rs
- crates/acdd-state/src/store/memory.rs
- crates/acdd-state/src/store/traits.rs
- crates/acdd-state/src/store/sqlite/
- crates/acdd-state/src/usecases/
- crates/acdd-state/src/context/
- src/cli/dispatch_state.rs
- src/mcp/tools/state_tools.rs
- src/state_bridge/mod.rs
- src/state_bridge/docs_domain/tests.rs
- tests/acdd/swarm.rs
extended_scope:
- path: tests/acdd/claim_knapsack_and_sql_callers.rs
  reason: 'Update GateContextAssembler::assemble call sites after removing phantom_tested wrapper assemble_with_inputs per #869/#870'
- path: tests/acdd/spec_schemas/paths.rs
  reason: 'Update GateContextAssembler::assemble call sites after removing phantom_tested wrapper assemble_with_inputs per #869/#870'
- path: crates/acdd-state/src/validate.rs
  reason: auto:lazy_scope
depends_on:
- parallel-barrier-and-lockfree-cas
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: swarm-over-coalescing-and-supervisor
  title: 'Evaluate single refs, pipe chains, YAML lists, { count: N }, and { items, args } in swarm.over left-to-right across spec.*, input.*, and flattened <gate_id>.* shard proofs, materialize deterministic shards with lazy swarm.supervisor (0 tokens when healthy, auto-close on settled), and keep GateDef.with strictly for call:/check:'
  status: completed
  evidence: Moved swarm.over left-to-right coalescing, deterministic shard materialization, and lazy swarm.supervisor (including Reject wakeups + persistent supervisor_interventions) into pure crates/acdd-state/src/machine/swarm.rs with closed validate.rs checks; verified by tests/acdd/swarm.rs (17/17) and acdd-state (75/75)
- subtask_ref: extended-when-and-dynamic-swarm-waves
  title: 'Extend native when: evaluator over tags, spec.*, input.*, <gate_id>.*, item.*, event.*, diff.* across root/container/shard gates and schedule swarm topological depends_on waves with ClaimResp.inputs propagation'
  status: completed
  evidence: 'Moved unified WhenExpr evaluation (tags, spec.*, input.*, <gate_id>.*, item.*, event.*, diff.*), max_concurrency sliding-window promotion, container closure + pass: transitions, SQLite v5 swarm_inputs persistence, StartReq.inputs/event, and ClaimResp.inputs into pure machine/ + store/sqlite/ + context/; verified by tests/acdd/swarm.rs (17/17) and acdd_verify exit 0'
receipt:
  run_id: AC-005-unified-swarm-20261205232733-1968170-1
  node_cursor: root:swarm-executor-coalescing-and-when.deliver
  gate_id: deliver
  worker_id: reviewer-w3-pro-9
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 99cdcebf6336f0eb90b81736727981781c2f2044
  committed_oid: ab89ab42f8a8713c141933bc1605513d9f869da6
  accepted_at: 2026-12-06T09:25:30.406Z
  rollup:
    verified_invariants:
      applicable: []
      verified:
      - INV-SINGLE-OWNER
      - INV-RUN-SCOPED-SPEC-SSOT
      - INV-SWARM-OVER-AND-WITH
      - INV-EXTENDED-WHEN
      - INV-BOUNDED-SWARM-BARRIER
    review_summary: Deliver Wave 3 swarm-executor-coalescing-and-when after independent R9 review pass (tests/acdd/swarm 19/19, acdd-state 75/75, commitment_integrity 11/11, clippy 0 warnings, acdd lint 0 errors, net prod LOC ~3141 <= 3200).
```

- **Wave**: `3` | **Budget**: `~950` net LOC.
- **Seam & mutation proof (`AC-2`, `AC-3`)**: `tests/acdd/swarm.rs` proves `swarm.over: spec.tasks | blueprint.tasks` falls back deterministically when `spec.tasks` is empty, `when: "item.is_new & !item.muted"` filters shards, and an unknown `when:` namespace fails validation with `ACDD_WORKFLOW_SCHEMA_INVALID`.

### task: swarm-ops-and-peer-blackboard

```yaml
task_ref: swarm-ops-and-peer-blackboard
target: 'Implement operational acdd swarm claim | pulse | wait (< 5 ms read-only pulse, mandatory --timeout, optional DomainProvider::swarm_health) and semantic @mention recipient routing, thread_id filtering, monotonic seq, and zero-token acdd_blackboard wait (mentions_only: true default)'
scope:
- crates/acdd-core/src/lib.rs
- crates/acdd-core/src/ports.rs
- crates/acdd-state/src/types.rs
- crates/acdd-state/src/harness.rs
- crates/acdd-state/src/context/tests.rs
- crates/acdd-state/src/machine/swarm/transitions.rs
- crates/acdd-state/src/store/
- crates/acdd-state/src/usecases/
- src/cli/
- src/mcp/
- src/format/
- tests/acdd/swarm.rs
- tests/acdd/claim_knapsack_and_sql_callers.rs
extended_scope:
- path: crates/acdd-core/src/lib.rs
  reason: Re-export NamespaceRoot, BlackboardRecipient, BlackboardWaitReq, SwarmPulseResp (#845)
- path: crates/acdd-core/src/ports.rs
  reason: Add optional DomainProvider::swarm_health hook for acdd swarm pulse
- path: crates/acdd-state/tests/state_integration/machine/submit.rs
  reason: Update BlackboardRecord test literals for v4 mentions/thread_id/seq fields
- path: tests/mcp/harness_contract.rs
  reason: Update static MCP tool count 17 -> 18 for acdd_swarm
- path: tests/mcp/lint_surface.rs
  reason: Update static MCP tool count 17 -> 18 for acdd_swarm
- path: tests/mcp/tool_evolution/mcp_boundaries/sql_and_analyze.rs
  reason: Update static MCP tool count 17 -> 18 for acdd_swarm
- path: tests/acdd/submit_blackboard_hints.rs
  reason: Update blackboard action hint expectation for wait
depends_on:
- swarm-executor-coalescing-and-when
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: operational-swarm-claim-pulse-wait
  title: Add acdd swarm claim | pulse | wait CLI/MCP surface with < 5 ms read-only pulse, mandatory --timeout ceiling, and optional DomainProvider::swarm_health hooks
  status: completed
  evidence: Implemented acdd swarm claim|pulse|wait (CLI + acdd_state swarm_claim|swarm_pulse|swarm_wait MCP), DomainProvider::swarm_health, read-only <5ms pulse, and mandatory timeout ceiling; verified in tests/acdd/swarm.rs::operational_swarm_claim_pulse_wait_and_health_hook_matrix and tests/mcp.
- subtask_ref: mention-routing-and-blackboard-wait
  title: Implement @mention recipient indexing (including relative @coordinator -> nearest enclosing GateDef.coordinator and @<container_cursor> scoping), thread_id queries, container completion sentinel, and zero-token acdd_blackboard wait(since_seq, mentions_only) waking on SQLite commit/notify
  status: completed
  evidence: Implemented v4 @mention indexing (with nested @coordinator -> nearest enclosing GateDef.coordinator), thread_id scoping, monotonic seq, container completion sentinel, and zero-token Condvar-backed acdd_blackboard wait; verified in tests/acdd/swarm.rs::peer_blackboard_mentions_nested_coordinator_thread_and_wait_matrix.
receipt:
  run_id: AC-005-unified-swarm-20261205232733-1968170-1
  node_cursor: root:swarm-ops-and-peer-blackboard.deliver
  gate_id: deliver
  worker_id: reviewer-w4-pro-3
  claim_revision: 1
  contract_revision: 8
  candidate_tree: 87bb21fad525bda45a69f3e265635eddf066ed1f
  committed_oid: c8912005f67712cbcf555697f9c178794541c478
  accepted_at: 2026-12-06T10:39:14.135Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    review_summary: Deliver Wave 4 swarm-ops-and-peer-blackboard after independent R3 review pass (tests/acdd swarm 21/21, tests/mcp 173/173, submit_blackboard_hints 1/1, acdd-state 75/75, acdd-core 49/49, contextunity-acdd 43/43, commitment_integrity 11/11, clippy 0 warnings, acdd lint 0 errors, net prod LOC ~1142 <= 1200).
```

- **Wave**: `4` | **Budget**: `~450` net LOC.
- **Seam & mutation proof (`AC-5`)**: `tests/acdd/swarm.rs` proves a post mentioning `@worker-b` never wakes `@worker-a` (`mentions_only: true`), `@coordinator` resolves strictly to the nearest enclosing group coordinator, and `acdd swarm pulse` runs read-only without mutating state.

### task: adr-docs-skills-and-examples-coevolution

```yaml
task_ref: adr-docs-skills-and-examples-coevolution
target: Co-evolve ADR-0003, architecture/reference/runbook docs, executable .acdd/workflows/*.yaml and skills/acdd/references/acdd-workflow-examples/*.yaml examples, skills/acdd/SKILL.md, ROADMAP.md, and CHANGELOG.md; pass acdd docs check and acdd validate
scope:
- docs/adr/0003-unified-profile-graph-and-state-machine.md
- docs/architecture/
- docs/reference/workflows.md
- docs/reference/tasks.md
- docs/reference/cli.md
- docs/reference/mcp-tools.md
- docs/reference/configuration.md
- docs/runbooks/
- .acdd/workflows/
- skills/acdd/SKILL.md
- skills/acdd/references/acdd-workflow-examples/
- ROADMAP.md
- CHANGELOG.md
extended_scope:
- path: docs/reference/acdd.md
  reason: 'Co-evolve docs/reference/acdd.md, docs/adr/0014-declarative-spec-schemas-and-items.md, and skills/acdd/references/workflow-reference.md with Variant A schema (removing roles:/- tasks:/receipt: references)'
- path: docs/adr/0014-declarative-spec-schemas-and-items.md
  reason: 'Co-evolve docs/reference/acdd.md, docs/adr/0014-declarative-spec-schemas-and-items.md, and skills/acdd/references/workflow-reference.md with Variant A schema (removing roles:/- tasks:/receipt: references)'
- path: skills/acdd/references/workflow-reference.md
  reason: 'Co-evolve docs/reference/acdd.md, docs/adr/0014-declarative-spec-schemas-and-items.md, and skills/acdd/references/workflow-reference.md with Variant A schema (removing roles:/- tasks:/receipt: references)'
depends_on:
- swarm-ops-and-peer-blackboard
tags:
- docs
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: adr-docs-and-runbooks-update
  title: 'Update ADR-0003, docs/architecture/, docs/reference/{workflows,tasks,cli,mcp-tools,configuration}.md, and docs/runbooks/ for swarm:, mode: linear|parallel, acdd swarm, save: handoff, and v3->v4'
  status: completed
  evidence: 'Updated ADR-0003, ADR-0014, docs/reference/{workflows,tasks,cli,mcp-tools,configuration,acdd}.md for swarm:, mode: linear|parallel, agents:, save: variants (including handoff), extended when:, acdd swarm, acdd blackboard wait, and SQLite v5.'
- subtask_ref: examples-skills-roadmap-and-changelog
  title: Update executable .acdd/workflows/*.yaml and skills/acdd/references/acdd-workflow-examples/*.yaml, skills/acdd/SKILL.md, ROADMAP.md, and CHANGELOG.md; pass acdd docs check and acdd validate
  status: completed
  evidence: Updated skills/acdd/SKILL.md, skills/acdd/references/workflow-reference.md, skills/acdd/references/acdd-workflow-examples/*.yaml (memory_optimize.yaml, architecture-hygiene.workflow.yaml, pr-code-review.workflow.yaml, security-sast.workflow.yaml), ROADMAP.md, and CHANGELOG.md.
receipt:
  run_id: AC-005-unified-swarm-20261205232733-1968170-1
  node_cursor: root:adr-docs-skills-and-examples-coevolution.deliver
  gate_id: deliver
  worker_id: reviewer-w5-1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 7f1f371b36a27e6fd7f5b3340a9a466736f5d4a3
  committed_oid: e46f2264c305f7e764bd7967a86113bceeb7489f
  accepted_at: 2026-12-06T10:49:20.518Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    review_summary: Deliver Wave 5 (adr-docs-skills-and-examples-coevolution) after passing independent review.
```

- **Wave**: `5` | **Budget**: `~350` net LOC (docs/examples).
- **Seam & mutation proof (`AC-6`)**: `acdd docs check` and `acdd validate` pass cleanly with zero broken links or legacy `- tasks:`/`roles:` examples.

### task: human-guided-gate-proof-and-logic-audit

```yaml
task_ref: human-guided-gate-proof-and-logic-audit
target: Conduct a human-in-the-loop walkthrough verifying every gate interaction, proof handoff, save/repack transition, context tier, and state-machine logic branch end to end with the operator before closing AC-005
scope:
- crates/acdd-state/src/
- src/state_bridge/
- src/format/
- .acdd/workflows/default.yaml
- tests/acdd/swarm.rs
extended_scope:
- path: tests/acdd/spec_schemas/items.rs
  reason: 'Wave 6 test-parity remediation: update schema version assertion in items.rs:423 and diagnose/fix RUN_SELECTOR_AMBIGUOUS in cli_worktree_exec.rs:43'
- path: tests/acdd/cli_worktree_exec.rs
  reason: 'Wave 6 test-parity remediation: update schema version assertion in items.rs:423 and diagnose/fix RUN_SELECTOR_AMBIGUOUS in cli_worktree_exec.rs:43'
depends_on:
- adr-docs-skills-and-examples-coevolution
tags:
- default
contract_revision: 1
status: completed
subtasks:
- subtask_ref: gate-and-proof-handoff-walkthrough
  title: Walk through every gate transition, proof artifact propagation (predecessor_proofs, blueprints, reviews, receipts), and budget/independence guard interactively with the human operator
  status: completed
  evidence: 'Operator signed off ("ок") after auditing claim/verify/submit transitions, predecessor_proofs & receipt propagation, independent_from, and enforce_blueprint_max_net_loc. Fixed duplicate find_gate_in_profile in src/state_bridge/mod.rs and stale -tasks: wording in validate.rs/schema.rs.'
- subtask_ref: profile-logic-and-edge-case-signoff
  title: Verify every profile logic element (swarm:, mode, with, when, save/handoff/repack, acdd swarm, @mentions, wait, and ClaimResp context tiers) against live rendered outputs and record operator sign-off
  status: completed
  evidence: 'Operator signed off ("ок") after live ./target/debug/acdd v2 walkthrough (start, next, swarm claim/pulse/wait, @coordinator/@node mentions, blackboard wait, ClaimResp compact/full tiers, validate). Fixed @coordinator & thread_id resolution on swarm: Container tasks#0 in queries.rs/swarm_ops.rs + tests/acdd/swarm.rs and test parity in items.rs & cli_worktree_exec.rs.'
- subtask_ref: terminal-test-polish-graph-audit
  title: Audit all post-build-delivery gates (run_tests, polish, integration_review, handoff), failure/retry transitions, command orchestration, and escalation rules end to end with the operator
  status: completed
  evidence: Operator signed off ("ок") after auditing run_tests -> polish -> integration_review -> handoff, check-full-repo.sh, fail/reject resets, parallel barrier parking, reopen cascade, and runner orchestration. All suites green after final edits (acdd 66/66, acdd-state 75/75, mcp 173/173, commitment_integrity 11/11, clippy/lint/validate/docs clean, 0 tmp leaks).
receipt:
  run_id: AC-005-unified-swarm-20261205232733-1968170-1
  node_cursor: root:human-guided-gate-proof-and-logic-audit.deliver
  gate_id: deliver
  worker_id: reviewer-w6-1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 6086e9dcbb3a9ceaf3e630b97fa72461a78fd285
  committed_oid: 5e7addf85955af0c22b6d15728f7cb6ebfcc10a7
  accepted_at: 2026-12-06T13:20:18.091Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    review_summary: Delivered human-guided-gate-proof-and-logic-audit after independent review pass.
```

- **Wave**: `6` | **Budget**: `~250` net LOC (remediation polish only).
- **Seam & mutation proof (`AC-1`..`AC-6`)**: Operator-signed walkthrough covering live rendered `ClaimResp`, post-build-delivery transitions (`run_tests`, `polish`, `integration_review`, `handoff`), and `acdd validate` + `tests/acdd/swarm.rs`.

## Negative boundaries

- No second `from:` field on `GateDef` (use `swarm.over` for sharding; keep `GateDef.with` strictly for `call:`/`check:`).
- No `- tasks:` (`TasksBlock`) compatibility shim after cutover and no silent fallback accepting legacy `roles:`/`role:` without explicit rejection (`ACDD_WORKFLOW_SCHEMA_INVALID`).
- No `repo.lock` acquisition or Git `TreeOid` snapshot on `save: none` shards.
- No `GateDef.observer: true` (replaced by lazy `swarm.supervisor`).
- No `acdd-index` imports inside `crates/acdd-state` (`INV-STATE-NO-INDEX`), no I/O in `crates/acdd-core` (`INV-CORE-LEAF`), and no new `Cargo.toml` dependencies.

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: `AC-1`..`AC-6` map 1:1 across Waves 0–6 (`tests/acdd/swarm.rs`, `tests/commitment_integrity/state_boundaries.rs`, docs/examples, and operator sign-off), with every task `<= 480` net LOC.
- **Correctness**: Every `AC-*` names trigger, expected behavior, fail-closed error (`ACDD_WORKFLOW_SCHEMA_INVALID`, `TASK_SCOPE_CONFLICT`, `BACKEND_CONFLICT`), and seam mutation proof; SQLite migration extends the historical `v3 -> v4` (`apply_v4`) step with idempotent `v4 -> v5` (`apply_v5`, `CURRENT_SCHEMA_VERSION = 5`).
- **Coherence**: Reconciles [ADR 0001](../../adr/0001-crate-dag-and-layer-boundaries.md), [ADR 0003](../../adr/0003-unified-profile-graph-and-state-machine.md), [ADR 0004](../../adr/0004-domain-provider-spi-and-plugin-tools.md), and [AC-006](AC-006-universal-repository-memory-synthesis.md); incorporates all operator-approved Variant A decisions and keeps sequential waves free of concurrent scope collisions.
