---
id: UX-006-pre-tool-enforcement-hooks-and-harness-setup
title: PreToolUse enforcement hooks (declarative tool matchers across major harnesses) and idempotent hook setup
doc_type: contract
status: completed
depends_on:
- AR-010-lint-crate-and-subsystem-registry
guidance:
  hitl: pro
owners:
- crates/acdd-core/src/
- crates/acdd-lint/src/
- crates/acdd-index/src/
- crates/acdd-state/src/
- src/cli/
- src/format/
- src/state_bridge/
- tests/acdd/
- tests/query_context/
- docs/reference/
- skills/acdd/
- website/
- ROADMAP.md
- CHANGELOG.md
- docs/milestones/UX-006-pre-tool-enforcement-hooks-and-harness-setup.md
invariants:
- 'INV-HOOK-READONLY-FAST: `acdd hook pre-tool` uses `open_strict_readonly_snapshot` (zero SQLite writes, zero blocking locks, zero index rebuilds), completes in sub-20ms on indexed workspaces, respects `hooks:` config in `acdd.yaml` (`enabled`, `mode`, `scope_guard`) and the `ACDD_HOOKS=off` env escape hatch, and fails open (`allow`) when `acdd.yaml` is absent or on missing/unindexed/ignored paths so global harness hooks never stall non-ACDD repos or legitimate non-code work.'
- 'INV-HOOK-INDEX-GROUNDED: Interception decisions use a declarative tool-matcher table (built-in defaults for file-read, glob/grep, and shell-wrapper tools including `Read`, `Grep`, `Glob`, `Bash`, `ctx_read`, `ctx_tree`, `ctx_shell`, extensible in `acdd.yaml` without vendor-specific Rust branches) evaluated against the live `acdd-index` symbol and admitted-path sets; unindexed paths (`.acdd/tmp/`, `/tmp/`, gitignored paths), `git grep`, and narrow edit-prep reads (`limit <= 80`) are allowed without friction.'
- 'INV-HOOK-ACTIONABLE-MESSAGES: Every `block` or `advisory` response emits a concrete, parameterized ACDD MCP or CLI command targeting the exact file or symbol the agent attempted to inspect or edit.'
- 'INV-HOOK-SCOPE-GUARD-BEFORE-WRITE: When an active ACDD claim owns the current worktree, `Edit`/`Write` interception blocks writes outside `scope:` or inside `protected_paths` before the file is mutated and surfaces `pre_edit_shield` invariants.'
- 'INV-SHIELD-SOURCE-SCOPED-AND-CANONICAL-OWNERS: `pre_edit_shield` lists only rules whose `from:` selector governs the read file (never rules where the file is merely a `to:` target) alongside structural headroom (`prod_lines`, `dir_entries`) and active file lint counts, and `code_map_overview` / `ClaimResp` auto-derive a compact Canonical Owners summary from configured `single_owner` rules plus compact outlines of declared `reference_patterns`.'
acceptance_criteria:
- 'AC-01: GIVEN a file governed by `from:` rules, directory/line thresholds, and active lint warnings, WHEN `acdd_read` (`pre_edit_shield`), `code_map_overview`, or `acdd claim` (`build`) runs, THEN `pre_edit_shield` includes only `from:`-matching rules plus compact `lines=X/max`, `dir_entries=Y/max`, and active file lint counts without truncation noise from unrelated `to:` rules, `code_map_overview` and `ClaimResp` surface an auto-derived Canonical Owners list from active `single_owner` rules, and `ClaimResp` includes compact outlines for `pre_task_slice.reference_patterns`.'
- 'AC-02: GIVEN an indexed workspace, WHEN `acdd hook pre-tool --mode block` receives `PreToolUse` JSON for `Grep`, `Glob`, `Bash` (`rg`/`grep`/`cat`/`sed`/`head`/`tail`), full-file `Read` (> 150 lines without narrow `limit <= 80`), or `lean-ctx` (`ctx_read`, `ctx_tree`, `ctx_shell` wrapping `acdd` or `rg`/`cat`/`sed`) targeting admitted `roots:`/`docs:` paths or indexed symbols, THEN it blocks with a parameterized `acdd_read` / `acdd_search` / `code_map_inspect` / `acdd docs get` command; WHEN the target is unindexed, gitignored, `git grep`, or a narrow `Read` (`limit <= 80`), THEN it exits allow with zero stdout noise.'
- 'AC-03: GIVEN an active ACDD task worktree with declared `scope:` and `protected_paths`, WHEN `acdd hook pre-tool` receives an `Edit` or `Write` payload outside `scope:` or inside `protected_paths`, THEN it blocks before mutation naming the violating path and `acdd extend-scope` guidance; WHEN the path is inside `scope:`, THEN it allows and optionally attaches `pre_edit_shield` advisory lines.'
- 'AC-04: GIVEN `hooks:` configuration in `acdd.yaml` (`enabled: bool`, `mode: block | advisory`, `scope_guard: bool`) and `acdd init --hooks <claude|codex|cursor|gemini|antigravity|all> [--mode block|advisory] [--dry-run]`, WHEN `hooks.enabled: false`, `ACDD_HOOKS=off`, or `acdd.yaml` is absent, THEN `acdd hook pre-tool` exits allow immediately with zero output; WHEN `acdd init --hooks` runs repeatedly on a repository, THEN it idempotently merges both `PreToolUse` (`acdd hook pre-tool`) and `PostToolUse` (`acdd lint --live-edit`) hook configurations without clobbering existing user hooks, and prints a copyable snippet for any harness without native `PreToolUse` config files.'
- 'AC-05: GIVEN a `*.build` claim or `acdd verify` run, WHEN `pre_task_slice` exceeds the compact claim cap, THEN `ClaimResp` attaches a projected core slice (`max_net_loc`, `canonical_owners`, `reference_patterns`, `consumers`, `edge_cases`, `negative_boundaries`) instead of dropping the blueprint whole, surfaces live `budget {max_net_loc, approved, net_loc, remaining}`, `modified_existing_tests`, caller-ranked RRF reuse symbols, and `foreign_scope_writes` escalate hints; WHEN `acdd read --mode outline` runs, THEN `pre_edit_shield` orders `inv=` and `callers=` ahead of truncation and CLI outline stops duplicating the full `governance.arch_rules` array; and `acdd verify` delivers `edit_pulse` ratchet findings (`file_growth`, `complexity_regression`, `new_public_symbol`, `new_file`) and edit-time co-change sibling hints.'
required_skills:
- acdd
- contract-planning
- test-suite-rules
closure:
  status: completed
  closed_at: 2026-12-18T23:10:33.814Z
  target_base: dev
  target_base_commit: 74e3fe6a52399e4ae42ab88bd7e0eb98b1b30f6e
  task_receipts:
    multi-harness-hook-installer-and-docs:
      run_id: UX-006-pre-tool-enfo-20261218150201-608017-1
      node_cursor: root:multi-harness-hook-installer-and-docs.deliver
      gate_id: deliver
      worker_id: ux006-w2-deliver-r1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 045c589217060ab0fe0d2690bf042b250ea48d81
      committed_oid: 13a019185e3d79b411ad4711de286f6ba77614d1
      accepted_at: 2026-12-18T22:20:51.202Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    pre-edit-shield-signal-and-canonical-owners:
      run_id: UX-006-pre-tool-enfo-20261218150201-608017-1
      node_cursor: root:pre-edit-shield-signal-and-canonical-owners.deliver
      gate_id: deliver
      worker_id: ux006-w0-deliver-r1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: b0dbded30cc8e4daae3f22bfa382d147bec9adf1
      committed_oid: 767cca426a9e24ed705913579f31fd6c9470f663
      accepted_at: 2026-12-18T19:13:07.837Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    pre-tool-hook-engine-and-declarative-matchers:
      run_id: UX-006-pre-tool-enfo-20261218150201-608017-1
      node_cursor: root:pre-tool-hook-engine-and-declarative-matchers.deliver
      gate_id: deliver
      worker_id: ux006-w1-deliver-r1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: e6f523b3e84560e852b470cb99b014eadc02efa2
      committed_oid: 57d12238f51685c53aba2830f721ab8fd52b48ce
      accepted_at: 2026-12-18T21:28:11.718Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - |-
      UX-006 blueprint decision (ux006-architect).
      Waves: W0 pre-edit-shield-signal-and-canonical-owners (380) -> W1 pre-tool-hook-engine-and-declarative-matchers (400) -> W2 multi-harness-hook-installer-and-docs (320). Tasks are sequential so scopes never overlap in one wave.
      D1 Hook decision placement. Option A: put the decision logic in src/cli/ with harness-specific branches. Option B: a pure acdd-core::hooks module (harness envelope decode/encode, a declarative ToolMatcher data table (built-ins + acdd.yaml hooks.matchers), a shell segment tokenizer, decide(call, facts) -> Allow|Advisory|Block), with IO composed in src/cli/hook.rs over WorkspaceServices::open_strict_readonly_codemap + state_bridge::active_node_context + WorkspacePathPolicy::is_agent_writable. CHOSEN: B. It keeps INV-HOOK-INDEX-GROUNDED (no vendor branches), lets in-memory table tests cover the logic, and leaves acdd-core leaf-pure (serde/serde_json only). src/engine/ is not in the spec owners, so the installer's merge planner is also pure in acdd-core::hooks and src/cli does only the atomic writes.
      D2 Index facts for the hook: one batched read-only CodeMapReader seam in a new acdd-index db/facade file (codemap.rs is near 900 LOC). It returns indexed paths, prod line counts and exact symbol hits, plus a public pre-edit-shield-for-path projection. No SQLite writes, no rebuilds, fail-open.
      D3 Shield: zones_and_rules_for_file_inner classifies matches by role. Pre-edit surfaces (FileGovernanceSummary, graph_signals) keep only source-scoped rules (from:, owner_paths, zone membership); rules that match only as a to: target are dropped. Outline ordering puts inv=/callers= first, then lines=X/max, dir_entries=Y/max, and lint counts. Lint counts come from a read-only lookup of the persisted lint report; reads never trigger lint.
      D4 Canonical Owners: a single derivation from ValidatedArchitectureRules single_owner rules lives in acdd-index governance. Consumers are overview (state_bridge/overview + format) and the code.symbols lens. The same lens also emits reference_patterns outlines (a new typed DomainContextReq.reference_patterns field filled by acdd-state tiers) and caller-ranked RRF reuse symbols.
      D5 ClaimResp: tier3 projects the core slice (max_net_loc, canonical_owners, reference_patterns, consumers, edge_cases, negative_boundaries) before omitting. A typed BudgetStatus {max_net_loc, approved, net_loc, remaining} has one owner in usecases/submit/budget.rs and is shared by submit enforcement, ClaimResp and VerifyResp.
      D6 Edit-pulse ratchets (file_growth, complexity_regression) reuse the existing diff lint ratchet owners (syntax.file_prod_lines_exceeded / cognitive_complexity_exceeded baselines). new_public_symbol and new_file come from baseline-vs-live typed facts. verify delivers them through the lint.lint pass diagnostics next to the existing xray.cochange hints. The PostToolUse 'acdd lint --live-edit' reads the harness envelope from stdin when no paths are given.
      AUTHORIZATION REQUEST (protected path): adding code.review_signals to tasks.build context in .acdd/workflows/default.yaml (one line) is needed for modified_existing_tests/foreign_scope_writes on build claims. W0 updates the embedded code.yaml binding. The owner must approve the default.yaml line; without approval, build claims in this repo rely on the verify path only.
    - |-
      UX-006 blueprint decision R2 (ux006-architect). Supersedes #2073 where they differ and resolves every item in review #2074.
      Waves: W0 pre-edit-shield-signal-and-canonical-owners (450, two disjoint subtasks: shield-owners-and-claim-context ~350, edit-pulse-ratchets-on-verify ~100) -> W1 pre-tool-hook-engine-and-declarative-matchers (400) -> W2 multi-harness-hook-installer-and-docs (230). Every planned write is inside the writing task's spec-declared scope.
      F4/F1a (engine placement). Option A: acdd-core::hooks (rejected: CLI-only logic with zero consumers in workspace crates widens acdd-core, and Task 3 cannot write there). Option B: CHOSEN. acdd-core gets only HooksConfig/HookMode/ToolMatcherConfig on AdapterFile (config/schema.rs). A new src/cli/hooks/ module holds I/O-free submodules: protocol (harness table + envelope codecs), matchers (declarative table), shell (quote-aware tokenizer), and decision (plan + decide). The thin transport is in mod.rs (W1). The installer merge planner is src/cli/hooks/install.rs (W2). All of it is in-memory testable.
      F1b-d (edit_pulse ratchets). These move to W0. The spec target of pre-edit-shield-signal-and-canonical-owners already names 'edit_pulse ratchet findings + co-change siblings on verify', and its scope covers crates/acdd-index/src/, src/state_bridge/ and tests/query_context/. W0 runs them as a disjoint subtask, and its budget rises from ~400 to 450 (honest estimate ~350 + ~100). W2 drops to 230 (spec ~250) and touches only src/cli/, tests/acdd/, docs/reference/, skills/acdd/, website/.
      F2 (W0 scope). No acdd-core edit: context tiers inject pre_task_slice.reference_patterns into the existing DomainContextReq.params, but only for lenses whose ContextCapability.input_schema declares a 'reference_patterns' property. code.symbols declares it. The injection is schema-driven with no lens-name branches (INV-DOMAIN-AGNOSTIC-CONTEXT-LENSES). Budget seams are unit rows in crates/acdd-state/src (submit/budget.rs, context tests) plus tests/acdd/verification_and_git/budget_and_drift.rs. Nothing goes in crates/acdd-state/tests/.
      F3 (BudgetStatus layering). The pure DTO lives in crates/acdd-state/src/context/types.rs. The sole derivation stays in usecases/submit/budget.rs (blueprint_max_net_loc + latest approval + compute_scoped_prod_net_loc), and submit enforcement consumes it. usecases/commands/claim.rs puts the precomputed Option<BudgetStatus> into ClaimContextRequest. Verify attaches it to VerifyResp (usecases/dto imports the DTO from context). context/** never imports budget.rs (ARCH-STATE-CONTEXT-NO-GIT-OR-REVIEW-SIGNALS).
      F5a (read-only lint-report seam). LintReportCache (db/lint/mod.rs) gets one shared key-derivation helper used by report and a new read-only peek. The peek returns the in-memory slot or a read-only sidecar load for the canonical default full-workspace request (no target/paths/category/rule filters, live architecture, no diff). That load is the existing private load in db/writer/lint_reports.rs made crate-visible, sharing slot math with load_or_store. The peek never evaluates lint and never calls load_or_store, so a miss means counts are omitted. reader/ and src/ transports never import db/writer/** (ARCH-READ-SURFACE-NO-WRITE, ARCH-INDEX-DB-NO-WRITER-IN-TRANSPORT). The key resolves the baseline commit via git rev-parse, so only read surfaces (acdd_read/overview) request counts. The single-path shield projection takes counts as an optional input, and the hook passes none, so no git subprocess runs on the hook path.
      F5b (#2073 protected path). Still pending owner authorization. Without it, build-claim review_signals fire only on runs that use the embedded code.yaml, which W0 updates. In this repo, AC-05 is delivered through verify and the review gates. No task edits .acdd/workflows/**.
      F5c (INV-HOOK-READONLY-FAST). Verification is structural only: the pure plan() returns no facts query for unmatched kinds; CLI rows assert that no index/state DB is created for off/absent/disabled/missing-index cases and that .acdd DB files are byte-identical after a block; ARCH-SUBPROCESS-CONFINED applies; and the hook path has no acdd_core::git caller. There are no wall-clock assertions. Sub-20ms remains a design budget.
    - 'APPROVED (#2073): User explicitly approved adding code.review_signals to tasks.build context in protected .acdd/workflows/default.yaml (can be applied in Task 1 or polish).'
    - 'APPROVED (user): Raise PRE_EDIT_SHIELD_MAX_BYTES from 512 to 1024 (crates/acdd-index/src/reader/shields.rs) and MAX_BLACKBOARD_CHARS from 600 to 1200 (crates/acdd-state/src/context/budget.rs), alongside adding code.review_signals to tasks.build in .acdd/workflows/default.yaml. Apply cleanly in polish (updating any affected tests/docs).'
    - '{"approved_max_net_loc": 960, "reason": "User approved budget increase for Task 1 (5 vertical features AC-01+AC-05, 820 prod LOC + ~120 crate unit test LOC, verified no overengineering; resolves #2079)."}'
    - |-
      W0 build rework (round 2) budget escalation: measured scoped production net LOC is 1027 against approved_max_net_loc 960 (#2080), 67 over. Verify passes: lint 0, duplicates 0, dead_tails/phantom/dangling 0, strict Clippy clean, and the query_context, acdd, mcp, and crate unit suites are green. Submit fails closed on the budget, so this asks for a numeric decision (N >= 1027).
      Where the round-2 delta went (+222 over round 1's 805). Every item is a remediation that #2083/#2084 required, done by reusing the canonical owners:
      (1) One production-extent owner, syntax::prod_max_end_by_path (test spans plus test/doc/archive roles), shared by lint, headroom, and the live ratchet.
      (2) The wide_directory entry predicate extracted into directory_entries/directory_entry_counts. It is a single subtree-bounded scan, so preload_governance stays within its 6-statement budget.
      (3) Ratchets reuse syntax::credit_moves/moved_key, read the baseline through BaselineSource (unavailable is distinct from absent, and an invalid revision is unavailable), report new-file public callables, and add a RatchetKind wire_tags enum.
      (4) Owner relevance resolves through zones_and_rules_for_scope, which handles directory and glob scopes.
      (5) Reference outlines resolve through select_detail_with_path.
      (6) Owner cards and outlines are top-ranked lens items with Markdown rendering.
      (7) LintCategory::gate_docs is shared by the CLI and the peek key.
      (8) Verify keeps ratchet diagnostics when lint fails.
      (9) Inline acdd-state seam rows (+24, counted).
      Already removed to reduce the total: the hand-rolled RatchetKind (moved to wire_tags), the separate generated-files query, the files query and the eager linked-workspace read, the subtree_bounds helper, and the tuple shims in budget/headroom. Nothing duplicated or speculative remains.
    - '{"approved_max_net_loc": 1030, "reason": "Approve +67 LOC delta (960 -> 1030) to absorb all 11 review fixes from #2083 and #2084 (live callers= WITHOUT ROWID fix, canonical prod_lines/directory_entries/SymbolSelector, BaselineSource & credit_moves, gate_docs cache parity, Claim Markdown owners/outlines; resolves #2085)."}'
    - '{"approved_max_net_loc": 1080, "reason": "Add +50 LOC headroom (1030 -> 1080) for R3 fixes of #2088 findings (inv= truncation, Canonical Owners glob matching, git rename baseline handling, no-default-features warning)."}'
    - '{"approved_max_net_loc": 1120, "reason": "Add +40 LOC headroom (1080 -> 1120) for final R4 fixes of #2091 (knapsack guidance priority) and #2092 (A/D move-credit, O(N) fit_list, batched reference_outlines, WAL/no-git test proof)."}'
    - '{"kind":"escalation","summary":"R4 build: 4 of 5 findings fixed, verify passed at net_loc 1120/1120 (0 remaining). #2092(3) batched reference_outlines needs an owner decision.","fixed":["#2091: index_guidance scores guidance u64::MAX >> idx, so each item outranks all later items combined. The existing knapsack admits outlines, then owners, then symbols greedily in declared order (no second packer). Tight-budget claim-matrix row (1500 B): 4 outlines, 0 owner cards, in JSON and Markdown order.","#2092(1): changed_baseline_callables (syntax.rs) is now the shared origin owner (takes the changed list and a role fn). Live pulse feeds it deleted baseline files (staged or unstaged A/D). Move credits now drive both complexity scores and new_public_symbol novelty. Staged A/D split row added; R100 and grown rename rows retained.","#2092(2): fit_list measures prefix widths with one scan and joins the selected prefix once (O(N)).","#2092(4): snapshot covers -wal/-shm/-journal. Default-lint (unconfigured) hook row added. A git-seeded fixture with a repo core.fsmonitor probe asserts the hook seam runs no worktree Git command, with a positive control (git status trips the probe)."],"blocked":{"finding":"#2092(3)","reason":"select_detail_with_path is a multi-stage resolver: exact id, line anchor, a 3-stage path-qualified fallback, suffix fallback, imported-symbol fallback, then disambiguation. A set-based batch that keeps its semantics is a resolver rewrite, not a facade change. It does not fit 0 remaining LOC, and a partial batch (exact ids only) would duplicate resolver semantics or just move the loop. The current loop resolves each distinct selector once, bounded by pre_task_slice.reference_patterns (8 in this run).","options":["A: approve about +60 to 80 LOC for a json_each batched candidate stage inside selectors.rs, used by both select_detail_with_path and reference_outlines","B: accept the bounded per-distinct-selector loop for this task and track a set-based resolver as a milestone task","C: cap reference_outlines resolution at the lens item cap before resolving"]},"status":"build not submitted, to preserve the last review cycle (2/3 used)"}'
    - 'DECISION (#2097 Option B): Accept bounded canonical select_detail_with_path resolution over deduplicated blueprint reference_patterns (typically 3-8 entries, invoked once on claim) in context_facade::reference_outlines. Rewriting the 6-stage SymbolSelector into a set-based SQL batcher solely for claim-time blueprint patterns is unnecessary overengineering and risks duplicating resolver semantics; defer batch selector resolution only if a high-cardinality caller ever emerges.'
    - '{"approved_max_net_loc": 1130, "reason": "Add +10 LOC headroom (1120 -> 1130) for #2099 private->public A/D move fix."}'
    - '{"approved_max_net_loc": 800, "reason": "Approve 800 net LOC for Task 2 (776 measured: ~610 prod LOC across HooksConfig, hook_facts, protocol/matchers/shell/decision/mod + ~165 inline unit-test matrices; zero bloat, verified clean lint/duplicates/dead_tails)."}'
    - '{"approved_max_net_loc": 1050, "reason": "Coordinator decisions for #2114/#2116: (1) APPROVED editing crates/acdd-core/src/git/ to make primary_worktree_root subprocess-free by reading .git gitdir + commondir directly (eliminating git rev-parse spawns in linked worktrees); (2) KEEP --harness <h> flag and declarative harness table handoff for W2 installer; (3) Raise net LOC budget 800 -> 1050 to absorb R2 fixes and inline unit test matrices cleanly."}'
    - '{"approved_max_net_loc": 1150, "reason": "Add +100 LOC headroom (1050 -> 1150) for Opus R3 fixes of #2119 findings (malformed-request fail-open, complete harness metadata, path/missing-index consistency, target-scoped symbol matches, linked-worktree active-claim edit proof)."}'
    - 'W1 build R3 closes #2119. (1) Harness table: HARNESSES is now (kind, pre-tool events, post-tool events), and decode returns ToolCall.phase, so native PostToolUse/AfterTool/afterFileEdit decode independently while the pre-tool CLI drops the Post phase. Antigravity is a documented clap alias of Gemini (spec AC: ''Gemini CLI / Antigravity''). Matcher-syntax and config-location/snippet columns have no W1 consumer, so per #2118 and INV-NO-DEAD-CODE-SHIMS W2 adds them to this same table with its installer. (2) Admission: read/search targets pass acdd_index::scanner::is_rel_path_ignored on the target checkout. An ignored write target is exempt unless it is protected, which replaces the SCRATCH_DIRS list. The claim is resolved against target_root, matching WorkspaceServices::active_node_context. (3) The first-invocation proof shows the canonical read-only state reader (acdd-state open_read_only_if_exists, a WAL reader) creates an empty state.sqlite-wal and state.sqlite-shm. All DB bytes stay identical and later hooks are byte-stable. The test asserts exactly that delta. Avoiding the sidecars would need immutable=1 in the shared owner, which risks torn reads under a concurrent writer, so it is out of hook scope.'
    - '{"approved_max_net_loc": 1200, "reason": "Add +50 LOC headroom (1150 -> 1200) for Opus R4 fixes of #2123 findings."}'
    - '{"approved_max_net_loc": 1210, "reason": "Add +10 LOC headroom (1200 -> 1210) for #2129 micro-fixes (escaped numeric fd / 00< in shell.rs + multi-file admitted patch test row)."}'
    - 'BUDGET REQUEST: multi-harness-hook-installer-and-docs.build is complete and verified (acdd verify passed, 0 lint/dup/dead_tails, strict clippy clean, docs check/validate/website --check pass) but measured production net LOC is +349 vs max_net_loc=230; submit is refused. ~75 of that is the inline planner unit-test matrix; ~260 install.rs (merge planner + per-harness transport), +40 protocol.rs harness-table installer columns, +25 hooks/mod.rs live_edit_paths, ~30 args/mod/lint wiring. No speculative code. Need architect/coordinator numeric decision {"approved_max_net_loc": 349} (node_id task:multi-harness-hook-installer-and-docs), then re-run submit --action pass.'
    - '{"approved_max_net_loc": 380, "reason": "Approve 380 net LOC for Task 3 (349 measured incl. ~75 inline planner matrix LOC; clean HARNESSES extension, pure JSON merge planner, stdin --live-edit, docs/skills/website all verified)."}'
    - '{"approved_max_net_loc": 480, "reason": "Add +100 LOC headroom (380 -> 480) for Task 3 R2 fixes of #2137 findings (Antigravity native hook events, Codex PostToolUse JSON output, whitespace-only/concurrent settings handling, docs/tests)."}'
    - '{"approved_max_net_loc": 520, "reason": "Add +40 LOC headroom (480 -> 520) for Opus R3 fixes of #2140 (cli.md) and #2142 (strict ACDD hook ownership matching, concurrent-save protection, native PostToolUse test inputs)."}'
    - 'R3 #2142.1: extended scope to crates/acdd-core/src/fs/atomic.rs (spec owner) instead of duplicating temp staging in src/cli (ARCH-TEMPFILE-SINGLE-OWNER). Added one public fn atomic_write_if(path, bytes, create, current: &dyn Fn()->Result<bool>) -> Result<bool>: stages and fsyncs the temp, then runs the guard at the publish boundary. create=true publishes with hard_link, so it never replaces a file created meanwhile. Removed the always-true sync_parent parameter from the private commit helpers. Remaining limit, documented in cli.md: an editor save that lands inside the final rename can still be lost.'
    deferred_findings:
    - 'Deferred (non-blocking, R5 arch): tests/query_context/diagnostics_and_source/pre_edit_governance.rs:228/233 mutates process-global PATH via std::env::set_var inside the parallel query_context test binary (first such use in tests/). Rust std serializes its own env access, but C code (e.g. bundled SQLite getenv TMPDIR) can race setenv; restore also skips on panic between 228 and 233. Consider injecting the git program or running the probe in a subprocess in a later hygiene task.'
    - 'Deferred (non-blocking, W1 arch R1): (1) protocol::decode drops the envelope cwd, so relative paths and shell operands resolve against the workspace root rather than the harness cwd; this matters for Codex/Gemini relative paths and for ''cd sub && rg ...''. (2) shell::target treats option values as operands: ''rg -g "*.rs" foo src'' yields pattern ''*.rs'' and ''grep -e pat file'' misses the pattern. (3) hook_facts is_dir uses substr(path,1,len)=prefix, a full scan of files for non-indexed prefixes; a range predicate (path >= p AND path < p||x''ff'') would use the path index. (4) hook_facts loops per path/symbol, but plan() emits at most 1 of each, so the ''batched'' API is nominal (acceptable).'
    - 'W1 arch R2 deferred for multi-harness-hook-installer-and-docs: src/cli/hooks/protocol.rs HARNESSES holds only (HarnessKind, pre-tool event names). The W2 installer should extend this same table with PostToolUse event names, tool matcher syntax, and native config location / snippet-only. It must not add a second table. decode(raw, None) already accepts any event for live-edit stdin.'
    - 'Deferred (non-blocking, W1 arch R3): (1) The first hook that takes the active-claim path creates empty state.sqlite-wal/-shm through the canonical read-only state reader (#2121). DB bytes stay identical, but the CLI edge-case wording ''byte-identical'' only holds once those sidecars exist. A later hygiene task could choose between documenting this or using an immutable/WAL-less read-only open in acdd-state for the hook. (2) An empty quoted grep pattern now renders `acdd search --path <p> ''''`; an empty query is not actionable, so W2/docs could suppress the suggestion when the pattern is empty. (3) Nit: src/cli/hooks/mod.rs takes ignored: &dyn Fn(&String); &str is idiomatic.'
    - 'Deferred (non-blocking, W1 arch R4): CodeMapReader::caller_counts (db/facade/hook_facts.rs, batched json_each) and edge_stats_for_path_or_id (db/facade/codemap.rs) now both encode the ''distinct calls callers of a file'' semantic in SQL. A later hygiene pass could have the single-path edge stats reuse the batched caller query so one owner defines it. Budget is at the limit: about 1198 of the 1200 approved in #2126.'
    - 'W2 arch review (pass) non-blocking nits: (1) src/cli/hooks/install.rs TARGETS re-lists harness CLI names already provided by HarnessKind''s ValueEnum. Only the antigravity snippet-only row is new information. It could derive from HarnessKind::value_variants() plus one antigravity row. (2) The HookMode value_parser closure is copied verbatim in src/cli/args.rs (Init.mode) and src/cli/hooks/mod.rs (PreTool.mode). Share one parse fn. (3) acdd init --hooks silently ignores --force; add conflicts_with. (4) merge() builds mode_flag through a serde_json::to_value round-trip; an as_str on HookMode would be simpler.'
    - 'Non-blocking (integration_review R1): (1) Each live-edit (PostToolUse) now runs git diff --name-status -M over the whole worktree for rename/move credits, alongside the rev-parse and cat-file baseline reads. Polish 6a72aa56 loosened the debug latency caps 2.5x (60/100 -> 150/250 ms). Release caps (25/30 ms) are unchanged, but no gate exercised them on this run. Consider a --release benchmark check before release. (2) Run history has 4 polish commits on top of the 3 deliver commits. It is linear, with no merges, but this is more than the ''optional polish commit'' that AGENTS.md describes.'
  metrics_summary:
    decisions_count: 23
    deferred_findings_count: 7
    failed_traces: 7
    passed_traces: 59
    task_receipts_count: 3
    tasks_cancelled: 0
    tasks_completed: 3
    tasks_total: 3
    total_claims: 68
    total_review_cycles: 3
    total_traces: 73
---

# UX-006: PreToolUse enforcement hooks (all major harnesses + `lean-ctx`) and idempotent hook setup

Prose rules in `AGENTS.md` / `CLAUDE.md` achieve ~60-70% compliance over long agent sessions; models routinely fall back to raw `Grep`, full-file `Read`, `Bash(rg|cat|sed)`, or `lean-ctx` (`ctx_read`/`ctx_shell`) on indexed code and docs, burning context tokens and bypassing `pre_edit_shield`. Inspired by [`claude-code-lsp-enforcement-kit`](../../reference/related-systems.md#claude-code-lsp-enforcement-kit), this milestone pairs ACDD's existing `PostToolUse` pulse (`acdd lint --live-edit`) with a fast, single-binary Rust `PreToolUse` guard (`acdd hook pre-tool`) and one-command multi-harness setup (`acdd init --hooks`).

## Tasks in this milestone

### task: pre-edit-shield-signal-and-canonical-owners

```yaml
task_ref: pre-edit-shield-signal-and-canonical-owners
target: 'Filter pre_edit_shield rules strictly to rules whose from: selector governs the read file, fix 512-byte shield ordering so inv= and callers= are never truncated, stop CLI outline from duplicating governance.arch_rules, surface compact structural headroom (prod_lines/limit, dir_entries/limit) and active file lint counts, auto-derive a compact Canonical Owners card from active single_owner rules in code_map_overview and ClaimResp, inline compact symbol outlines for pre_task_slice.reference_patterns, never drop pre_task_slice whole (emit projected core when full slice overflows), expose live budget {max_net_loc, approved, net_loc, remaining}, modified_existing_tests, caller-ranked RRF symbols, foreign_scope_writes escalate hints, and edit_pulse ratchet findings + co-change siblings on verify'
scope:
- crates/acdd-lint/src/
- crates/acdd-index/src/
- crates/acdd-state/src/
- src/format/
- src/state_bridge/
- tests/acdd/
- tests/query_context/
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: UX-006-pre-tool-enfo-20261218150201-608017-1
  node_cursor: root:pre-edit-shield-signal-and-canonical-owners.deliver
  gate_id: deliver
  worker_id: ux006-w0-deliver-r1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: b0dbded30cc8e4daae3f22bfa382d147bec9adf1
  committed_oid: 767cca426a9e24ed705913579f31fd6c9470f663
  accepted_at: 2026-12-18T19:13:07.837Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `0` | **Budget**: `~400` net prod LOC. Keeps `ClaimResp` within `CLAIM_DEFAULT_MAX_BYTES` (`profile_gates_claim_context_window_budget_matrix` with zero omitted core slices) and resolves Fable audit G1–G10.

### task: pre-tool-hook-engine-and-declarative-matchers

```yaml
task_ref: pre-tool-hook-engine-and-declarative-matchers
target: Add `hooks:` config section (`enabled`, `mode`, `scope_guard`, optional custom tool matchers) to `acdd.yaml` schema and implement `acdd hook pre-tool [--mode block|advisory] [--surface mcp|cli]` over `open_strict_readonly_snapshot` (with `ACDD_HOOKS=off` escape hatch and automatic allow when `acdd.yaml` is absent) using a declarative tool-matcher table covering `Grep`, `Glob`, `Read`, `Bash`, `Edit`/`Write`, and third-party read/shell wrappers (`ctx_read`, `ctx_tree`, `ctx_shell`) on indexed paths/symbols and active-claim scope violations
scope:
- crates/acdd-core/src/
- crates/acdd-lint/src/
- crates/acdd-index/src/
- crates/acdd-state/src/
- src/cli/
- src/format/
- src/state_bridge/
- tests/acdd/
- tests/query_context/
depends_on:
- pre-edit-shield-signal-and-canonical-owners
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: UX-006-pre-tool-enfo-20261218150201-608017-1
  node_cursor: root:pre-tool-hook-engine-and-declarative-matchers.deliver
  gate_id: deliver
  worker_id: ux006-w1-deliver-r1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: e6f523b3e84560e852b470cb99b014eadc02efa2
  committed_oid: 57d12238f51685c53aba2830f721ab8fd52b48ce
  accepted_at: 2026-12-18T21:28:11.718Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `1` | **Budget**: `~350` net prod LOC. Normalizes hook JSON envelopes across Claude Code, Cursor, Gemini CLI / Antigravity, and Codex CLI into one pure decision function (`Allow | Advisory | Block`), reusing `open_strict_readonly_snapshot`, `pre_edit_shield`, and active-claim scope resolution without SQLite writes or Node.js dependencies.

### task: multi-harness-hook-installer-and-docs

```yaml
task_ref: multi-harness-hook-installer-and-docs
target: Add `acdd init --hooks <claude|codex|cursor|gemini|antigravity|all> [--mode block|advisory] [--dry-run]` to idempotently merge `PreToolUse` (`acdd hook pre-tool`) and `PostToolUse` (`acdd lint --live-edit`) into major harness hook configs without clobbering user entries, and document setup and escape hatches in docs/reference/, skills/acdd/, and website/
scope:
- src/cli/
- tests/acdd/
- docs/reference/
- skills/acdd/
- website/
extended_scope:
- path: crates/acdd-core/src/fs/atomic.rs
  reason: '#2142.1: installer must stage the replacement before the revision check at the publish boundary; the canonical atomic-write owner (INV-SINGLE-OWNER, ARCH-TEMPFILE-SINGLE-OWNER) needs a guarded publish instead of a duplicated staging path in src/cli'
depends_on:
- pre-tool-hook-engine-and-declarative-matchers
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: UX-006-pre-tool-enfo-20261218150201-608017-1
  node_cursor: root:multi-harness-hook-installer-and-docs.deliver
  gate_id: deliver
  worker_id: ux006-w2-deliver-r1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 045c589217060ab0fe0d2690bf042b250ea48d81
  committed_oid: 13a019185e3d79b411ad4711de286f6ba77614d1
  accepted_at: 2026-12-18T22:20:51.202Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | **Budget**: `~250` net prod LOC. Proves idempotent round-trip merging (preserving unrelated user hooks and `--dry-run` no-write safety) in table-driven CLI tests.
