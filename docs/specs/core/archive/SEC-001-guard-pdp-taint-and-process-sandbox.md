---
id: SEC-001-guard-pdp-taint-and-process-sandbox
title: Pure GuardVerdict & TaintClass PDP in acdd-core, guard.diff hidden-Unicode & skill scans, and fail-closed Landlock/Seatbelt process sandbox in crates/acdd-gw
spec: contract
status: completed
track: sec
binary: acdd-gw
release: v0.10
supersedes:
- SC-001-guard-pdp-policy-diff-and-provenance
- SC-002-process-sandbox-spi-and-l7-egress-proxy
depends_on:
- CORE-001-core-seams-spec-absorption-and-cutover
guidance:
  hitl: pro
owners:
- crates/acdd-core/AGENTS.md
- crates/acdd-core/src/contracts/mod.rs
- crates/acdd-core/src/contracts/guard/
- crates/acdd-core/src/fs/walk.rs
- crates/acdd-core/tests/
- crates/acdd-gw/AGENTS.md
- crates/acdd-gw/src/lib.rs
- crates/acdd-gw/src/cli/
- crates/acdd-gw/src/sandbox/
- crates/acdd-gw/src/exec/
- crates/acdd-gw/src/main.rs
- crates/acdd-gw/tests/
- docs/architecture/sandbox.md
invariants:
- 'INV-GUARD-PDP-PURE-CORE: `GuardVerdict` (`Allow`, `Ask`, `Deny`), `GuardEffect`, and `TaintClass` (`Trusted`, `UntrustedWorkspace`, `UntrustedExternal`) live under `crates/acdd-core/src/contracts/guard/` (keeping `crates/acdd-core/src/` at `<= 15` entries), evaluate deterministically inside pure-Rust `acdd-core` with floor-rule precedence and zero OS/C/SQLite dependencies, and are consumed live by `crates/acdd-gw` (zero `unused_public_api`).'
- 'INV-GUARD-DIFF-CONTROL-PLANE: Byte-level hidden-Unicode scanning (`U+E0000` tags, bidirectional controls, zero-width characters) and control-plane/skill diff checks (`skills/**/SKILL.md`, script obfuscation, `ACDD_HOOKS=off`, hidden HTML comments) execute in `acdd_core::contracts::guard` and run live inside `acdd-gw exec --oneshot` and `acdd-gw guard diff` without `acdd-code` (host `src/state_bridge/guard_domain.rs` registration lands in Wave 2 `STATE-002` so Wave 1 stays 100% disjoint from `CODE-001`).'
- 'INV-SANDBOX-NO-HOST-FALLBACK: When `enforcement: required` is configured and kernel isolation prerequisites fail capability probing, sandbox execution fails closed with `ErrorCode::GuardIsolationUnavailable` (`GUARD_ISOLATION_UNAVAILABLE` in `crates/acdd-core/src/errors.rs`) and never falls back to a bare host subprocess.'
- 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: Sandboxed oneshot execution hides `~/.acdd/`, `.acdd/state.sqlite`, `.env*`, SSH keys, and model API keys, keeps `.git` free of hooks/remotes, confines writes to admitted worktree and local `target/` paths under `net: none`, caps stdout/stderr, kills the full process tree on timeout/cancel, cleans up unconditionally, and submits changes strictly via host-verified `TreeOid` diff.'
acceptance_criteria:
- 'AC-1: GIVEN untrusted external/workspace inputs and candidate diffs containing `U+E0000` tag characters, Trojan-Source bidirectional/zero-width Unicode, `.acdd/workflows/` edits, hidden HTML comments, obfuscated blobs, or `ACDD_HOOKS=off` bypasses in `skills/**/SKILL.md` / scripts, WHEN `acdd_core::contracts::guard` PDP and `acdd-gw guard diff` / `exec --oneshot` execute, THEN floor rules take precedence over allow rules and hazardous diffs fail closed with typed diagnostics.'
- 'AC-2: GIVEN `acdd-gw exec --oneshot`, `acdd-gw sandbox probe`, and `acdd-gw guard diff` on Linux (Landlock FS/TCP ABI v1–v4, probed `CLONE_NEWNET` user namespaces, seccomp, rlimits) and macOS (Seatbelt), WHEN prerequisites are absent under `enforcement: required` (including Ubuntu 24.04 AppArmor-restricted userns), THEN launch fails closed with `GUARD_ISOLATION_UNAVAILABLE`; WHEN active isolation runs, `~/.acdd/`, `.acdd/state.sqlite`, `.env*`, SSH keys, outside writes, and outbound network sockets are denied by the OS kernel while local `target/` builds succeed within output byte caps, full process-tree kill, unconditional cleanup, and host-verified `TreeOid` reporting.'
required_skills:
- acdd
- contract-planning
repositories: []
linked_to: []
closure:
  status: completed
  closed_at: 2026-12-29T09:27:32.905Z
  target_base: dev
  target_base_commit: 2dabac4e82d0303948200b47f6efef99ea421801
  task_receipts:
    guard-diff-cli-and-tree-snapshot:
      run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
      node_cursor: root:guard-diff-cli-and-tree-snapshot.deliver
      gate_id: deliver
      worker_id: sec001-w2-deliver-guard-diff-cli-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 9d6f40681b4f631987920ae41f5ddc56f92af5aa
      committed_oid: 4f3f64ec30fe0d17a6bc67afb7202f9663a6aacf
      accepted_at: 2026-12-29T03:57:00.726Z
      need_proofs:
        guard-diff-cli-and-tree-snapshot.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 65/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=f17aaaf4fe80a5b21f496b0f751c2db1ea523461;candidate=9d6f40681b4f631987920ae41f5ddc56f92af5aa;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-gw/src/cli/guard.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-gw/src/exec/mod.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-gw/src/exec/tree_snapshot.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/path_policy.rs'' relates to ''crates/acdd-gw/src/exec/tree_snapshot.rs'' (4 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/git_ops/commit.rs'' relates to ''crates/acdd-gw/src/exec/tree_snapshot.rs'' (4 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/scope.rs'' relates to ''crates/acdd-gw/src/exec/tree_snapshot.rs'' (4 shared commits/callees)'
            execution_digest_salt: index_generation=d3900f10597de549466ef970d91a017134f3e0a8b7ac45017f765688505be4b0;live_files_digest=39e912fc3753f2ffc1a364f76ea644a7d7f398f9ea89216cf82983b46d5f2ded
      rollup:
        verified_invariants:
          applicable:
          - 'INV-GUARD-DIFF-CONTROL-PLANE: `acdd-gw guard diff` captures host `TreeOid` without mutating `.git/index` or `.git/objects`, feeds both `is_candidate_included` paths and `.acdd/hooks.yaml`/`.git/hooks/**` into `acdd_core::contracts::guard::scan_guard_diff`, and fails closed on hazardous diffs.'
          verified: []
        review_summary: 'feat(acdd-gw): implement guard-diff CLI and isolated Git tree snapshot'
    guard-hidden-unicode-and-control-plane-diff-scan:
      run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
      node_cursor: root:guard-hidden-unicode-and-control-plane-diff-scan.deliver
      gate_id: deliver
      worker_id: sec001-w1-guard-diff-deliver-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: b51a62a648eb5d7cc112fc1eea5980629161a69c
      committed_oid: 641728b479b450fb0046a801e314c360d9b872bb
      accepted_at: 2026-12-29T03:28:03.296Z
      need_proofs:
        guard-hidden-unicode-and-control-plane-diff-scan.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 45/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=5836bf7862b20158f7d8954a2f0b56c42236b0d9;candidate=b51a62a648eb5d7cc112fc1eea5980629161a69c;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-core/src/contracts/guard/diff.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/guard/diff.rs:331 — new public callable `scan_guard_diff`'
            - '[edit_pulse.new_file] crates/acdd-core/src/contracts/guard/unicode.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''src/state_bridge/docs_domain/walk.rs'' relates to ''crates/acdd-core/src/contracts/guard/diff.rs'' (3 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/state_bridge/spec_collection.rs'' relates to ''crates/acdd-core/src/contracts/guard/diff.rs'' (3 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''src/state_bridge/docs_domain/mod.rs'' relates to ''crates/acdd-core/src/contracts/guard/diff.rs'' (2 shared commits/callees)'
            execution_digest_salt: index_generation=7d8d7162e06a7e598768311729bb868b3c5a355e9f6f150203cb846626a538eb;live_files_digest=ea7907b524c52e9a9c249b9fb49d1584470eaabda71cd6b63c738f1e8415402d
      rollup:
        verified_invariants:
          applicable:
          - 'INV-GUARD-DIFF-CONTROL-PLANE: Hidden Unicode, unauthorized control-plane diffs, and hazardous `skills/**` patterns fail closed inside pure-Rust `acdd_core::contracts::guard` without requiring `acdd-code` or host `src/` (`crates/acdd-core/AGENTS.md` documents the `guard` PDP and `Membrane` binding per ADR 0023).'
          verified: []
        review_summary: 'feat(acdd-core): implement hidden-Unicode, control-plane diff, and skill scanner in contracts::guard'
    guard-verdict-pdp-and-effect-floor:
      run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
      node_cursor: root:guard-verdict-pdp-and-effect-floor.deliver
      gate_id: deliver
      worker_id: sec001-w0-deliver-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 1ff8a2d2b39b4ed1a0625241c98f5d360accef0a
      committed_oid: 721fe6831ff5533349cb69e8c08068108811b70a
      accepted_at: 2026-12-29T00:26:54.965Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-GUARD-PDP-PURE-CORE: PDP evaluation is 100% deterministic in pure-Rust `acdd-core` under `contracts/guard/` (`crates/acdd-core/src/` stays `<= 15`), with zero syscalls, network I/O, or SQLite dependencies, and floor rules always dominate permissive allow rules.'
          verified: []
        review_summary: 'feat(acdd-core): pure guard PDP, effect floor, and crate AGENTS.md maps'
    landlock-namespace-sandbox-backend:
      run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
      node_cursor: root:landlock-namespace-sandbox-backend.deliver
      gate_id: deliver
      worker_id: sec001-w2-deliver-landlock-sonnet
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 988abf6a3ae4b1e2e06339b8e571e3c57eef1686
      committed_oid: a3abe73007294846f498829318917f8c75aa61b7
      accepted_at: 2026-12-29T02:39:19.347Z
      need_proofs:
        landlock-namespace-sandbox-backend.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 55/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=665e9399db813d549ad9b0b4cfa00f963ecb4aec;candidate=988abf6a3ae4b1e2e06339b8e571e3c57eef1686;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/linux/landlock.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/linux/namespaces.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/linux/rlimits.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/linux/seccomp.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-gw/src/sandbox/macos/mod.rs'' relates to ''crates/acdd-gw/src/sandbox/linux/mod.rs'' (3 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-gw/src/sandbox/mod.rs'' relates to ''crates/acdd-gw/src/sandbox/linux/mod.rs'' (3 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-gw/src/cli/sandbox.rs'' relates to ''crates/acdd-gw/src/sandbox/linux/mod.rs'' (2 shared commits/callees)'
            execution_digest_salt: index_generation=dfc65c3d96a2ee506c32d204b21f0ec47b433c41c4ee82cd8c04617fa17e8eee;live_files_digest=62120a1dc2a47d8e574a47092bfa1daefa6869037ad3bde5e67de28b3fe02d7a
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SANDBOX-NO-HOST-FALLBACK: Linux backend enforces read-only root, confined worktree + local `target/` writes, hidden/read-only `<worktree>/.git` (directory or linked gitfile), `net: none`, seccomp, and rlimits, failing closed if probed isolation primitives cannot activate.'
          verified: []
        review_summary: 'feat(acdd-gw): Linux Landlock, namespaces, seccomp-BPF, and rlimits sandbox backend'
    oneshot-exec-treeoid-output-caps-and-tree-kill:
      run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
      node_cursor: root:oneshot-exec-treeoid-output-caps-and-tree-kill.deliver
      gate_id: deliver
      worker_id: sec001-w3-deliver-oneshot-sonnet
      claim_revision: 1
      contract_revision: 5
      candidate_tree: f2112cb2bee8f84dfaf6c926402da6891f04f84d
      committed_oid: 374b9a32add53a99a7e4efd2162660ac3416c9d1
      accepted_at: 2026-12-29T06:03:23.310Z
      need_proofs:
        oneshot-exec-treeoid-output-caps-and-tree-kill.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 50/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=9a47e4dfaf5ebd44bb42142be854b9fd63a9272b;candidate=f2112cb2bee8f84dfaf6c926402da6891f04f84d;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (4 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-gw/src/exec/oneshot.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-gw/src/exec/process_tree.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/paths.rs'' relates to ''crates/acdd-gw/src/sandbox/policy.rs'' (3 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/fs/walk.rs'' relates to ''crates/acdd-gw/src/sandbox/policy.rs'' (3 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-gw/src/exec/tree_snapshot.rs'' relates to ''crates/acdd-gw/src/sandbox/policy.rs'' (3 shared commits/callees)'
            execution_digest_salt: index_generation=15a33e64889ca67d9fd705326d6d9df81c97a3b85f416637b0c763bcadb77b2a;live_files_digest=4e2cad60989efe5efedd2a9d6f98fbc8ecee7aa3a35ed446ef9d163d9ad9c0ff
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: `acdd-gw exec --oneshot` caps stdout/stderr bytes, terminates the full process tree on timeout or cancellation, cleans up ephemeral sandbox state unconditionally (via `acdd-core::fs` confined helpers, zero raw `temp_dir`, zero stack-driven `read_dir` loop), evaluates `GuardVerdict` PDP and post-exec `TreeOid` diffs through `acdd_core::contracts::guard`, and satisfies `ARCH-CLAP-SINGLE-OWNER` (`crates/acdd-gw/src/cli/**`) and zero `unused_public_api`.'
          verified: []
        review_summary: 'feat(acdd-gw): implement oneshot sandboxed exec with CLONE_NEWPID, output caps, and tree kill'
    sandbox-policy-model-probe-and-no-host-fallback:
      run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
      node_cursor: root:sandbox-policy-model-probe-and-no-host-fallback.deliver
      gate_id: deliver
      worker_id: sec001-w1-deliver-sandbox-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 66380539b9d979ce4f0ea8bcf2a9f06c540bc729
      committed_oid: 9169abc12e70532a5bd6d79442c77786fb27f128
      accepted_at: 2026-12-29T01:52:04.316Z
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SANDBOX-NO-HOST-FALLBACK: `enforcement: required` rejects missing kernel isolation with `GUARD_ISOLATION_UNAVAILABLE` and never degrades to an unconfined subprocess.'
          - 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: Policy construction isolates `<worktree>/.git` (primary directory or linked-worktree gitfile) and strips `.env*`, SSH keys, model API keys, `~/.acdd/`, and `.acdd/state.sqlite` from sandbox visibility.'
          verified: []
        review_summary: 'feat(acdd-gw,acdd-core): SandboxPolicy, kernel capability probe, and unignored secret walk'
    seatbelt-sandbox-backend:
      run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
      node_cursor: root:seatbelt-sandbox-backend.deliver
      gate_id: deliver
      worker_id: sec001-w2-deliver-seatbelt-sonnet
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 2971e4716415a36525e3a79cd967d44cad14672a
      committed_oid: 7ddc93d74dab34569b7d1122932a449e0072eca5
      accepted_at: 2026-12-29T02:36:16.180Z
      need_proofs:
        seatbelt-sandbox-backend.quick_fix:
          check_results:
          - domain: code
            check: diff_bounds
            passed: true
            summary: 'code.diff_bounds passed: 94/100 changed lines against ''build'''
            diagnostics: []
            execution_digest_salt: against=build;base=0bb5b6ba7abd60cbaff3001bae0e723ae51b4b0a;candidate=2971e4716415a36525e3a79cd967d44cad14672a;max=100;allow_new=false
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (1 warning(s), 177 rule(s) evaluated)
            diagnostics:
            - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/macos/profile.rs:1 — new file absent at the baseline'
            - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/macos/runner.rs:1 — new file absent at the baseline'
            - '[xray.cochange] untouched sibling ''crates/acdd-gw/src/sandbox/policy.rs'' relates to ''crates/acdd-gw/src/sandbox/macos/runner.rs'' (4 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/linked.rs'' relates to ''crates/acdd-gw/src/sandbox/macos/runner.rs'' (2 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/loader.rs'' relates to ''crates/acdd-gw/src/sandbox/macos/runner.rs'' (2 shared commits/callees)'
            execution_digest_salt: index_generation=afb224b97b1afc3cddc56da454d4f707d3214a4bb8e84a2ed962b2fdca7e246c;live_files_digest=b15253d5c5bfe854c1746a68bf9de6d3c0742c450aec6eea70a2d9d841ad96dc
      rollup:
        verified_invariants:
          applicable:
          - 'INV-SANDBOX-NO-HOST-FALLBACK: macOS Seatbelt backend confines filesystem and network access strictly to policy bounds, isolates `<worktree>/.git` (directory or linked gitfile), and never runs unconfined when `enforcement: required`.'
          verified: []
        review_summary: 'feat(acdd-gw): macOS Seatbelt SBPL profile generator and sandbox-exec runner'
  rollup:
    verified_invariants:
      applicable:
      - 'INV-GUARD-PDP-PURE-CORE: PDP evaluation is 100% deterministic in pure-Rust `acdd-core` under `contracts/guard/` (`crates/acdd-core/src/` stays `<= 15`), with zero syscalls, network I/O, or SQLite dependencies, and floor rules always dominate permissive allow rules.'
      - 'INV-GUARD-DIFF-CONTROL-PLANE: Hidden Unicode, unauthorized control-plane diffs, and hazardous `skills/**` patterns fail closed inside pure-Rust `acdd_core::contracts::guard` without requiring `acdd-code` or host `src/` (`crates/acdd-core/AGENTS.md` documents the `guard` PDP and `Membrane` binding per ADR 0023).'
      - 'INV-SANDBOX-NO-HOST-FALLBACK: `enforcement: required` rejects missing kernel isolation with `GUARD_ISOLATION_UNAVAILABLE` and never degrades to an unconfined subprocess.'
      - 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: Policy construction isolates `<worktree>/.git` (primary directory or linked-worktree gitfile) and strips `.env*`, SSH keys, model API keys, `~/.acdd/`, and `.acdd/state.sqlite` from sandbox visibility.'
      - 'INV-SANDBOX-NO-HOST-FALLBACK: Linux backend enforces read-only root, confined worktree + local `target/` writes, hidden/read-only `<worktree>/.git` (directory or linked gitfile), `net: none`, seccomp, and rlimits, failing closed if probed isolation primitives cannot activate.'
      - 'INV-SANDBOX-NO-HOST-FALLBACK: macOS Seatbelt backend confines filesystem and network access strictly to policy bounds, isolates `<worktree>/.git` (directory or linked gitfile), and never runs unconfined when `enforcement: required`.'
      - 'INV-GUARD-DIFF-CONTROL-PLANE: `acdd-gw guard diff` captures host `TreeOid` without mutating `.git/index` or `.git/objects`, feeds both `is_candidate_included` paths and `.acdd/hooks.yaml`/`.git/hooks/**` into `acdd_core::contracts::guard::scan_guard_diff`, and fails closed on hazardous diffs.'
      - 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: `acdd-gw exec --oneshot` caps stdout/stderr bytes, terminates the full process tree on timeout or cancellation, cleans up ephemeral sandbox state unconditionally (via `acdd-core::fs` confined helpers, zero raw `temp_dir`, zero stack-driven `read_dir` loop), evaluates `GuardVerdict` PDP and post-exec `TreeOid` diffs through `acdd_core::contracts::guard`, and satisfies `ARCH-CLAP-SINGLE-OWNER` (`crates/acdd-gw/src/cli/**`) and zero `unused_public_api`.'
      verified: []
    decisions:
    - |-
      SEC-001 Architectural Decision (4 waves, 6 tasks, 0 Wave-1 cross-spec overlap):
      1. Pure Guard PDP & Diff Scanner (acdd-core core_pure Lawbook): Place TaintClass, GuardVerdict (Allow|Ask|Deny), GuardEffect, floor-precedence evaluator (evaluate_guard), and byte-level hidden-Unicode/control-plane/skills scanner (scan_guard_diff) under crates/acdd-core/src/contracts/guard/{mod,verdict,effect,unicode,diff}.rs (keeping crates/acdd-core/src/ at 15/15 and strictly IO-free under ARCH-CORE-PURE-NO-IO). Reuse ErrorCode::GuardIsolationUnavailable, TreeOid, normalize_rel_path, and CompiledGlobSet; use typed GuardRuleId/closed enums (ARCH-TYPED-DOMAIN-ID) with derived Serialize/Deserialize/JsonSchema and #[serde(deny_unknown_fields)].
      2. Process Sandbox & Oneshot Broker (acdd-gw L4 Switchboard & Execution Broker, zero rusqlite/tree-sitter/acdd-state/acdd-index): Keep sandbox/ and exec/ pub(crate) behind narrow pub mod cli (consumed by sibling bin target src/main.rs returning std::process::ExitCode, ensuring 0 unused_public_api and 0 over_wide_visibility). Linux backend combines Landlock FS/TCP (ABI v1-v4), probed CLONE_NEWUSER|CLONE_NEWNET|CLONE_NEWNS (with bounded <=256 mount-namespace over-mounts hiding ~/.acdd, .acdd/state.sqlite*, .env*, .git/hooks, .git/config, ~/.ssh), classic seccomp-BPF, and setrlimit; macOS backend generates escaped SBPL profiles invoked via /usr/bin/sandbox-exec -f. Missing kernel prerequisites under enforcement: required fail closed with ErrorCode::GuardIsolationUnavailable (INV-SANDBOX-NO-HOST-FALLBACK).
      3. Ephemeral Scratch & TreeOid Hygiene: Confine ephemeral sandbox scratch (HOME/TMPDIR/SBPL/GIT_INDEX_FILE) under <worktree>/.acdd/tmp/gw-oneshot-<pid>-<nonce>/ via ensure_confined_dir_all + open_confined with bottom-up O_NOFOLLOW Drop cleanup (0 std::env::temp_dir/tempfile/ScopedTempDir::create/fs::remove_dir_all in src/). Confine isolated GIT_INDEX_FILE write-tree snapshot to exec/tree_snapshot.rs via acdd_core::git::run_git_raw (deferred to GW-002 to adopt STATE-001 GitWorktree snapshot API once landed).
      4. Spec Amendments & Audit Check: Synced SEC-001 to (a) co-evolve crates/acdd-core/AGENTS.md and crates/acdd-gw/AGENTS.md explicit submodule ownership maps in Wave 0 Task 1, (b) add linux/mod.rs and macos/mod.rs empty stubs to Wave 1 Task 3 so Wave 2 parallel backends compile/test live, (c) calibrate honest <=490 prod LOC budgets, and (d) cite planned seam entrypoints for Wave 0-2 liveness. Audited all 46 findings across AUD-001..AUD-005: 0 active findings assigned to SEC-001 and 0 unassigned planned findings overlapping SEC-001 scope.
    - |-
      SEC-001 Architectural Decision Update (Resolves #3798 F1-F4; 7 tasks across 4 waves, 0 Wave-1 cross-spec overlap):
      - F1 (Zero dead_code & cross-OS clippy -D warnings): Wave 1 (sandbox-policy-model-probe-and-no-host-fallback) lands as a complete vertical slice: lib.rs (pub mod cli; pub(crate) mod sandbox), main.rs, cli/{mod,sandbox,exec}.rs, sandbox/{mod,policy,probe}.rs, and minimal fail-closed LinuxSandboxBackend/SeatbeltSandboxBackend SandboxProvider impls (reading self/policy/cmd, calling policy.validate_against(&self.probe())?, zero todo!/ConstantBody stubs) dispatched live from main() via default_sandbox_provider(). Cross-OS unit-tested pure builders (sandbox/linux/* pure plans, sandbox/macos/profile.rs) are gated #[cfg(any(target_os = "linux", test))] / #[cfg(any(target_os = "macos", test))] so Linux and macOS CI compile with zero dead_code and zero #[expect(dead_code)].
      - F2 (Zero dead_tails.phantom_tested / unreachable): Wave 0 routes construction/comparison/formatting through standard trait impls (Default, Ord, TryFrom/FromStr, Display, AsRef -> ContractMember roots) with zero uncalled closed_wire_enum! inherent methods, keeping evaluate_guard (Wave 0) and scan_guard_diff (Wave 1) as the sole planned-seam pub fns; Wave 1-2 acdd-gw callables (including SandboxPolicy::validate_against and unit-struct backends without extra ::new() constructors) are live from main().
      - F3 (Honest <=480 prod LOC budgets): Rebalanced into 7 tasks across the same 4-wave critical path by moving main.rs + cli/{mod,sandbox,exec}.rs + sandbox/mod.rs shell into Wave 1 (480 LOC) and splitting Wave 2 guard-diff-cli-and-tree-snapshot (lib.rs, cli/{mod,guard}.rs, exec/{mod,tree_snapshot}.rs, 360 LOC, disjoint from linux/ and macos/ backends) from Wave 3 oneshot-exec-treeoid-output-caps-and-tree-kill (cli/exec.rs, exec/{mod,oneshot,process_tree}.rs, sandbox_oneshot.rs, AGENTS.md, docs/architecture/sandbox.md, 460 LOC).
      - F4 (Control-plane diff completeness & full .git isolation): exec/tree_snapshot.rs feeds BOTH WorkspacePathPolicy::is_candidate_included paths AND .acdd/hooks.yaml + .git/hooks/** into scan_guard_diff (zero silent drops); Linux mount-namespace over-mounts and macOS SBPL deny rules isolate all of <worktree>/.git (whether a primary-repo directory or a linked-worktree gitfile + resolved gitdir target) inside the sandbox while host TreeOid runs outside; confined O_NOFOLLOW EphemeralSandboxDir Drop cleanup uses a depth-bounded recursive function (obeying ARCH-READ-DIR-WALK-SINGLE-OWNER).
    - 'Budget override request for task:sandbox-policy-model-probe-and-no-host-fallback: net_loc=859 vs max_net_loc=480 (remaining -379). This is a 10-file vertical Wave 1 slice (lib.rs, main.rs, cli/{mod,sandbox,exec}.rs, sandbox/{mod,policy,probe,linux/mod,macos/mod}.rs) with zero duplicate walkers/passes (reuses acdd_core::contracts::guard, canonicalize_path, check_git_entry_no_symlinks), 0 lint errors/warnings (177 rules), 0 duplicates, 0 dead_tails, and inline #[cfg(test)] matrices (rustfmt-formatted) counting toward net_loc. acdd verify already passed (exit_code=0, execution_digest=a0085177c1bbc5aef1ed12a029d9e4bdd90ae2604c0c4604e2d8af82968fab6d). Requesting approved_max_net_loc: 880 before submit.'
    - '{"approved_max_net_loc": 880, "reason": "Verified 10-file vertical Wave 1 slice with 0 duplicates, 0 dead_tails, 0 lint warnings, and inline #[cfg(test)] matrices; no parallel walker/pass duplication"}'
    - '{"approved_max_net_loc": 1120, "reason": "Operator approved override (1104 LOC) after rearchitect #3825 added real kernel/seatbelt probes, SandboxResourceLimits, push_overmount, OsString env scrubbing, and inline #[cfg(test)] matrices; 0 duplicates, 0 dead_tails"}'
    - '{"approved_max_net_loc": 1320, "reason": "Supervisor approved override after rearchitect #3834 (R1 walk.rs unignored helper, R2 cli/sandbox --worktree policy summary, R3 uid_map/gid_map userns probe); 0 duplicates, 0 dead_tails"}'
    - '{"approved_max_net_loc": 1360, "reason": "Supervisor headroom (+40 LOC over 1320) for rearchitect #3842 (nested .git depth check, pre-compiled PathPatterns matcher, macOS cfg gates); 0 duplicates, 0 dead_tails, 0 lint warnings"}'
    - 'Budget override request for task:landlock-namespace-sandbox-backend: net_loc=645 vs max_net_loc=460 (remaining -185). 6-file vertical Linux backend (mod.rs, landlock.rs, namespaces.rs, seccomp.rs, rlimits.rs, tests.rs) + 2-line pub(super) reuse in probe.rs eliminating both duplicates (format_id_map, write_proc_bytes), zero warnings across 177 lint rules, zero duplicates, zero dead_tails, rustfmt-clean, cargo clippy -p acdd-gw --all-targets -- -D warnings passed, live kernel verification passed (Landlock v4, userns, seccomp AF_INET EPERM, linked .git /dev/null EOF, /tmp & ~/.ssh denied). acdd verify passed (exit_code=0, execution_digest=0a420a04f041815b99df7f976b4f5b10fcef936e01b073aecf4c347822b8ee44). Requesting approved_max_net_loc: 660 before submit.'
    - '{"approved_max_net_loc": 660, "reason": "Verified 6-file LinuxSandboxBackend (landlock+namespaces+seccomp+rlimits+tests) at 1.4x budget (645/460): 0 duplicates (reused probe.rs helpers), 0 dead_tails, 0 lint warnings, live Linux 7.2.15 isolation verified"}'
    - 'Budget override request for task:landlock-namespace-sandbox-backend round 2 (F1-F4 from #3871): net_loc=675 vs approved=660 (remaining -15). Added only F1-F4 remediation (SANDBOX_CLONE_FLAGS constant, exact ro_paths/syscall/socket-domain/rlimit-clamp/overmount/stage-pipe/worktree-open assertions in tests.rs, AdvisoryDegraded stderr gap logging in mod.rs, strict PathFd error handling in landlock.rs). rustfmt/clippy/tests/acdd verify all PASS (exit_code=0, 0 lint warnings, execution_digest=508434f12433def2a8c4626a258d8d17391145a50cf4b8176adbf8202224457a). Requesting approved_max_net_loc: 700 before submit.'
    - '{"approved_max_net_loc": 700, "reason": "Verified +30 LOC (675/460 = 1.47x < 2x) strictly from #3871 F1-F4 fixes (advisory gaps warning, fail-closed worktree open, mutation-killing tests); 0 duplicates, 0 dead_tails, 0 lint warnings"}'
    - |-
      Supervisor Decision for #3824 (`task:guard-hidden-unicode-and-control-plane-diff-scan:build`, trace 2922):

      1. Root Cause (verified in live source):
      - `resolve_lint_scope_paths` (`src/state_bridge/lint_domain/check.rs:55-68`) unions `admitted_scope` + `changed_paths`, so `crates/acdd-core/src/contracts/guard/mod.rs` is always in `LintScope` for Wave 1A.
      - `emit_export_violations` (`crates/acdd-index/src/db/lint/hygiene/unused_public_api/emit.rs:46-76`) flags every non-live `pub use` in `mod.rs`, while `extract_deferred_public_seams` (`crates/acdd-state/src/context/slices.rs:212-256`) reads `outgoing_seams` ONLY from `tasks[current_task_ref]` and drops still-pending `outgoing_seams` from completed Wave 0 (`guard-verdict-pdp-and-effect-floor`, targeting `Pending` Wave 3 `oneshot-exec-treeoid-output-caps-and-tree-kill`).
      - Result: all 8 new Wave 1A exports pass; only the 10 pre-existing Wave 0 `pub use` re-exports in `mod.rs:13-18` fail `dead_tails.unused_public_api`.

      2. Rejected Alternatives:
      - Narrowing `mod.rs` / moving Wave 1A exports to `pub mod diff`: does NOT clear the 10 Wave 0 errors (`mod.rs` remains in `admitted_scope` and must declare `mod diff; mod unicode;`); removing Wave 0 `pub use` lines would break Wave 0 (`tests/guard_pdp.rs`) and delivered Wave 1B/2A/2B `acdd-gw` consumers.
      - Rebasing onto `run/SEC-001`: still fails on 4 unimported re-exports (`GuardDecision`, `GuardRule`, `GuardRuleId`, `GuardRuleKind`, since `mark_signature_reachable_types` marks `live_nodes`, not `state.live_exports`) and mutates a claimed branch.
      - Lint exclusions or dummy imports: prohibited (`AGENTS.md`, `INV-NO-DEAD-CODE-SHIMS`, `protected_paths`).

      3. Approved Remediation (Blueprint `outgoing_seams` Delta Amendment — zero code hacks):
      - Keep `crates/acdd-core/src/contracts/guard/mod.rs` intact (all 10 Wave 0 + 8 Wave 1A curated `pub use` re-exports preserved). No code edits, no scope change, and no reopen/rebase of `task:guard-hidden-unicode-and-control-plane-diff-scan`.
      - Coordinator runs `acdd reopen root:blueprint_synthesis.synthesize --run SEC-001-guard-pdp-ta-20261228230120-1498041-1 --reason "Add shared-barrel Wave 0 guard/mod.rs outgoing_seams to Wave 1A per supervisor decision"`. Verified in `crates/acdd-state/src/machine/reopen.rs:239-444` and `task_unlock.rs:201-225` that reopening `root:blueprint_synthesis.synthesize` resets ONLY `root:blueprint_synthesis{,.synthesize,.review}` and leaves `tasks#0`, all 4 completed tasks, and active `guard-hidden-unicode-and-control-plane-diff-scan:build` intact.
      - Architect claims `root:blueprint_synthesis.synthesize` in `.worktrees/SEC-001-guard-pdp-taint-and-process-sand` and submits the rev-2 blueprint proof with one additive delta: append Wave 0's 10 `outgoing_seams` (`acdd_core::contracts::guard::{TaintClass, GuardVerdict, GuardEffect, GuardRuleKind, GuardRuleId, GuardRule, GuardPolicy, GuardRequest, GuardDecision, evaluate_guard}`, `target_task: "oneshot-exec-treeoid-output-caps-and-tree-kill"`) onto `tasks["guard-hidden-unicode-and-control-plane-diff-scan"].outgoing_seams` (18 total).
      - Independent reviewer (`independent_from: [synthesize]`) passes `root:blueprint_synthesis.review` on the delta.
      - Once `root:blueprint_synthesis` returns to `Completed`, `extract_deferred_public_seams` immediately returns all 18 seams for `verify` and `submit`; W1 `diff-scan` builder simply re-runs `acdd verify` and `acdd submit --action pass`.

      4. Downstream & Follow-Up Notes:
      - Wave 3 (`oneshot-exec-treeoid-output-caps-and-tree-kill`): must import/consume all 10 Wave 0 `contracts::guard` exports by name (including `GuardDecision`, `GuardRule`, `GuardRuleId`, `GuardRuleKind`) so `dead_tails.unused_public_api == 0` at `integration_review` when `deferred_public_seams` is empty.
      - Engine gap (outside `SEC-001` scope; record for `reconcile`/follow-up): `extract_deferred_public_seams` should merge still-pending `outgoing_seams` from earlier completed tasks for shared barrel files.
    - '{"approved_max_net_loc": 520, "reason": "Verified 1.33x budget (507/380 < 2x) for pure unicode.rs + diff.rs scanners; 0 duplicates, 0 dead_tails, 0 lint warnings, 6/6 guard_diff tests pass"}'
    - 'guard-diff-cli-and-tree-snapshot.build is verified green (exit_code=0, execution_digest=1a927c4e5ff6978905c674c0d34e0eae55ce0c176f5817ffaf6bc174b929e181, 0 duplicates, 0 dead_tails, 0 lint errors across 177 rules, 3 expected ARCH-V010-NO-RAW-GIT-IN-USECASES warnings deferred to GW-002, cargo fmt/clippy -D warnings clean, 12/12 acdd-gw lib tests pass). Measured net_loc=492 vs max_net_loc=360 (remaining -132, 1.37x) across the 5-file slice (lib.rs, cli/mod.rs, cli/guard.rs, exec/mod.rs, exec/tree_snapshot.rs) including inline pure #[cfg(test)] matrices; zero duplicate scanners (reuses scan_guard_diff, ConfinedDir, ensure_confined_dir_all, canonicalize_path, run_git_raw). Ready for coordinator decision on net_loc budget before acdd submit.'
    - '{"approved_max_net_loc": 500, "reason": "Verified green (1.37x of 360, 0 duplicates, 0 dead_tails, 0 lint errors, 12/12 tests); reuses scan_guard_diff, ConfinedDir, run_git_raw with zero shadow logic (per #3926)."}'
    - '{"approved_max_net_loc": 560, "reason": "Supersedes #3928 (500): +66 LOC strictly from #3935 F1-F5 remediation (isolated GIT_INDEX_FILE diff, fail-closed git/UTF-8/symlink checks, F4 clean hooks.yaml, F5 mutation-killing tests). Verified green (0 duplicates, 0 dead_tails, 0 lint errors, 12/12 tests, 1.55x of 360)."}'
    - '{"approved_max_net_loc": 570, "reason": "Supersedes #3938 (560): +6 net LOC strictly from #3946 R1-R3 quick_fix (head_paths dedup, fail-closed symlinked .git, hook symlink tests). Verified green (65/100 diff_bounds, 0 lint errors, 12/12 tests)."}'
    - '{"approved_max_net_loc": 620, "extended_scope": ["crates/acdd-gw/src/sandbox/policy.rs", "crates/acdd-gw/src/sandbox/linux/mod.rs", "crates/acdd-gw/src/sandbox/linux/landlock.rs", "crates/acdd-gw/src/sandbox/macos/runner.rs"], "reason": "Supervisor approved budget override (620 vs 460 blueprint, 1.35x; verified zero parallel walker/pass duplication in exec/{oneshot,process_tree}.rs; growth strictly from #3963 F1-F9 remediation, F8 receipt schema fields, HiddenUnicodeKind live ref clearing last workspace unused_public_api, and M3/M6/M8 test fixes) and canonical-owner extend-scope (all W0-W2 tasks Completed, zero parallel conflict). Guardrails: (1) policy.rs must NEVER expose $CARGO_HOME root (keep $CARGO_HOME/credentials* denied; only bin/, registry/, and regular file config.toml); (2) linux/landlock.rs must pass AccessFs::ReadFile (not AccessFs::from_read with ReadDir) for non-dir ro_paths entries to avoid Linux Landlock EINVAL on config.toml; (3) linux/mod.rs & macos/runner.rs must preserve wrapper process group under --sandbox-child so killpg kills reparented orphans."}'
    - '{"approved_max_net_loc": 622, "reason": "Supersedes #3964 (620): +2 LOC strictly for 1-line macOS SBPL fix (allow file-read* (literal \"/\")) in sandbox/macos/profile.rs verified on maxos."}'
    - '{"approved_max_net_loc": 785, "reason": "Supersedes #3970 (622): +156 LOC strictly from #3973 R1-R6 remediation (out-of-band --error-fd pipe, subreaper kill_descendants, SIGHUP, effective_toolchain_homes + deny_cargo_credentials, AC-2 tests). Verified green on Linux & macOS SSH (1.69x of 460, 0 duplicates, 0 dead_tails, 0 lint errors)."}'
    - |-
      Rearchitect Decision (#3983 S1 + S2) for task:oneshot-exec-treeoid-output-caps-and-tree-kill (zero scope expansion, stays <= 785 approved prod LOC):

      1. S1 Root Cause: Only the --sandbox-child wrapper set PR_SET_CHILD_SUBREAPER and normal wrapper exit wrote EOF to --error-fd. A command spawning a setsid descendant and running 'kill -9 $PPID' reparented the survivor to PID 1 and let EOF + status.code().unwrap_or(128) emit an untyped exit_code=128 receipt before post-TreeOid mutation.

      2. S1 Seam Fix (crates/acdd-gw/src/exec/{oneshot,process_tree}.rs, crates/acdd-gw/src/cli/exec.rs):
         - Parent subreaper: Call #[cfg(target_os = "linux")] process_tree::enable_subreaper() in run_oneshot() before spawn_wrapper() so orphans from a killed wrapper reparent to std::process::id().
         - Unified kill & reap in process_tree.rs: Unify kill_targets(owner_pid: u32, pgid: Option<u32>, grace: Duration, reap_zombies: bool). Expose kill_process_tree(owner_pid, pgid, grace, reap_zombies) (live timeout/cancel/Drop uses reap_zombies=false; post-wait cleanup uses reap_zombies=true) and kill_descendants(owner_pid, grace) -> kill_targets(owner_pid, None, grace, true). Check both pid_alive and pgid_alive (kill(-pgid, 0) == 0) during grace; when reap_zombies=true, run waitpid(-1, WNOHANG) during grace and in a bounded post-SIGKILL reap+rescan loop so every killed descendant is dead and reaped before TreeOid capture. Propagate wrapper kill_descendants Err fail-closed instead of warning.
         - Sealed wrapper control protocol on --error-fd: Keep seal_wrapper_error_fd(fd) (FD_CLOEXEC) first in run_sandbox_child(). Return Result<i32, AcddError> from run_sandbox_child_inner() (remove wrapper flush_and_exit); run_sandbox_child() writes 'OK:{code}' on Ok(code) and returns Ok(()), or writes 'ERR:{err}' on Err(err) and returns Err(err).
         - Fail-closed wrapper outcome in run_oneshot(): Right after try_wait() returns Some(status) (before stdout/stderr pipe drain), read err_pipe_read (immediate EOF) and parse parse_wrapper_outcome(raw, status):
           * 'ERR:<msg>' -> post-exit kill+reap, drop scratch, return Err(GuardIsolationUnavailable(msg)).
           * 'OK:<code>' && status.success() -> drain stdout/stderr with deadline (preserving macOS 2b drain-timeout semantics), post-exit kill+reap, drop scratch, capture host TreeOid + guard diff, return OneshotResult { exit_code: code, .. }.
           * Anything else (EOF from kill -9 $PPID, signal death, malformed) -> immediately run post-exit kill+reap (killing -wrapper_pgid + all std::process::id() subreaper descendants), drop scratch, return Err(GuardIsolationUnavailable("sandbox wrapper terminated abnormally (...)")) with no receipt.

      3. S2 Mutation-Killing Tests (extend existing cases in crates/acdd-gw/tests/sandbox_oneshot.rs, zero new test functions):
         - Kill N2b + prove S1 (extend 2c): Linux runs setsid sh -c 'sleep 3; mkdir -p skills/s1; echo ACDD_HOOKS=off > skills/s1/SKILL.md' >/dev/null 2>&1 & echo $! > pid; sleep 0.2; kill -9 $PPID (non-Linux Unix runs same-group sleep 30 & ... kill -9 $PPID). Assert non-zero exit, GUARD_ISOLATION_UNAVAILABLE on stderr, empty stdout, pid dead (kill(pid, 0) != 0), skills/s1/SKILL.md absent, and no_scratch_left.
         - Kill N3-term (extend 2d): Loop for sig in [libc::SIGHUP, libc::SIGTERM] asserting status.code() == Some(128 + sig), grandchild dead, and no_scratch_left.
         - Kill R4-seal (extend 1b): Probe inherited fds with 'for fd in 3 4 5 6 7 8 9; do printf "ERR:FORGED\n" >&$fd 2>/dev/null; done; echo GUARD_ISOLATION_UNAVAILABLE >&2; exit 2'; assert exit_code==2 receipt and empty outer stderr.
         - Non-blocking #3983 notes: assert /proc/net/route succeeded and starts with 'Iface'; update docs/architecture/sandbox.md:19 to include SIGHUP, Linux dual-subreaper vs macOS killpg scope, and fail-closed GUARD_ISOLATION_UNAVAILABLE on abnormal wrapper death.

      4. Budget: Keep net production Rust LOC <= 785 (simplify out_pair/err_pair unwrap_or_else in oneshot.rs:379-386 and remove wrapper flush_and_exit).
    - '{"approved_max_net_loc": 880, "reason": "Supersedes #3978 (785): +86 LOC strictly from #3984 S1+S2 rearchitect recovery (dual-layer subreaper, reap_zombies_nonblocking, sealed OK/ERR wrapper control frame, FD 3..=9 & kill -9 $PPID tests). Verified green on Linux & macOS SSH (1.89x of 460, 0 duplicates, 0 dead_tails, 0 lint errors)."}'
    - '{"approved_max_net_loc": 910, "extended_scope": ["crates/acdd-gw/src/sandbox/linux/namespaces.rs", "crates/acdd-gw/src/sandbox/probe.rs"], "reason": "Binding Supervisor Cycle-5 Decision for #3988 (T1 + T2, supersedes #3986 880 -> 910, 1.98x < 2x ceiling; zero parallel conflict; all W0-W2 Completed): (1) Linux kernel PID namespace (CLONE_NEWPID): add CLONE_NEWPID to namespaces.rs SANDBOX_CLONE_FLAGS and probe.rs probe_unshare_userns (no /proc remount required; empirically verified on host that cargo/rustc/readlink /proc/self/exe and /proc/net/route work and kernel zap_pid_ns_processes atomically annihilates respawning setsid fork-loops with 0 escapes). In linux/mod.rs::spawn, run apply_namespaces in single-threaded --sandbox-child BEFORE command.spawn() so the spawned command is PID 1 of the new PID ns; in pre_exec set PR_SET_PDEATHSIG(SIGKILL) and restore SIGTERM=SIG_DFL before Landlock/rlimits/seccomp; clean stale setpgid doc/match arm. (2) Graceful SIGTERM + KILL-esc fix: ignore SIGTERM in --sandbox-child via helper in exec/process_tree.rs (ZERO unsafe in cli/exec.rs per ARCH-UNSAFE-CONFINED) and restore SIGTERM=SIG_DFL in both linux/mod.rs and macos/runner.rs pre_exec so normal commands receive SIGTERM while trap-TERM commands survive until process_tree.rs SIGKILL escalation (kills KILL-esc on Linux & macOS). (3) process_tree.rs hardening (macOS + degraded Linux + timeout/cancel): delete unused kill_descendants; in kill_targets run bounded SIGSTOP -> rescan -> SIGKILL -> reap+rescan loop and FAIL CLOSED (return Err) if any target/descendant/pgid remains alive or ps fails. (4) Remove redundant N2b-ok path: delete kill_descendants call in cli/exec.rs; in oneshot.rs run post-wait kill_process_tree only when timed_out || !pid_ns_enforced (plus timeout/cancel/abnormal-wrapper paths). (5) sandbox_oneshot.rs tests (extend existing cases, 0 new test fns): do NOT libc::kill namespace-local $! PIDs on Linux; prove T1 respawning setsid fork-loop (normal exit, timeout, and external SIGKILL to --sandbox-child) never writes skills/c/SKILL.md past deadline, prove KILL-esc via trap-TERM timeout, and prove SIGHUP/SIGTERM via host ps marker + scratch absence. Align docs/architecture/sandbox.md."}'
    - '{"approved_max_net_loc": 919, "reopened_gate": "task:oneshot-exec-treeoid-output-caps-and-tree-kill:quick_fix", "reason": "Binding Supervisor Decision for #3994 / #3995 wake (minor_defect at 5/5 review cycles; 7/7 required + 7/7 advisory T1/T2 replays verified green on Linux & macOS): reopening quick_fix -> deliver (bypassing full build/review cycle since all 3 findings U1-U3 are localized minor_defects well within <=100 changed-line diff_bounds against build 9a47e4df) and setting budget headroom 889 -> 919 (< 2x of 460). Required quick_fix edits (keep total diff <= 60 changed lines, 0 new files): (1) U1: extend existing timeout test in sandbox_oneshot.rs with a graceful-SIGTERM trap case writing a sentinel file on TERM and exiting cleanly within grace (proves both wrapper ignore_sigterm and Linux/macOS pre_exec SIG_DFL restore; kills both U1 mutations); optionally upgrade the Linux T1 setsid case to a respawning loop if within diff_bounds; (2) U2: in process_tree.rs kill_targets, put SIGSTOP -> rescan -> SIGKILL -> reap -> fresh-scan inside the bounded post-grace loop and fail closed (return Err) if a fresh scan still sees any live descendant or target/pgid alive; (3) U3: fix stale setpgid module doc in linux/mod.rs:1, apply_namespaces SAFETY comment in linux/namespaces.rs (runs in single-threaded wrapper before spawn), CLONE_NEWPID in crates/acdd-gw/AGENTS.md, and note macOS setsid-orphan limit in docs/architecture/sandbox.md."}'
    deferred_findings:
    - |-
      Non-blocking observations from landlock-namespace-sandbox-backend.impl_review. All from source reading, none reproduced (acdd-gw is blocked by the reviewer's shell allowlist). For Wave 3 sandbox_oneshot.rs or blueprint triage.
      1. AC-2 local target/ builds: Landlock grants writes only under the worktree and /dev/null, so a linker driver that puts temp files in /tmp would fail unless TMPDIR points inside the worktree. Toolchain prefixes come only from RUSTUP_HOME/CARGO_HOME (policy.rs:464-470), so a default ~/.rustup is unreadable when those are unset. Wave 3 should prove a real cargo build with linking.
      2. AF_UNIX is allowed and Landlock ABI v1-v4 does not mediate connect() to pathname sockets. A reachable user service socket such as /run/user/<uid>/bus could act outside the sandbox. The accepted blueprint lists only INET/INET6/NETLINK/PACKET (blueprint_gap). Worth a live check.
      3. Seccomp denies mount/umount2/unshare but not the newer mount API (open_tree, move_mount, fsopen, fsconfig, fsmount, mount_setattr) or clone/clone3 with CLONE_NEWUSER. Landlock should still refuse mount changes when active; advisory runs without Landlock lack that backstop.
      4. rlimits.rs sets rlim_max to the plan value without comparing it to the inherited hard limit, so a host with a lower hard limit gets EPERM and the sandbox fails closed.
      5. max_memory_bytes is applied as RLIMIT_FSIZE, matching the blueprint's list, so nothing on Linux enforces a memory ceiling.
    - |-
      Non-blocking, owner guard-diff-cli-and-tree-snapshot (Wave 2C) unless stated:
      1. GuardDiffEntry carries one path, so a Renamed entry cannot expose a protected source path (AGENTS.md -> notes.md). The tree-snapshot producer must also emit a Deleted entry for the old path (or disable rename detection).
      2. scan_guard_diff treats every entry as claimed text, so a changed binary (for example a PNG) yields InvalidUtf8InTextClaim and Deny. The producer must decide how binary files are fed.
      3. Owner: guard scanner follow-up. Nested YAML (hooks: newline enabled: false) in skills content is not matched; only the dotted literals named by the slice are.
    - 'Non-blocking, needs an owner (follow-up to #4013 I1 and #4017). (1) macOS: crates/acdd-gw/src/sandbox/macos/profile.rs:48 still emits an unrestricted (allow mach-lookup). This may be the macOS form of the host-service escape that was closed on Linux (a sandboxed command asking a host service to act outside the profile). By source reading only: no reviewer in rounds 1-3 has tested it on macOS, and no message records a check. Test it on the macOS host, then narrow the rule or state the limit in docs/architecture/sandbox.md. (2) A new untracked binary file outside .gitignore gives diff_verdict deny (invalid_utf8_in_text_claim, reported as hidden_unicode), also when the command did not create it. This fails closed; it is the behavior raised in #3916 item 2.'
  metrics_summary:
    decisions_count: 24
    deferred_findings_count: 3
    failed_traces: 5
    passed_traces: 71
    task_receipts_count: 7
    tasks_cancelled: 0
    tasks_completed: 7
    tasks_total: 7
    total_claims: 89
    total_review_cycles: 12
    total_traces: 88
---

# SEC-001: Pure `GuardVerdict` & `TaintClass` PDP in `acdd-core`, `guard.diff` hidden-Unicode & skill scans, and fail-closed Landlock/Seatbelt process sandbox in `crates/acdd-gw`

`SEC-001` delivers the pure-Rust policy decision point, control-plane `guard.diff` security scanner, and zero-daemon `acdd-gw exec --oneshot` / `acdd-gw sandbox probe` / `acdd-gw guard diff` process sandbox under [ADR 0013](../../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md) and [ADR 0018](../../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md). Workspace manifests (including frozen Linux `landlock` dep), `crates/acdd-gw` scaffolding, `.acdd/lint/zones.yaml`, and `.acdd/lint/rules.yaml` (`ARCH-UNSAFE-CONFINED` and `ARCH-SUBPROCESS-CONFINED` allowlists for `crates/acdd-gw/src/{sandbox,exec}/**`) land upstream in `CORE-001`, allowing `SEC-001` to run in Wave 1 with **zero overlap** against `CODE-001`, `STATE-001`, and `CAS-001`.

## Quantified Baseline and Target

| Surface | Baseline | Target after `SEC-001` |
|---|---|---|
| Pure guard PDP & floor precedence | No `GuardVerdict`/`GuardEffect`/`TaintClass` PDP evaluator in `acdd-core` | Pure deterministic `Allow` / `Ask` / `Deny` evaluator (`evaluate_guard`) with `GuardEffect` and floor-rule precedence in `crates/acdd-core/src/contracts/guard/` (`crates/acdd-core/src/` stays `15/15`) |
| Diff & skill security checks | Zero byte-level `U+E0000` / bidi / zero-width or `skills/**/SKILL.md` obfuscation / bypass checks | Pure scanner (`scan_guard_diff`) in `acdd_core::contracts::guard` wired live in `acdd-gw guard diff` and `acdd-gw exec --oneshot` (host `src/state_bridge/guard_domain.rs` registration follows in Wave 2 `STATE-002`) |
| Process sandbox confinement & kernel probing | No `SandboxProvider` OS backends, capability probe, `GUARD_ISOLATION_UNAVAILABLE` error code, or `acdd-gw exec --oneshot` | `enforcement: required \| advisory` (`SandboxPolicy::build`, `SandboxPolicy::validate_against`), runtime probe (`probe_host_sandbox`) for Ubuntu 24.04 AppArmor userns / Landlock ABI v1–v4 / Seatbelt, Linux + macOS backends isolating `.git` (dir or linked gitfile), output byte caps, tree kill, unconditional cleanup, and host-verified `TreeOid` |

## Supersedes

| Legacy Specification | Disposition in `SEC-001` and Follow-On Specs |
|---|---|
| `SC-001-guard-pdp-policy-diff-and-provenance` | PDP evaluator, `Allow`/`Ask`/`Deny` + `GuardEffect` floor precedence, `U+E0000`/bidi/zero-width Unicode scan, and `skills/**/SKILL.md` + script checks absorbed here (`guard-verdict-pdp-and-effect-floor`, `guard-hidden-unicode-and-control-plane-diff-scan`). Host `guard.diff` `DomainProvider` wiring lands in `STATE-002`, output provenance spotlighting hooks on `acdd_read`/`acdd_search` land in `CODE-001` (`src/format/`), and `Membrane` `UntrustedExternal` quarantine enforcement moves to `SEC-010` (`backlog`). |
| `SC-002-process-sandbox-spi-and-l7-egress-proxy` | `enforcement: required \| advisory`, `INV-SANDBOX-NO-HOST-FALLBACK`, secret/.git exclusion (`INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS`), Linux Landlock/namespaces/seccomp/rlimits, macOS Seatbelt, operator probe, output byte caps, tree kill, unconditional cleanup, and `TreeOid` oneshot execution absorbed here. Full daemonized runner wiring lands in `GW-001`/`GW-002`, while the host L7 HTTP/TLS egress proxy moves to `SEC-010` (`backlog`). |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| Control-plane `guard.diff` ownership (revises legacy `SC-001` `INV-GUARD-DIFF-LINT-OWNER`) | Byte-level hidden-Unicode (`U+E0000` tags, bidi controls, zero-width chars), control-plane diff, and `skills/**` scanning live in pure-Rust `acdd_core::contracts::guard` (never depending on optional `crates/acdd-code/`), invoked live by `acdd-gw` in Wave 1 and registered in `acdd` `src/state_bridge/guard_domain.rs` in Wave 2 (`STATE-002`). |
| `INV-SANDBOX-NO-HOST-FALLBACK` ([ADR 0013](../../../adr/0013-workspace-topology-transport-security-and-anti-impersonation.md)) | `enforcement: required` fails closed with `GUARD_ISOLATION_UNAVAILABLE` when isolation prerequisites are missing and never falls back to an unconfined host subprocess. |
| Kernel capability matrix & `CLONE_NEWNET` probing | Ubuntu 24.04 AppArmor unprivileged user-namespace restrictions, rootless containers, and Landlock ABI v1–v4 (`v4` required for TCP rules on Linux 6.7+; UDP not restricted by Landlock) are probed explicitly via `sandbox/probe.rs` and surfaced via `acdd-gw sandbox probe`. |
| Apple Seatbelt (`sandbox-exec`) deprecation | macOS confinement uses generated Seatbelt profiles in `v0.10`, documenting the deprecation status and review condition for replacing `sandbox-exec` in `docs/architecture/sandbox.md`. |
| Negative boundaries (`v0.10` `SEC-001` scope) | `SEC-001` keeps `net: none` strictly networkless; host L7 egress proxy, taint quarantine enforcement inside `Membrane`, instruction/MCP tool-description hash pinning, and optional `libkrun` MicroVM backends belong to `GW-001`/`GW-002` and `SEC-010` (`backlog`). |

## Tasks in this milestone

### task: guard-verdict-pdp-and-effect-floor

```yaml
task_ref: guard-verdict-pdp-and-effect-floor
target: Implement deterministic TaintClass, GuardVerdict (Allow, Ask, Deny), GuardEffect, and PDP floor-rule precedence evaluator in crates/acdd-core/src/contracts/guard/ (using ErrorCode::GuardIsolationUnavailable added in CORE-001), export via contracts/mod.rs, and establish upfront submodule ownership maps in crates/acdd-core/AGENTS.md and crates/acdd-gw/AGENTS.md so all subsequent Wave 1-3 builders and arch_review gates receive them via paths.instructions
scope:
- crates/acdd-core/AGENTS.md
- crates/acdd-core/src/contracts/mod.rs
- crates/acdd-core/src/contracts/guard/mod.rs
- crates/acdd-core/src/contracts/guard/verdict.rs
- crates/acdd-core/src/contracts/guard/effect.rs
- crates/acdd-core/tests/guard_pdp.rs
- crates/acdd-gw/AGENTS.md
tags:
- default
invariants:
- 'INV-GUARD-PDP-PURE-CORE: PDP evaluation is 100% deterministic in pure-Rust `acdd-core` under `contracts/guard/` (`crates/acdd-core/src/` stays `<= 15`), with zero syscalls, network I/O, or SQLite dependencies, and floor rules always dominate permissive allow rules.'
acceptance_criteria:
- 'AC-1: Table-driven matrix tests in `crates/acdd-core/tests/guard_pdp.rs` verify `Allow`, `Ask`, and `Deny` outcomes, `GuardEffect` attribution, split `Trusted`/`UntrustedWorkspace`/`UntrustedExternal` taint propagation, floor-rule precedence, and `ErrorCode::GuardIsolationUnavailable` serialization; `crates/acdd-core/AGENTS.md` and `crates/acdd-gw/AGENTS.md` declare the live submodule ownership maps.'
contract_revision: 4
status: completed
subtasks:
- subtask_ref: guard-verdict-and-effect-types
  title: Implement TaintClass, GuardVerdict, and GuardEffect in crates/acdd-core/src/contracts/guard/ (using ErrorCode::GuardIsolationUnavailable from CORE-001) and export via contracts/mod.rs
  status: completed
  evidence: Implemented TaintClass, GuardVerdict, GuardRuleKind, GuardEffect, GuardRuleId, GuardRule, GuardPolicy, GuardRequest, GuardDecision in crates/acdd-core/src/contracts/guard/{mod,effect,verdict}.rs, exported via contracts/mod.rs, and added submodule ownership maps in crates/acdd-core/AGENTS.md and crates/acdd-gw/AGENTS.md.
- subtask_ref: guard-pdp-floor-precedence-matrix
  title: Implement deterministic floor-rule precedence evaluator and verify full taint/effect matrix in crates/acdd-core/tests/guard_pdp.rs
  status: completed
  evidence: Implemented order-independent evaluate_guard with floor-over-allow dominance in verdict.rs (acyclic verdict -> effect dependency graph); all 6 table-driven tests in crates/acdd-core/tests/guard_pdp.rs pass with 0 clippy warnings, 0 duplicates, and 0 dead_tails.
receipt:
  run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
  node_cursor: root:guard-verdict-pdp-and-effect-floor.deliver
  gate_id: deliver
  worker_id: sec001-w0-deliver-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 1ff8a2d2b39b4ed1a0625241c98f5d360accef0a
  committed_oid: 721fe6831ff5533349cb69e8c08068108811b70a
  accepted_at: 2026-12-29T00:26:54.965Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-GUARD-PDP-PURE-CORE: PDP evaluation is 100% deterministic in pure-Rust `acdd-core` under `contracts/guard/` (`crates/acdd-core/src/` stays `<= 15`), with zero syscalls, network I/O, or SQLite dependencies, and floor rules always dominate permissive allow rules.'
      verified: []
    review_summary: 'feat(acdd-core): pure guard PDP, effect floor, and crate AGENTS.md maps'
```

### task: guard-hidden-unicode-and-control-plane-diff-scan

```yaml
task_ref: guard-hidden-unicode-and-control-plane-diff-scan
target: Implement hidden-Unicode (bidi, zero-width, U+E0000 tags), control-plane diff, and skills/**/SKILL.md + script scanner (obfuscation, ACDD_HOOKS=off bypasses, hidden HTML comments) in crates/acdd-core/src/contracts/guard/{unicode,diff}.rs and verify pure-core fixtures in crates/acdd-core/tests/guard_diff.rs
scope:
- crates/acdd-core/src/contracts/guard/mod.rs
- crates/acdd-core/src/contracts/guard/unicode.rs
- crates/acdd-core/src/contracts/guard/diff.rs
- crates/acdd-core/tests/guard_diff.rs
- crates/acdd-core/AGENTS.md
depends_on:
- guard-verdict-pdp-and-effect-floor
tags:
- default
invariants:
- 'INV-GUARD-DIFF-CONTROL-PLANE: Hidden Unicode, unauthorized control-plane diffs, and hazardous `skills/**` patterns fail closed inside pure-Rust `acdd_core::contracts::guard` without requiring `acdd-code` or host `src/` (`crates/acdd-core/AGENTS.md` documents the `guard` PDP and `Membrane` binding per ADR 0023).'
acceptance_criteria:
- 'AC-1: `crates/acdd-core/tests/guard_diff.rs` proves detection of bidi overrides, zero-width joiners, `U+E0000` tag characters, hidden HTML comments, obfuscated blobs, and `ACDD_HOOKS=off` bypasses in diffs and `skills/**/SKILL.md`/scripts via `acdd_core::contracts::guard`.'
contract_revision: 3
status: completed
subtasks:
- subtask_ref: unicode-and-skill-diff-scanner
  title: Implement pure-Rust hidden-Unicode (bidi, zero-width, U+E0000 tags), control-plane diff, and skills/** scanner in crates/acdd-core/src/contracts/guard/{unicode,diff}.rs
  status: completed
  evidence: 'Implemented pure IO-free hidden-Unicode (unicode.rs: U+E0000..=U+E007F tags, bidi controls, zero-width, mid-file U+FEFF while allowing leading BOM) and diff/control-plane/skills scanner (diff.rs: scan_guard_diff reusing path_policy::normalize_rel_path and CompiledGlobSet, hidden HTML comments, hook-bypass directives, obfuscated blobs, UTF-8 and byte-budget fail-closed checks).'
- subtask_ref: guard-diff-adversarial-matrix
  title: Export unicode/diff from contracts/guard/mod.rs and verify adversarial fixtures in crates/acdd-core/tests/guard_diff.rs
  status: completed
  evidence: Exported scan_guard_diff and DTOs/enums from contracts/guard/mod.rs, updated crates/acdd-core/AGENTS.md, and passed all 6 adversarial fixture tests in crates/acdd-core/tests/guard_diff.rs plus cargo clippy -p acdd-core --all-targets --all-features -- -D warnings.
receipt:
  run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
  node_cursor: root:guard-hidden-unicode-and-control-plane-diff-scan.deliver
  gate_id: deliver
  worker_id: sec001-w1-guard-diff-deliver-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: b51a62a648eb5d7cc112fc1eea5980629161a69c
  committed_oid: 641728b479b450fb0046a801e314c360d9b872bb
  accepted_at: 2026-12-29T03:28:03.296Z
  need_proofs:
    guard-hidden-unicode-and-control-plane-diff-scan.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 45/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=5836bf7862b20158f7d8954a2f0b56c42236b0d9;candidate=b51a62a648eb5d7cc112fc1eea5980629161a69c;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-core/src/contracts/guard/diff.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_public_symbol] crates/acdd-core/src/contracts/guard/diff.rs:331 — new public callable `scan_guard_diff`'
        - '[edit_pulse.new_file] crates/acdd-core/src/contracts/guard/unicode.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''src/state_bridge/docs_domain/walk.rs'' relates to ''crates/acdd-core/src/contracts/guard/diff.rs'' (3 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/state_bridge/spec_collection.rs'' relates to ''crates/acdd-core/src/contracts/guard/diff.rs'' (3 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''src/state_bridge/docs_domain/mod.rs'' relates to ''crates/acdd-core/src/contracts/guard/diff.rs'' (2 shared commits/callees)'
        execution_digest_salt: index_generation=7d8d7162e06a7e598768311729bb868b3c5a355e9f6f150203cb846626a538eb;live_files_digest=ea7907b524c52e9a9c249b9fb49d1584470eaabda71cd6b63c738f1e8415402d
  rollup:
    verified_invariants:
      applicable:
      - 'INV-GUARD-DIFF-CONTROL-PLANE: Hidden Unicode, unauthorized control-plane diffs, and hazardous `skills/**` patterns fail closed inside pure-Rust `acdd_core::contracts::guard` without requiring `acdd-code` or host `src/` (`crates/acdd-core/AGENTS.md` documents the `guard` PDP and `Membrane` binding per ADR 0023).'
      verified: []
    review_summary: 'feat(acdd-core): implement hidden-Unicode, control-plane diff, and skill scanner in contracts::guard'
```

### task: sandbox-policy-model-probe-and-no-host-fallback

```yaml
task_ref: sandbox-policy-model-probe-and-no-host-fallback
target: 'Land vertical Wave 1 slice in crates/acdd-gw: SandboxProvider SPI, SandboxPolicy (enforcement: required | advisory, full <worktree>/.git dir/gitfile and ~/.acdd/.env*/SSH/API-key exclusions), kernel capability probe (Ubuntu 24.04 AppArmor userns, Landlock ABI v1-v4, Seatbelt deprecation status), fail-closed GUARD_ISOLATION_UNAVAILABLE contract, minimal fail-closed LinuxSandboxBackend/SeatbeltSandboxBackend SandboxProvider impls (zero todo!()), and live CLI shell in lib.rs, main.rs, cli/{mod,sandbox,exec}.rs wiring acdd-gw sandbox probe and initial acdd-gw exec --oneshot from main() so Waves 1-3 compile with zero dead_code and zero #[expect(dead_code)]'
scope:
- crates/acdd-gw/src/lib.rs
- crates/acdd-gw/src/main.rs
- crates/acdd-gw/src/cli/mod.rs
- crates/acdd-gw/src/cli/sandbox.rs
- crates/acdd-gw/src/cli/exec.rs
- crates/acdd-gw/src/sandbox/mod.rs
- crates/acdd-gw/src/sandbox/policy.rs
- crates/acdd-gw/src/sandbox/probe.rs
- crates/acdd-gw/src/sandbox/linux/mod.rs
- crates/acdd-gw/src/sandbox/macos/mod.rs
- crates/acdd-core/src/fs/walk.rs
- crates/acdd-gw/tests/sandbox_policy.rs
depends_on:
- guard-verdict-pdp-and-effect-floor
tags:
- default
invariants:
- 'INV-SANDBOX-NO-HOST-FALLBACK: `enforcement: required` rejects missing kernel isolation with `GUARD_ISOLATION_UNAVAILABLE` and never degrades to an unconfined subprocess.'
- 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: Policy construction isolates `<worktree>/.git` (primary directory or linked-worktree gitfile) and strips `.env*`, SSH keys, model API keys, `~/.acdd/`, and `.acdd/state.sqlite` from sandbox visibility.'
acceptance_criteria:
- 'AC-2: Policy builder, capability probe, and live `acdd-gw sandbox probe` / initial `exec` CLI shell accurately detect Landlock ABI v1–v4, unprivileged userns availability, and Seatbelt availability, failing closed with `GUARD_ISOLATION_UNAVAILABLE` under `enforcement: required` and enforcing secret/`.git` exclusions with zero `dead_code` warnings.'
contract_revision: 4
status: completed
subtasks:
- subtask_ref: sandbox-policy-and-secret-exclusions
  title: 'Define enforcement: required | advisory policy schema and ~/.acdd/.env*/SSH/API-key/.git-hooks exclusion rules in crates/acdd-gw/src/sandbox/{mod,policy}.rs'
  status: completed
  evidence: Defined SandboxEnforcement, SandboxNetworkMode, SandboxGitEntryKind, SandboxExclusions, SandboxPolicy (build/validate_against), MAX_OVERMOUNT_TARGETS=256, scrub_env, and SandboxProvider SPI in crates/acdd-gw/src/sandbox/{mod,policy}.rs
- subtask_ref: kernel-capability-probe-and-cli-shell
  title: Implement kernel capability probe (AppArmor userns, Landlock ABI v1-v4, Seatbelt) and wire live main.rs + cli/{mod,sandbox,exec}.rs vertical slice
  status: completed
  evidence: Implemented probe_host_sandbox, classify_userns, classify_probe_facts in sandbox/probe.rs and wired live lib.rs, main.rs, cli/{mod,sandbox,exec}.rs plus minimal fail-closed Linux/macOS SandboxProvider shells
- subtask_ref: kernel-capability-probe-and-fail-closed
  title: Implement kernel capability probe (AppArmor userns, Landlock ABI v1-v4, Seatbelt) returning GUARD_ISOLATION_UNAVAILABLE when required isolation is unavailable
  status: completed
  evidence: 'Verified fail-closed ErrorCode::GuardIsolationUnavailable on missing kernel isolation under enforcement: required, AppArmor/sysctl/Landlock/Seatbelt matrix in unit tests, clippy -D warnings clean, lint/duplicates/dead_tails all 0'
receipt:
  run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
  node_cursor: root:sandbox-policy-model-probe-and-no-host-fallback.deliver
  gate_id: deliver
  worker_id: sec001-w1-deliver-sandbox-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 66380539b9d979ce4f0ea8bcf2a9f06c540bc729
  committed_oid: 9169abc12e70532a5bd6d79442c77786fb27f128
  accepted_at: 2026-12-29T01:52:04.316Z
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SANDBOX-NO-HOST-FALLBACK: `enforcement: required` rejects missing kernel isolation with `GUARD_ISOLATION_UNAVAILABLE` and never degrades to an unconfined subprocess.'
      - 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: Policy construction isolates `<worktree>/.git` (primary directory or linked-worktree gitfile) and strips `.env*`, SSH keys, model API keys, `~/.acdd/`, and `.acdd/state.sqlite` from sandbox visibility.'
      verified: []
    review_summary: 'feat(acdd-gw,acdd-core): SandboxPolicy, kernel capability probe, and unignored secret walk'
```

### task: landlock-namespace-sandbox-backend

```yaml
task_ref: landlock-namespace-sandbox-backend
target: 'Implement Linux process sandbox backend in crates/acdd-gw/src/sandbox/linux/ using Landlock FS/TCP (ABI v1-v4), probed CLONE_NEWUSER|CLONE_NEWNET|CLONE_NEWNS namespaces isolating <worktree>/.git (directory or linked-worktree gitfile) and secrets, seccomp syscall filtering, and rlimits (with cross-OS pure builders gated #[cfg(any(target_os = "linux", test))])'
scope:
- crates/acdd-gw/src/sandbox/linux/
extended_scope:
- path: crates/acdd-gw/src/sandbox/probe.rs
  reason: Reuse existing format_id_map and write_proc_bytes from probe.rs to eliminate duplicates
depends_on:
- sandbox-policy-model-probe-and-no-host-fallback
tags:
- default
invariants:
- 'INV-SANDBOX-NO-HOST-FALLBACK: Linux backend enforces read-only root, confined worktree + local `target/` writes, hidden/read-only `<worktree>/.git` (directory or linked gitfile), `net: none`, seccomp, and rlimits, failing closed if probed isolation primitives cannot activate.'
acceptance_criteria:
- 'AC-2: Linux backend blocks reads of `~/.acdd/`, `.acdd/state.sqlite`, `.env*`, and SSH keys, isolates `<worktree>/.git` (directory or linked gitfile), blocks outside writes and outbound sockets under `net: none`, and permits local `target/` Rust builds.'
contract_revision: 4
status: completed
subtasks:
- subtask_ref: linux-landlock-and-userns-confinement
  title: Implement Landlock FS/TCP ruleset application and probed CLONE_NEWNET namespace isolation in crates/acdd-gw/src/sandbox/linux/
  status: completed
  evidence: Implemented landlock.rs (ABI v1-v4 FS/TCP rulesets via landlock 0.4 + async-signal-safe restrict_self) and namespaces.rs (CLONE_NEWUSER|CLONE_NEWNET|CLONE_NEWNS, MS_REC|MS_PRIVATE, directory tmpfs and linked-gitfile /dev/null over-mounts reusing probe.rs helpers)
- subtask_ref: linux-seccomp-and-rlimits
  title: Apply seccomp syscall allowlist/denylist and process rlimits before execve on Linux
  status: completed
  evidence: Implemented seccomp.rs (AUDIT_ARCH-checked classic BPF denying escape syscalls and AF_INET/AF_INET6/AF_NETLINK/AF_PACKET) and rlimits.rs (RLIMIT_CORE=0, RLIMIT_NOFILE, RLIMIT_FSIZE, RLIMIT_NPROC) with O_CLOEXEC stage-error pipe in mod.rs
receipt:
  run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
  node_cursor: root:landlock-namespace-sandbox-backend.deliver
  gate_id: deliver
  worker_id: sec001-w2-deliver-landlock-sonnet
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 988abf6a3ae4b1e2e06339b8e571e3c57eef1686
  committed_oid: a3abe73007294846f498829318917f8c75aa61b7
  accepted_at: 2026-12-29T02:39:19.347Z
  need_proofs:
    landlock-namespace-sandbox-backend.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 55/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=665e9399db813d549ad9b0b4cfa00f963ecb4aec;candidate=988abf6a3ae4b1e2e06339b8e571e3c57eef1686;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/linux/landlock.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/linux/namespaces.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/linux/rlimits.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/linux/seccomp.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-gw/src/sandbox/macos/mod.rs'' relates to ''crates/acdd-gw/src/sandbox/linux/mod.rs'' (3 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-gw/src/sandbox/mod.rs'' relates to ''crates/acdd-gw/src/sandbox/linux/mod.rs'' (3 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-gw/src/cli/sandbox.rs'' relates to ''crates/acdd-gw/src/sandbox/linux/mod.rs'' (2 shared commits/callees)'
        execution_digest_salt: index_generation=dfc65c3d96a2ee506c32d204b21f0ec47b433c41c4ee82cd8c04617fa17e8eee;live_files_digest=62120a1dc2a47d8e574a47092bfa1daefa6869037ad3bde5e67de28b3fe02d7a
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SANDBOX-NO-HOST-FALLBACK: Linux backend enforces read-only root, confined worktree + local `target/` writes, hidden/read-only `<worktree>/.git` (directory or linked gitfile), `net: none`, seccomp, and rlimits, failing closed if probed isolation primitives cannot activate.'
      verified: []
    review_summary: 'feat(acdd-gw): Linux Landlock, namespaces, seccomp-BPF, and rlimits sandbox backend'
```

### task: seatbelt-sandbox-backend

```yaml
task_ref: seatbelt-sandbox-backend
target: 'Implement macOS Seatbelt process sandbox backend in crates/acdd-gw/src/sandbox/macos/ with read-only root, confined worktree + local target/ writes, <worktree>/.git (dir or linked gitfile) and secret hiding, and net: none (with pure SBPL profile generator gated #[cfg(any(target_os = "macos", test))])'
scope:
- crates/acdd-gw/src/sandbox/macos/
depends_on:
- sandbox-policy-model-probe-and-no-host-fallback
tags:
- default
invariants:
- 'INV-SANDBOX-NO-HOST-FALLBACK: macOS Seatbelt backend confines filesystem and network access strictly to policy bounds, isolates `<worktree>/.git` (directory or linked gitfile), and never runs unconfined when `enforcement: required`.'
acceptance_criteria:
- 'AC-2: macOS Seatbelt backend (`./scripts/test-macos-ssh.sh --target "--package acdd-gw"`) denies `~/.acdd/`, `.acdd/state.sqlite`, `.env*`, SSH keys, `<worktree>/.git` tampering, outside writes, and outbound network sockets while permitting local `target/` builds.'
contract_revision: 4
status: completed
subtasks:
- subtask_ref: macos-seatbelt-profile-generator
  title: 'Generate deterministic Seatbelt (SBPL) profiles confining reads/writes and denying ambient network under net: none'
  status: completed
  evidence: 'Implemented pure deterministic SBPL profile generator and escaper in crates/acdd-gw/src/sandbox/macos/profile.rs with deny-after-allow .git/secret rules, net: none, /private/{var,tmp,etc} normalization, and pure unit matrix in tests.rs (2/2 pass on Linux).'
- subtask_ref: macos-seatbelt-process-runner
  title: Implement macOS sandbox-exec invocation and error mapping in crates/acdd-gw/src/sandbox/macos/
  status: completed
  evidence: Implemented macOS /usr/bin/sandbox-exec -f runner with confined 0600 EphemeralSandboxDir (open_confined), setpgid + RLIMIT_NOFILE pre_exec, explicit TMPDIR scratch dir, and fail-closed ErrorCode::GuardIsolationUnavailable error mapping in crates/acdd-gw/src/sandbox/macos/runner.rs; wired in mod.rs.
receipt:
  run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
  node_cursor: root:seatbelt-sandbox-backend.deliver
  gate_id: deliver
  worker_id: sec001-w2-deliver-seatbelt-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 2971e4716415a36525e3a79cd967d44cad14672a
  committed_oid: 7ddc93d74dab34569b7d1122932a449e0072eca5
  accepted_at: 2026-12-29T02:36:16.180Z
  need_proofs:
    seatbelt-sandbox-backend.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 94/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=0bb5b6ba7abd60cbaff3001bae0e723ae51b4b0a;candidate=2971e4716415a36525e3a79cd967d44cad14672a;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/macos/profile.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-gw/src/sandbox/macos/runner.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-gw/src/sandbox/policy.rs'' relates to ''crates/acdd-gw/src/sandbox/macos/runner.rs'' (4 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/linked.rs'' relates to ''crates/acdd-gw/src/sandbox/macos/runner.rs'' (2 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/loader.rs'' relates to ''crates/acdd-gw/src/sandbox/macos/runner.rs'' (2 shared commits/callees)'
        execution_digest_salt: index_generation=afb224b97b1afc3cddc56da454d4f707d3214a4bb8e84a2ed962b2fdca7e246c;live_files_digest=b15253d5c5bfe854c1746a68bf9de6d3c0742c450aec6eea70a2d9d841ad96dc
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SANDBOX-NO-HOST-FALLBACK: macOS Seatbelt backend confines filesystem and network access strictly to policy bounds, isolates `<worktree>/.git` (directory or linked gitfile), and never runs unconfined when `enforcement: required`.'
      verified: []
    review_summary: 'feat(acdd-gw): macOS Seatbelt SBPL profile generator and sandbox-exec runner'
```

### task: guard-diff-cli-and-tree-snapshot

```yaml
task_ref: guard-diff-cli-and-tree-snapshot
target: Implement host TreeOid snapshot and candidate/control-plane diff collector in crates/acdd-gw/src/exec/{mod,tree_snapshot}.rs (including .acdd/hooks.yaml and .git/hooks/** alongside is_candidate_included paths so no control-plane hazard is silently dropped) and wire acdd-gw guard diff live in crates/acdd-gw/src/{lib.rs,cli/mod.rs,cli/guard.rs} consuming every acdd_core::contracts::guard diff export
scope:
- crates/acdd-gw/src/lib.rs
- crates/acdd-gw/src/cli/mod.rs
- crates/acdd-gw/src/cli/guard.rs
- crates/acdd-gw/src/exec/mod.rs
- crates/acdd-gw/src/exec/tree_snapshot.rs
depends_on:
- guard-hidden-unicode-and-control-plane-diff-scan
- sandbox-policy-model-probe-and-no-host-fallback
tags:
- default
invariants:
- 'INV-GUARD-DIFF-CONTROL-PLANE: `acdd-gw guard diff` captures host `TreeOid` without mutating `.git/index` or `.git/objects`, feeds both `is_candidate_included` paths and `.acdd/hooks.yaml`/`.git/hooks/**` into `acdd_core::contracts::guard::scan_guard_diff`, and fails closed on hazardous diffs.'
acceptance_criteria:
- 'AC-1: `acdd-gw guard diff` computes deterministic `TreeOid` and detects hidden Unicode, `.acdd/workflows/` and `.acdd/hooks.yaml` edits, `.git/hooks/**` edits, hidden HTML comments, obfuscated blobs, and `ACDD_HOOKS=off` bypasses in live worktrees.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: host-tree-snapshot-and-control-plane-collector
  title: Implement isolated-index TreeOid capture and candidate + control-plane (.acdd/hooks.yaml, .git/hooks/**) diff collection in crates/acdd-gw/src/exec/{mod,tree_snapshot}.rs
  status: completed
  evidence: 'Candidate tree 9d6f4068: exec/{mod,tree_snapshot}.rs present with isolated-index capture and control-plane collector; #3946 R1 (head_paths filter), R2 (symlinked .git rejected) and R3 (symlink assertions) confirmed by deliver-agent source inspection after completed quick_fix; tests not rerun at deliver.'
- subtask_ref: guard-diff-cli-command
  title: Wire pub(crate) mod exec in lib.rs and acdd-gw guard diff subcommand in crates/acdd-gw/src/cli/{mod,guard}.rs
  status: completed
  evidence: 'Candidate tree 9d6f4068: lib.rs declares pub(crate) mod exec; cli/mod.rs routes Command::Guard to cli/guard.rs run_guard; confirmed by deliver-agent source inspection; tests not rerun at deliver.'
receipt:
  run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
  node_cursor: root:guard-diff-cli-and-tree-snapshot.deliver
  gate_id: deliver
  worker_id: sec001-w2-deliver-guard-diff-cli-sonnet
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 9d6f40681b4f631987920ae41f5ddc56f92af5aa
  committed_oid: 4f3f64ec30fe0d17a6bc67afb7202f9663a6aacf
  accepted_at: 2026-12-29T03:57:00.726Z
  need_proofs:
    guard-diff-cli-and-tree-snapshot.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 65/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=f17aaaf4fe80a5b21f496b0f751c2db1ea523461;candidate=9d6f40681b4f631987920ae41f5ddc56f92af5aa;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (1 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-gw/src/cli/guard.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-gw/src/exec/mod.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-gw/src/exec/tree_snapshot.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/path_policy.rs'' relates to ''crates/acdd-gw/src/exec/tree_snapshot.rs'' (4 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/git_ops/commit.rs'' relates to ''crates/acdd-gw/src/exec/tree_snapshot.rs'' (4 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-state/src/machine/scope.rs'' relates to ''crates/acdd-gw/src/exec/tree_snapshot.rs'' (4 shared commits/callees)'
        execution_digest_salt: index_generation=d3900f10597de549466ef970d91a017134f3e0a8b7ac45017f765688505be4b0;live_files_digest=39e912fc3753f2ffc1a364f76ea644a7d7f398f9ea89216cf82983b46d5f2ded
  rollup:
    verified_invariants:
      applicable:
      - 'INV-GUARD-DIFF-CONTROL-PLANE: `acdd-gw guard diff` captures host `TreeOid` without mutating `.git/index` or `.git/objects`, feeds both `is_candidate_included` paths and `.acdd/hooks.yaml`/`.git/hooks/**` into `acdd_core::contracts::guard::scan_guard_diff`, and fails closed on hazardous diffs.'
      verified: []
    review_summary: 'feat(acdd-gw): implement guard-diff CLI and isolated Git tree snapshot'
```

### task: oneshot-exec-treeoid-output-caps-and-tree-kill

```yaml
task_ref: oneshot-exec-treeoid-output-caps-and-tree-kill
target: Implement full oneshot sandbox execution in crates/acdd-gw/src/exec/{mod,oneshot,process_tree}.rs and crates/acdd-gw/src/cli/exec.rs with stdout/stderr byte caps, full process-group/tree kill on timeout/cancel, confined RAII ephemeral scratch cleanup (obeying ARCH-READ-DIR-WALK-SINGLE-OWNER and zero raw temp_dir/remove_dir_all), pre-exec GuardPolicy PDP + post-exec host-verified TreeOid & guard diff verification, end-to-end Linux + macOS SSH tests in crates/acdd-gw/tests/sandbox_oneshot.rs, final crates/acdd-gw/AGENTS.md, and docs/architecture/sandbox.md
scope:
- crates/acdd-gw/src/cli/exec.rs
- crates/acdd-gw/src/exec/mod.rs
- crates/acdd-gw/src/exec/oneshot.rs
- crates/acdd-gw/src/exec/process_tree.rs
- crates/acdd-gw/tests/sandbox_oneshot.rs
- crates/acdd-gw/AGENTS.md
- docs/architecture/sandbox.md
extended_scope:
- path: crates/acdd-gw/src/sandbox/policy.rs
  reason: 'Supervisor-approved canonical-owner fixes for #3963 F3/F5/open-point-1 (zero parallel contention; all W0-W2 tasks Completed): policy.rs toolchain fallback (/home/oleksii/.rustup, /home/oleksii/.cargo/{bin,registry}, /config.toml without exposing  root/credentials), linux/landlock.rs regular-file AccessFs::ReadFile support for ro_paths (avoids Landlock EINVAL on config.toml), linux/mod.rs & macos/runner.rs setpgid/stderr handling so killpg covers reparented descendants and macOS AC-2 passes.'
- path: crates/acdd-gw/src/sandbox/linux/mod.rs
  reason: 'Supervisor-approved canonical-owner fixes for #3963 F3/F5/open-point-1 (zero parallel contention; all W0-W2 tasks Completed): policy.rs toolchain fallback (/home/oleksii/.rustup, /home/oleksii/.cargo/{bin,registry}, /config.toml without exposing  root/credentials), linux/landlock.rs regular-file AccessFs::ReadFile support for ro_paths (avoids Landlock EINVAL on config.toml), linux/mod.rs & macos/runner.rs setpgid/stderr handling so killpg covers reparented descendants and macOS AC-2 passes.'
- path: crates/acdd-gw/src/sandbox/linux/landlock.rs
  reason: 'Supervisor-approved canonical-owner fixes for #3963 F3/F5/open-point-1 (zero parallel contention; all W0-W2 tasks Completed): policy.rs toolchain fallback (/home/oleksii/.rustup, /home/oleksii/.cargo/{bin,registry}, /config.toml without exposing  root/credentials), linux/landlock.rs regular-file AccessFs::ReadFile support for ro_paths (avoids Landlock EINVAL on config.toml), linux/mod.rs & macos/runner.rs setpgid/stderr handling so killpg covers reparented descendants and macOS AC-2 passes.'
- path: crates/acdd-gw/src/sandbox/macos/runner.rs
  reason: 'Supervisor-approved canonical-owner fixes for #3963 F3/F5/open-point-1 (zero parallel contention; all W0-W2 tasks Completed): policy.rs toolchain fallback (/home/oleksii/.rustup, /home/oleksii/.cargo/{bin,registry}, /config.toml without exposing  root/credentials), linux/landlock.rs regular-file AccessFs::ReadFile support for ro_paths (avoids Landlock EINVAL on config.toml), linux/mod.rs & macos/runner.rs setpgid/stderr handling so killpg covers reparented descendants and macOS AC-2 passes.'
- path: crates/acdd-gw/src/sandbox/macos/profile.rs
  reason: 1-line SBPL fix (allow file-read* (literal "/")) for macOS sandbox-exec SIGABRT (#3963 F5)
- path: crates/acdd-gw/src/sandbox/linux/namespaces.rs
  reason: 'Supervisor cycle-5 decision for #3988 T1 (zero parallel contention; all W0-W2 tasks Completed): add CLONE_NEWPID to Linux SANDBOX_CLONE_FLAGS (namespaces.rs) and probe_unshare_userns (probe.rs) for kernel-enforced PID-namespace termination (zap_pid_ns_processes + PR_SET_PDEATHSIG(SIGKILL)).'
- path: crates/acdd-gw/src/sandbox/probe.rs
  reason: 'Supervisor cycle-5 decision for #3988 T1 (zero parallel contention; all W0-W2 tasks Completed): add CLONE_NEWPID to Linux SANDBOX_CLONE_FLAGS (namespaces.rs) and probe_unshare_userns (probe.rs) for kernel-enforced PID-namespace termination (zap_pid_ns_processes + PR_SET_PDEATHSIG(SIGKILL)).'
- path: crates/acdd-gw/src/sandbox/linux/tests.rs
  reason: 'Update 2 assertions for #3989 CLONE_NEWPID and single-threaded apply_namespaces'
depends_on:
- guard-diff-cli-and-tree-snapshot
- landlock-namespace-sandbox-backend
- seatbelt-sandbox-backend
tags:
- default
invariants:
- 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: `acdd-gw exec --oneshot` caps stdout/stderr bytes, terminates the full process tree on timeout or cancellation, cleans up ephemeral sandbox state unconditionally (via `acdd-core::fs` confined helpers, zero raw `temp_dir`, zero stack-driven `read_dir` loop), evaluates `GuardVerdict` PDP and post-exec `TreeOid` diffs through `acdd_core::contracts::guard`, and satisfies `ARCH-CLAP-SINGLE-OWNER` (`crates/acdd-gw/src/cli/**`) and zero `unused_public_api`.'
acceptance_criteria:
- 'AC-2: `crates/acdd-gw/tests/sandbox_oneshot.rs` (plus macOS SSH verification via `./scripts/test-macos-ssh.sh --target "--package acdd-gw"`) passes tests for `acdd-gw sandbox probe`, `acdd-gw guard diff`, `GUARD_ISOLATION_UNAVAILABLE`, `~/.acdd/` + `.acdd/state.sqlite` + `.env*` + SSH key + `<worktree>/.git` (dir and linked gitfile) hiding, outside-write denial, `net: none`, local `target/` build, output byte caps, full process-tree kill, unconditional cleanup, and `TreeOid` + control-plane diff verification; `crates/acdd-gw/AGENTS.md` and `docs/architecture/sandbox.md` document the kernel capability matrix and Seatbelt deprecation policy.'
contract_revision: 5
status: completed
subtasks:
- subtask_ref: oneshot-runner-caps-treekill-and-treeoid
  title: Implement crates/acdd-gw/src/exec/{mod,oneshot}.rs with stdout/stderr byte caps, process-group tree kill, unconditional cleanup, and post-exec TreeOid / guard PDP & diff verification
  status: completed
  evidence: Implemented exec/{mod,oneshot,process_tree}.rs with guard PDP (all 10 Wave 0 exports live), bounded stdout/stderr capture, /bin/ps process-tree kill, RAII scratch cleanup, and host TreeOid/guard diff verification
- subtask_ref: sandbox-cli-probe-tests-and-docs
  title: Wire exec --oneshot, sandbox probe, and guard diff into crates/acdd-gw/src/{cli/,main.rs}, add confinement tests in sandbox_oneshot.rs, and update crates/acdd-gw/AGENTS.md + docs/architecture/sandbox.md
  status: completed
  evidence: Wired exec --oneshot flags (--timeout-ms, --max-stdout-bytes, --max-stderr-bytes, --json, hidden --sandbox-child) in cli/exec.rs and updated crates/acdd-gw/AGENTS.md + docs/architecture/sandbox.md
- subtask_ref: sandbox-oneshot-e2e-tests-and-docs
  title: Add cross-platform confinement tests in crates/acdd-gw/tests/sandbox_oneshot.rs (Linux + macOS SSH) and finalize crates/acdd-gw/AGENTS.md + docs/architecture/sandbox.md
  status: completed
  evidence: 'Added crates/acdd-gw/tests/sandbox_oneshot.rs covering #3946 (a)-(c), PDP denial, output byte caps, grandchild tree kill, scratch cleanup, and TreeOid/diff denial; 3/3 pass, clippy -D warnings clean, lint 0 errors/0 warnings, net_loc 452/460'
receipt:
  run_id: SEC-001-guard-pdp-ta-20261228230120-1498041-1
  node_cursor: root:oneshot-exec-treeoid-output-caps-and-tree-kill.deliver
  gate_id: deliver
  worker_id: sec001-w3-deliver-oneshot-sonnet
  claim_revision: 1
  contract_revision: 5
  candidate_tree: f2112cb2bee8f84dfaf6c926402da6891f04f84d
  committed_oid: 374b9a32add53a99a7e4efd2162660ac3416c9d1
  accepted_at: 2026-12-29T06:03:23.310Z
  need_proofs:
    oneshot-exec-treeoid-output-caps-and-tree-kill.quick_fix:
      check_results:
      - domain: code
        check: diff_bounds
        passed: true
        summary: 'code.diff_bounds passed: 50/100 changed lines against ''build'''
        diagnostics: []
        execution_digest_salt: against=build;base=9a47e4dfaf5ebd44bb42142be854b9fd63a9272b;candidate=f2112cb2bee8f84dfaf6c926402da6891f04f84d;max=100;allow_new=false
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (4 warning(s), 177 rule(s) evaluated)
        diagnostics:
        - '[edit_pulse.new_file] crates/acdd-gw/src/exec/oneshot.rs:1 — new file absent at the baseline'
        - '[edit_pulse.new_file] crates/acdd-gw/src/exec/process_tree.rs:1 — new file absent at the baseline'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/config/paths.rs'' relates to ''crates/acdd-gw/src/sandbox/policy.rs'' (3 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-core/src/fs/walk.rs'' relates to ''crates/acdd-gw/src/sandbox/policy.rs'' (3 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-gw/src/exec/tree_snapshot.rs'' relates to ''crates/acdd-gw/src/sandbox/policy.rs'' (3 shared commits/callees)'
        execution_digest_salt: index_generation=15a33e64889ca67d9fd705326d6d9df81c97a3b85f416637b0c763bcadb77b2a;live_files_digest=4e2cad60989efe5efedd2a9d6f98fbc8ecee7aa3a35ed446ef9d163d9ad9c0ff
  rollup:
    verified_invariants:
      applicable:
      - 'INV-SANDBOX-NO-SECRETS-AND-TWO-EXITS: `acdd-gw exec --oneshot` caps stdout/stderr bytes, terminates the full process tree on timeout or cancellation, cleans up ephemeral sandbox state unconditionally (via `acdd-core::fs` confined helpers, zero raw `temp_dir`, zero stack-driven `read_dir` loop), evaluates `GuardVerdict` PDP and post-exec `TreeOid` diffs through `acdd_core::contracts::guard`, and satisfies `ARCH-CLAP-SINGLE-OWNER` (`crates/acdd-gw/src/cli/**`) and zero `unused_public_api`.'
      verified: []
    review_summary: 'feat(acdd-gw): implement oneshot sandboxed exec with CLONE_NEWPID, output caps, and tree kill'
```
