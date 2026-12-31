---
id: AUD-001
title: "v0.10 Audit — Indexer, Linter, Optical Crystallography & Code-Plane Safety"
spec: audits
status: active
audit_date: "2026-12-28"
baseline_ref: "b29139ce4"
target_release: "v0.10"
audit_scope: "indexer-linter"
---

# AUD-001: Indexer, Linter, Optical Crystallography & Code-Plane Safety

## Findings

### finding: wal-torn-copy-overlay-compose

```yaml
finding_id: AUD-001-01
category: correctness
severity: critical
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
owner_task: cow-single-pass-overlay-compose-and-lru-cap
affected_paths:
  - crates/acdd-index/src/db/facade/overlay.rs
  - crates/acdd-index/src/db/writer/delta.rs
  - crates/acdd-code/src/store/facade/overlay.rs
locations:
  - crates/acdd-index/src/db/facade/overlay.rs:629
  - crates/acdd-index/src/db/facade/overlay.rs:674
  - crates/acdd-index/src/db/writer/delta.rs:472
summary: "apply_overlay_to_copy copies primary_db via fs::copy (or raw CoW reflink) without locking primary_db or verifying absent/empty -wal, while delta.rs switches primary_db into journal_mode=WAL, risking torn or stale .composed.sqlite snapshots missing uncheckpointed WAL frames."
remediation: "Acquire primary_db reader/lock coordination and verify absent/empty -wal (checkpointing to DELETE) before clone_or_copy_confined, or fall back to SQLite Online Backup API."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-UNCONFINED-FS-COPY-OR-REMOVE
  detail: "Bans raw fs::copy outside acdd-core/src/fs/**; WAL-checkpoint sequencing is additionally verified by overlay concurrency tests in crates/acdd-code/tests/incremental/overlay/."
```

### finding: sqlite3-trace-v2-panic-uaf

```yaml
finding_id: AUD-001-02
category: security
severity: critical
status: completed
verified_in: CODE-001-standalone-acdd-code-extraction-and-linter-unification
discovered_at: "2026-12-28"
owner_spec: CODE-001-standalone-acdd-code-extraction-and-linter-unification
owner_task: split-lint-and-types-monoliths-and-stage-rules
affected_paths:
  - crates/acdd-index/src/db/facade/codemap.rs
  - crates/acdd-code/src/reader/codemap.rs
locations:
  - crates/acdd-index/src/db/facade/codemap.rs:886-910
summary: "sqlite3_trace_v2 passes a stack pointer (&count as *const AtomicUsize) without an RAII Drop guard; if the inner callback panics before line 909, SQLite retains a dangling pointer (UAF/UB) and the unsafe block lacks a // SAFETY: comment."
remediation: "Wrap sqlite3_trace_v2 hook registration/deregistration in an RAII Drop guard and document // SAFETY: invariants."
lint_guard:
  kind: rule
  rules:
    - ARCH-UNSAFE-CONFINED
  detail: "Confines unsafe blocks to audited allowlist paths; Clippy undocumented_unsafe_blocks plus a panic-unwind test guard the RAII Drop invariant."
```

### finding: unbounded-zstd-decompression-and-expect-panic

```yaml
finding_id: AUD-001-03
category: security
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
owner_task: valence-shell-codec-and-universal-catalog-packing
affected_paths:
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/linker/model/compact.rs
  - crates/acdd-code/src/semantic/
locations:
  - crates/acdd-index/src/typed_facts/mod.rs:77-78
  - crates/acdd-index/src/typed_facts/catalog.rs:223-225
  - crates/acdd-index/src/linker/model/compact.rs:148-150
summary: "Three duplicate Zstd pools decompress SQLite blobs via read_to_end with zero byte cap (zip-bomb OOM), catalog.rs panics via .expect() on corrupt blobs, and thread-local Vec<u8> buffers call .clear() without shrink_to, permanently pinning peak heap."
remediation: "Consolidate all 3 pools into 1 canonical Zstd owner with explicit .take(MAX_FACT_DECOMPRESS_BYTES), shrink_to ceiling, and fallible CodeError::CorruptPayload."
lint_guard:
  kind: planned_rule
  detail: "CODE-002 consolidates all zstd decoders into 1 owner and confines zstd crate imports in .acdd/lint/rules-code.yaml; corrupt/oversized blob unit tests prove bounded error return."
```

### finding: spectrum-sqlite-and-parser-coupling

```yaml
finding_id: AUD-001-04
category: architecture
severity: high
status: completed
verified_in: CODE-001-standalone-acdd-code-extraction-and-linter-unification
discovered_at: "2026-12-28"
owner_spec: CODE-001-standalone-acdd-code-extraction-and-linter-unification
owner_task: split-lint-and-types-monoliths-and-stage-rules
affected_paths:
  - crates/acdd-index/src/db/
  - crates/acdd-code/src/store/
  - crates/acdd-code/src/spectrum/
  - crates/acdd-code/src/reader/
locations:
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/analyze/
  - crates/acdd-index/src/db/lint/registry.rs
summary: "SQLite (421 rusqlite hits), raw Tree-sitter re-parsing (special_case.rs, ast_pattern, diff rules), raw open_raw_confined_readonly, and direct std::fs calls are physically tangled inside db/lint/ and db/traversal/ instead of sitting behind a clean LatticeView + Spectrum boundary."
remediation: "Physically split db/ into store/ (Lattice, 100% of rusqlite behind LatticeView: SqliteLattice + InMemoryLattice), spectrum/ (0 rusqlite/Tree-sitter/std::fs), and reader/ (Spectrometer & Assay Bench running eval.rs and edit_pulse over InMemoryLattice)."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-SPECTRUM-NO-SQLITE
    - ARCH-V010-NO-RAW-PARSER-IN-SPECTRUM
    - ARCH-V010-LINT-NO-RAW-DB-OPEN
    - ARCH-V010-LINT-NO-DIRECT-FS
  detail: "Four active ratchet rules in rules-v010-migration.yaml enforce zero rusqlite, zero raw Tree-sitter, zero second DB opens, and zero direct std::fs inside spectrum/; promoted to error in CODE-001."
```

### finding: three-way-languages-ast-linker-cycle

```yaml
finding_id: AUD-001-05
category: architecture
severity: high
status: completed
verified_in: CODE-001-standalone-acdd-code-extraction-and-linter-unification
discovered_at: "2026-12-28"
owner_spec: CODE-001-standalone-acdd-code-extraction-and-linter-unification
owner_task: split-lint-and-types-monoliths-and-stage-rules
affected_paths:
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/linker/
  - crates/acdd-code/src/languages/profile/
locations:
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/docs/
summary: "languages/profile/ imports linker/ types while linker/ and ast/ import languages/, creating a 3-way cyclic dependency across stages."
remediation: "Move ReferenceLinker/TypeLinker/ValueFlowLinker and profile_owners linker wiring out of languages/profile/ into linker/, pass language lookup into docs/, and enforce the acyclic 6-stage Optical Crystallography DAG in .acdd/lint/rules-code.yaml."
lint_guard:
  kind: rule
  rules:
    - ARCH-CODE-DAG-MODELS-SEMANTIC
    - ARCH-CODE-DAG-LINT-CONTRACT
    - ARCH-CODE-DAG-SYNTAX-PRIMITIVES
    - ARCH-CODE-DAG-LANGUAGE-CONTRACTS
    - ARCH-CODE-DAG-AST-HELPERS
    - ARCH-CODE-DAG-PROFILES-AND-DISCOVERY
    - ARCH-CODE-DAG-AST-ENGINE
    - ARCH-CODE-DAG-LINKER
    - ARCH-CODE-DAG-STORE-LOWER
    - ARCH-CODE-DAG-STORE-TO-READER-BRIDGE
    - ARCH-CODE-DAG-PIPELINE
    - ARCH-CODE-DAG-SPECTRUM
    - ARCH-CODE-DAG-SPECTRUM-READER
    - ARCH-CODE-DAG-READER
  detail: "Enforced at error severity with 0 violations in .acdd/lint/rules-code.yaml alongside ARCH-ZONE-DAG-ACYCLIC."
```

### finding: retired-lint-feature-and-crate-allow-dead-code

```yaml
finding_id: AUD-001-06
category: hygiene
severity: high
status: completed
verified_in: CODE-001-standalone-acdd-code-extraction-and-linter-unification
discovered_at: "2026-12-28"
owner_spec: CODE-001-standalone-acdd-code-extraction-and-linter-unification
owner_task: merge-index-and-lint-into-acdd-code
affected_paths:
  - crates/acdd-index/src/lib.rs
  - crates/acdd-index/src/lint_config.rs
  - crates/acdd-code/src/lib.rs
locations:
  - crates/acdd-index/src/lib.rs
  - crates/acdd-index/src/lint_config.rs
summary: "175 #[cfg(feature = \"lint\")] gates, lint_config.rs stand-in stubs, and crate-wide #![cfg_attr(not(feature = \"lint\"), allow(dead_code))] mask real dead code and duplicate constants."
remediation: "Retire Cargo feature = \"lint\" inside standalone crates/acdd-code, delete lint_config.rs and the crate-wide dead_code blanket while keeping lang-*/all-languages feature cells."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-CODE-NO-CRATE-ALLOW-DEAD-CODE
  detail: "Forbids crate-wide allow(dead_code) blanket in crates/acdd-{index,code}/src/lib.rs; promoted to error in CODE-001."
```

### finding: global-readers-mutex-held-across-db-publish

```yaml
finding_id: AUD-001-07
category: concurrency
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
owner_task: single-handle-detect-and-persisted-language-ssot
affected_paths:
  - crates/acdd-index/src/db/reader/idle.rs
  - crates/acdd-code/src/store/reader/idle.rs
locations:
  - crates/acdd-index/src/db/reader/idle.rs:14
  - crates/acdd-index/src/db/reader/idle.rs:38-51
  - crates/acdd-index/src/pipeline/cold.rs:96
  - crates/acdd-index/src/pipeline/delta.rs:202
summary: "Global static READERS MutexGuard<'static, ReaderRegistry> is held across full WAL checkpoint, fs::rename, overlay pruning, and receipt verification, blocking unrelated workspaces in a multi-workspace acdd-code --gw daemon."
remediation: "Shard ReaderRegistry locks per canonical db_path so publication of one workspace never blocks readers of another."
lint_guard:
  kind: not_lintable
  detail: "Lock hold granularity and cross-workspace lock contention are runtime concurrency properties that AST linting cannot distinguish from valid short critical sections; guarded by multi-workspace concurrency tests in CODE-002/GW-003."
```

### finding: unchunked-sql-in-clause-and-full-nodes-scan

```yaml
finding_id: AUD-001-08
category: reliability
severity: high
status: completed
verified_in: CODE-001-standalone-acdd-code-extraction-and-linter-unification
discovered_at: "2026-12-28"
owner_spec: CODE-001-standalone-acdd-code-extraction-and-linter-unification
owner_task: split-lint-and-types-monoliths-and-stage-rules
affected_paths:
  - crates/acdd-index/src/db/lint/hygiene/error_handling.rs
  - crates/acdd-code/src/spectrum/lint/hygiene/error_handling.rs
locations:
  - crates/acdd-index/src/db/lint/hygiene/error_handling.rs:30-36
  - crates/acdd-index/src/db/lint/hygiene/error_handling.rs:58-71
summary: "load_line_callees builds an unchunked IN (?, ...) clause that fails with SQLITE_ERROR: too many SQL variables past 32,766 callables, and scans all nodes via json_extract before scope filtering."
remediation: "Chunk IN (...) bindings at <= 900 variables per query and read scoped typed LatticeView projections."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-SPECTRUM-NO-SQLITE
  detail: "Moving SQL out of spectrum/lint/ behind store::LatticeView removes direct SQLite queries from error_handling.rs; large-batch >1000-node tests verify chunked LatticeView queries."
```

### finding: overlay-and-staging-missing-trusted-schema-and-busy-timeout

```yaml
finding_id: AUD-001-09
category: security
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
owner_task: cow-single-pass-overlay-compose-and-lru-cap
affected_paths:
  - crates/acdd-index/src/db/facade/overlay.rs
  - crates/acdd-index/src/db/writer/pipeline_session.rs
  - crates/acdd-code/src/store/
locations:
  - crates/acdd-index/src/db/facade/overlay.rs:407-413
  - crates/acdd-index/src/db/facade/overlay.rs:676-680
  - crates/acdd-index/src/db/writer/pipeline_session.rs:842-875
summary: "Overlay temp/copy and candidate staging SQLite connections omit PRAGMA trusted_schema = OFF and busy_timeout, creating inconsistent security hardening and spurious SQLITE_BUSY failures."
remediation: "Enforce PRAGMA trusted_schema = OFF and uniform busy_timeout across overlay.rs and pipeline_session.rs."
lint_guard:
  kind: rule
  rules:
    - ARCH-SQLITE-NO-UNCONFINED-OPEN
  detail: "Confines SQLite opens to canonical store/ openers; PRAGMA trusted_schema=OFF and busy_timeout invariants are asserted in connection-opener contract tests."
```

### finding: languages-thread-locals-and-ts-scratch-bug

```yaml
finding_id: AUD-001-10
category: correctness
severity: high
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
owner_task: valence-shell-codec-and-universal-catalog-packing
affected_paths:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/db/symbols/preview.rs
  - crates/acdd-code/src/languages/
  - crates/acdd-code/src/store/symbols/preview.rs
locations:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/db/symbols/preview.rs:26-47
summary: "10 thread_local! side-channels in languages/ (including TS_SCRATCH same-path stale-state bug) and a permanent per-thread :memory: SQLite LINE_FTS connection in preview.rs leak memory and state across worker threads."
remediation: "Pass explicit &mut ExtractionScratch through language extraction and eliminate permanent LINE_FTS thread_local! in preview.rs."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-LANG-MCP-NO-THREAD-LOCAL
    - ARCH-V010-CODE-NO-THREAD-LOCAL-SIDECHANNELS
  detail: "Both rules forbid thread_local! side-channels in languages/ and store/ (including store/symbols/preview.rs)."
```

### finding: unjoinable-watchdog-thread-and-prod-panics

```yaml
finding_id: AUD-001-11
category: reliability
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
owner_task: single-handle-detect-and-persisted-language-ssot
affected_paths:
  - crates/acdd-index/src/db/paging.rs
  - crates/acdd-index/src/ast/mod.rs
  - crates/acdd-index/src/scanner/walk.rs
  - crates/acdd-index/src/languages/context.rs
locations:
  - crates/acdd-index/src/db/paging.rs:160-196
  - crates/acdd-index/src/ast/mod.rs:429
  - crates/acdd-index/src/scanner/walk.rs:97
  - crates/acdd-index/src/languages/context.rs:116
  - crates/acdd-index/src/languages/context.rs:129
summary: "BudgetWatchdog spawns a detached infinite OS thread via .expect() (panicking on EAGAIN with no shutdown signal), ast/mod.rs contains a production panic!(), and walk.rs/languages/context.rs panic on poisoned locks."
remediation: "Wire ShutdownToken and fallible spawn on BudgetWatchdog, replace ast/mod.rs panic!() with CodeError, and recover cleanly from poisoned locks."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-NO-LOCK-POISON-EXPECT
  detail: "Catches .lock().expect()/.read().expect()/.write().expect() in production; BudgetWatchdog shutdown and fallible AST error paths are verified by unit tests."
```

### finding: per-file-glob-recompilation-and-unbounded-regex

```yaml
finding_id: AUD-001-12
category: performance
severity: medium
status: completed
verified_in: CODE-001-standalone-acdd-code-extraction-and-linter-unification
discovered_at: "2026-12-28"
owner_spec: CODE-001-standalone-acdd-code-extraction-and-linter-unification
owner_task: split-lint-and-types-monoliths-and-stage-rules
affected_paths:
  - crates/acdd-index/src/db/lint/types/scope.rs
  - crates/acdd-index/src/db/lint/catalog/rules.rs
  - crates/acdd-index/src/db/reader/governance.rs
  - crates/acdd-index/src/reader/search.rs
locations:
  - crates/acdd-index/src/db/lint/types/scope.rs:121
  - crates/acdd-index/src/db/lint/catalog/rules.rs:567-568
  - crates/acdd-index/src/db/reader/governance.rs:432
  - crates/acdd-index/src/reader/search.rs:73
summary: "glob_matches recompiles CompiledGlob on every file/node in LintScope::in_scope, node_matches_symbols, and governance.rs; reader/search.rs compiles user regexes with default 10 MiB NFA/DFA limits."
remediation: "Precompile globs once in scope.rs, rules.rs, and governance.rs (completed in CODE-001 with PreparedGovernanceMatchers); reader/search.rs RegexBuilder size/DFA limits remain scheduled for CODE-002."
lint_guard:
  kind: rule
  rules:
    - ARCH-V010-CODE-NO-AD-HOC-GLOB-MATCHES
  detail: "Enforced at error severity with 0 violations across lint/ and reader/ traversal paths; RegexBuilder limits are tracked for CODE-002."
```

### finding: language-profile-bugs-and-build-digest-churn

```yaml
finding_id: AUD-001-13
category: correctness
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-002-two-plane-facts-valence-delta-and-kernel-staging
owner_task: valence-shell-codec-and-universal-catalog-packing
affected_paths:
  - crates/acdd-index/build.rs
  - crates/acdd-index/build_manifests.rs
  - crates/acdd-index/src/docs/
  - crates/acdd-index/src/languages/programming/
  - crates/acdd-index/src/scanner/discovery/ecosystems.rs
locations:
  - crates/acdd-index/build.rs
  - crates/acdd-index/build_manifests.rs
  - crates/acdd-index/src/docs/
  - crates/acdd-index/src/languages/programming/
  - crates/acdd-index/src/scanner/discovery/ecosystems.rs
summary: "build.rs hashes unrelated acdd-core/Cargo.lock files (causing unnecessary full index rebuilds), build_manifests.rs embeds absolute paths, docs/ duplicates a 325-LOC Unicode slugger, Kotlin/C#/Ruby metadata() contradicts SIG.visibility_words, 5 syntax::bindings overrides bypass SPEC.bindings, and C++ qualified_owner is O(N^2)."
remediation: "Scope build.rs digest, emit workspace-relative manifest paths, unify docs slugger (CODE-001), and fix Kotlin/C#/Ruby visibility, 5 bindings overrides, C++ qualified_owner, and ecosystems.rs duplication (CODE-002)."
lint_guard:
  kind: not_lintable
  detail: "Language grammar semantics, build.rs hash inputs, and O(N^2) algorithmic complexity cannot be expressed as generic AST patterns; guarded by language matrix tests, Merkle parity, and live-corpus benchmarks."
```

### finding: contract-fidelity-and-unread-deserialize-blind-spot

```yaml
finding_id: AUD-001-14
category: architecture
severity: medium
status: active
discovered_at: "2026-12-28"
owner_spec: CODE-005-contract-fidelity-effect-purity-and-smart-rule-synthesis
owner_task: language-profile-contract-tables-and-type-fidelity-rules
affected_paths:
  - crates/acdd-code/src/spectrum/lint/
  - crates/acdd-code/src/spectrum/analyze/score/
locations:
  - crates/acdd-index/src/db/lint/hygiene/
summary: "Built-in lint currently misses zero-config structural contract bugs (Serialize vs Deserialize-only unread fields, ambient clock/env/exit/remove_var/lock leaks, serde_json::Value boundary tunneling, duplicate git/glob wrappers) unless manually encoded in custom YAML."
remediation: "Split Serialize vs Deserialize-only unread_field in CODE-004 and ship 8 zero-config built-in contract-fidelity & effect-purity rules + smart --suggest-rules in CODE-005."
lint_guard:
  kind: planned_rule
  detail: "Delivered directly as 8 zero-config built-in rules in CODE-005 (plus Serialize/Deserialize unread_field refinement in CODE-004)."
```
