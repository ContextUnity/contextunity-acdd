---
id: AUD-003
title: "v0.10 Audit — Git Adapter Consolidation, N+1 Subprocesses, FS Confinement & Glob ReDoS"
spec: audits
status: active
audit_date: "2026-12-28"
baseline_ref: "b29139ce4"
target_release: "v0.10"
audit_scope: "git-and-fs"
---

# AUD-003: Git Adapter Consolidation, N+1 Subprocesses, FS Confinement & Glob ReDoS

## Findings

### finding: global-git-env-and-flag-injection-hygiene

```yaml
finding_id: AUD-003-01
category: security
severity: high
status: completed
verified_in: STATE-001-impulse-bus-and-gate-optics
discovered_at: "2026-12-28"
owner_spec: STATE-001-impulse-bus-and-gate-optics
owner_task: core-git-hardening-and-state-git-ops-consolidation
affected_paths:
  - crates/acdd-core/src/git/
locations:
  - crates/acdd-core/src/git/exec.rs:12-41
  - crates/acdd-core/src/git/exec.rs:80-91
  - crates/acdd-core/src/git/blobs.rs:337-344
summary: "base_git_command omits GIT_TERMINAL_PROMPT=0, LC_ALL=C, GIT_OPTIONAL_LOCKS=0 (read-only), and 8 dangerous GIT_* env vars (incl. GIT_CONFIG_PARAMETERS, GIT_EXTERNAL_DIFF, GIT_SSH_COMMAND); lacks --end-of-options/--literal-pathspecs guards and stdout caps; and panics via writer.join().expect()."
remediation: "Harden base_git_command and run_git_raw in acdd-core/src/git/ with full env scrubbing, LC_ALL=C, GIT_TERMINAL_PROMPT=0, GIT_OPTIONAL_LOCKS=0, bounded stdout/blob caps, ShutdownToken timeouts, and fallible writer join error."
lint_guard:
  kind: rule
  rules:
    - INV-GIT-SINGLE-OWNER
    - ARCH-V010-NO-RAW-GIT-IN-USECASES
  detail: "All git subprocesses are confined to acdd-core::git::exec; env scrubbing, leading-hyphen ref validation, and stdout cap semantics are verified by git adapter unit tests."
```

### finding: git-gpg-signing-pinentry-hangs

```yaml
finding_id: AUD-003-02
category: reliability
severity: high
status: completed
verified_in: STATE-001-impulse-bus-and-gate-optics
discovered_at: "2026-12-28"
owner_spec: STATE-001-impulse-bus-and-gate-optics
owner_task: core-git-hardening-and-state-git-ops-consolidation
affected_paths:
  - crates/acdd-state/src/git_ops/
locations:
  - crates/acdd-state/src/git_ops/commit.rs:682
  - crates/acdd-state/src/git_ops/repack.rs:433
  - crates/acdd-state/src/git_ops/integrate.rs:214
summary: "Automated commit-tree, commit --amend, and rebase invocations omit --no-gpg-sign / -c commit.gpgsign=false, causing headless agents to hang indefinitely on pinentry when a user has commit.gpgsign=true."
remediation: "Pass --no-gpg-sign on commit-tree/commit --amend and -c commit.gpgsign=false on rebase."
lint_guard:
  kind: not_lintable
  detail: "Git CLI argv flag composition for signing-capable subcommands is a behavioral subprocess contract; verified by git_ops tests with commit.gpgsign=true and a failing gpg.program."
```

### finding: raw-git-outside-adapter-and-201-process-storm

```yaml
finding_id: AUD-003-03
category: performance
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
owner_task: cow-single-pass-overlay-compose-and-lru-cap
affected_paths:
  - crates/acdd-index/src/db/traversal/change_impact/snapshot.rs
  - crates/acdd-index/src/db/reader/search.rs
  - crates/acdd-state/src/usecases/submit/budget.rs
  - crates/acdd-state/src/usecases/submit/archive.rs
  - crates/acdd-state/src/usecases/lifecycle/archive_reconcile.rs
locations:
  - crates/acdd-index/src/db/traversal/change_impact/snapshot.rs:63
  - crates/acdd-index/src/db/traversal/change_impact/snapshot.rs:272
  - crates/acdd-index/src/db/reader/search.rs:506
  - crates/acdd-state/src/usecases/submit/budget.rs
  - crates/acdd-state/src/usecases/submit/archive.rs:461
  - crates/acdd-state/src/usecases/lifecycle/archive_reconcile.rs:219
summary: "12 call sites invoke raw git_command/git_stdout/run_git_raw outside acdd-core::git and git_ops/; change_impact/snapshot.rs spawns up to 201 git subprocesses per call (diff + show :0: in loop), and 6 divergent git diff implementations disagree on rename/quoting flags."
remediation: "Consolidate all Git calls onto typed GitWorktree methods (diff_name_status/diff_numstat/diff_hunks/diff_untracked, read_staged_blobs_batch, list_tracked_files) and enforce ARCH-V010-NO-RAW-GIT-IN-USECASES across all crates."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-RAW-GIT-IN-USECASES
  detail: "Expanded across state, index, host_*, gw, and ui zones catching all 12 live raw git_command/git_stdout/run_git_raw call sites; promotes to error in STATE-005."
```

### finding: git-repo-sha256-and-unbounded-rev-list-and-git-ops-n-plus-1

```yaml
finding_id: AUD-003-04
category: correctness
severity: medium
status: completed
verified_in: STATE-001-impulse-bus-and-gate-optics
discovered_at: "2026-12-28"
owner_spec: STATE-001-impulse-bus-and-gate-optics
owner_task: core-git-hardening-and-state-git-ops-consolidation
affected_paths:
  - crates/acdd-core/src/git/repo.rs
  - crates/acdd-state/src/git_ops/
locations:
  - crates/acdd-core/src/git/repo.rs:106
  - crates/acdd-core/src/git/repo.rs:130
  - crates/acdd-state/src/git_ops/worktree.rs:88
  - crates/acdd-state/src/git_ops/integrate.rs:511
  - crates/acdd-state/src/git_ops/repack.rs:208
  - crates/acdd-state/src/git_ops/commit.rs:622-626
  - crates/acdd-state/src/git_ops/commit.rs:779
  - crates/acdd-state/src/git_ops/snapshot.rs:55-91
summary: "repo.rs rejects 64-hex SHA-256 OIDs and loads unbounded rev-list HEAD into RAM; git_ops uses non-(-z) porcelain parsing, calls temp_index.write_tree() twice consecutively, runs N+1 show -s --format=%B loops, and duplicates cat-file --batch framing."
remediation: "Fix SHA-256 OID validation and use is_ancestor in repo.rs; migrate git_ops onto -z GitWorktree APIs, commits_batch, and read_blobs_bytes_batch; drop double write_tree."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-MANUAL-HEX-OID-CHECK
  detail: "Manual OID length validation is caught by ARCH-V010-NO-MANUAL-HEX-OID-CHECK; -z porcelain parsing, single write_tree, and batch commit/blob reads are verified by git_ops tests."
```

### finding: toctou-symlink-fs-copy-and-unconfined-remove-dir-all

```yaml
finding_id: AUD-003-05
category: security
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
owner_task: cow-single-pass-overlay-compose-and-lru-cap
affected_paths:
  - crates/acdd-state/src/git_ops/task_snapshot.rs
  - crates/acdd-index/src/pipeline/cold.rs
  - crates/acdd-index/src/db/facade/overlay.rs
  - crates/acdd-state/src/usecases/lifecycle/io.rs
locations:
  - crates/acdd-state/src/git_ops/task_snapshot.rs:257
  - crates/acdd-index/src/pipeline/cold.rs:159
  - crates/acdd-index/src/db/facade/overlay.rs:674
  - crates/acdd-state/src/usecases/lifecycle/io.rs:245
summary: "task_snapshot.rs and io.rs are closed in STATE-001 (0 hits in crates/acdd-state); remaining 2 hits are unconfined fs::copy/remove_dir_all in crates/acdd-index/src/pipeline/cold.rs and crates/acdd-index/src/db/facade/overlay.rs."
remediation: "Route task_snapshot.rs copies through ConfinedDir O_NOFOLLOW copy/write (zero Wave 1 dependency on CAS-001 clone_or_copy_confined) and confine remove_dir_all in io.rs (STATE-001) and cold.rs (CODE-002)."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-UNCONFINED-FS-COPY-OR-REMOVE
  detail: "Bans raw fs::copy and fs::remove_dir_all outside crates/acdd-core/src/fs/** with 4 exact live hits; promotes to error in STATE-005."
```

### finding: exponential-glob-redos-in-path-policy

```yaml
finding_id: AUD-003-06
category: security
severity: high
status: completed
verified_in: STATE-001-impulse-bus-and-gate-optics
discovered_at: "2026-12-28"
owner_spec: STATE-001-impulse-bus-and-gate-optics
owner_task: core-git-hardening-and-state-git-ops-consolidation
affected_paths:
  - crates/acdd-core/src/path_policy.rs
locations:
  - crates/acdd-core/src/path_policy.rs:521-534
  - crates/acdd-core/src/path_policy.rs:686-700
summary: "match_segments performs unmemoized recursive backtracking on ** without collapsing consecutive ** segments, enabling exponential O(C(d+k,k)) CPU DoS on patterns like **/**/**/**/**/x against deep paths."
remediation: "Collapse consecutive ** segments in CompiledGlob::new and memoize match_segments."
lint_guard:
  kind: not_lintable
  detail: "Algorithmic backtracking complexity inside the canonical glob matcher cannot be checked by AST lint; guarded by an adversarial **/**/**/**/**/x unit regression test in path_policy.rs."
```

### finding: unbounded-confined-io-and-at-file-reads

```yaml
finding_id: AUD-003-07
category: reliability
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: STATE-002-mcp-split-declarative-hooks-and-native-plugin
owner_task: hooks-yaml-policy-and-git-shell-guards
affected_paths:
  - crates/acdd-core/src/fs/confined_io.rs
  - crates/acdd-core/src/config/refs.rs
  - src/cli/state_input.rs
locations:
  - crates/acdd-core/src/fs/confined_io.rs:112-123
  - crates/acdd-core/src/config/refs.rs:164
  - src/cli/state_input.rs:71
  - crates/acdd-spec/src/discovery/confined.rs:24
summary: "confined_io.rs byte caps closed in STATE-001; remaining CLI @file payload ingestion in src/cli/state_input.rs belongs to STATE-002."
remediation: "Enforce explicit take(MAX) byte caps on confined_io.rs (STATE-001) and src/cli/state_input.rs (STATE-002)."
lint_guard:
  kind: not_lintable
  detail: "Distinguishing legitimately bounded take(MAX).read_to_string calls from unbounded helper reads requires dataflow across wrappers; enforced via centralized ConfinedDir byte-cap tests."
```
