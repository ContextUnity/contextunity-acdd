# Architectural, Security & Anti-Slop Audit Playbook

Use this domain-agnostic reference when running `.acdd/workflows/audit.yaml`, triaging findings into `docs/specs/audit/AUD-NNN-*.md`, or evaluating rule and instruction gaps during `reconcile`.

When `reconcile` uncovers a new reusable failure mode, add only **universal, repository-agnostic patterns** here — keep repository-specific bugs in `docs/specs/audit/` and repository-specific lint rules in `.acdd/lint/`.

---

## 1. Core Audit Principles

1. **Green tests on small fixtures prove local contracts, not production safety.** Always audit scale, concurrency, failure recovery, security boundaries, and domain honesty independently from unit/integration pass rates.
2. **Every finding requires a `lint_guard` decision.** Ask immediately: *can a static AST, dependency, or type-contract rule prevent this defect class at zero token cost forever?*
   - `kind: rule` + `rules: [...]`: backed by an active rule or non-blocking `severity: warn` ratchet rule in `.acdd/lint/`.
   - `kind: planned_rule`: backed by a rule scheduled in an owning specification.
   - `kind: not_lintable`: static analysis genuinely cannot detect the invariant (runtime DB state, query plans, algorithmic complexity, OS syscalls); name the exact contract, failpoint, or metamorphic test that guards it instead.
3. **Never dump defects into `docs/specs/audit/` during ordinary `build`/`review`.** Audits run intentionally (manual or scheduled via the `audit` workflow) so normal tasks fix or escalate structural issues cleanly instead of accumulating an infinite backlog of deferred bugs.
4. **Replace, don't stack.** Delete legacy compatibility shims, shadow 1-to-1 wrappers, and parallel walkers rather than layering workarounds on top.

---

## 2. Six-Class Universal Defect & Anti-Slop Taxonomy

### Class A — "Green CI on Small Fixtures" Database & Scale Traps

| Pattern | Failure Mode | How to Detect |
|---|---|---|
| **Search extension without index** | Enabling full-text/trigram extensions without declaring matching GIN/FTS indexes, or wrapping indexed columns in functional/JSON transforms that defeat index scans. | Inspect migrations/DDL alongside search queries (`EXPLAIN QUERY PLAN`). |
| **Missing composite ledger indexes** | Append-only logs, traces, or ledgers indexed only by a single low-selectivity partition/tenant column or a narrow partial index, forcing full table scans on hot queries and `ON DELETE CASCADE`. | Cross-check every append-only table's indexes against hot `WHERE`, `ORDER BY`, and foreign-key delete paths. |
| **Full-table or full-file materialization in RAM** | Loading an entire table, commit history, or multi-MiB log file into application memory only to filter, deduplicate, or slice trailing bytes. | Audit unfiltered ORM/SQL loops, unbounded `read_to_string` on logs/artifacts, and unbounded history traversals; filter in SQL or seek from `EOF`. |
| **N+1 database or subprocess storms** | Invoking SQL lookups or external CLI/VCS subprocesses inside per-file or per-record loops instead of batching. | Audit loops containing DB queries or process spawns; replace with batched SQL queries or batch streaming protocols. |
| **Unchunked dynamic `IN (...)` bindings** | Interpolating unbounded placeholder lists into SQL `IN (?, ...)` clauses, failing past database bind-variable limits (`999` / `32766`) on large datasets. | Search dynamic placeholder builders and verify explicit chunking. |
| **Coarse global or partition-wide locks** | Acquiring tenant-wide advisory locks or process-global mutexes across unrelated records/workspaces or across slow I/O without narrow row/resource scoping. | Require explicit justification comments on every coarse lock; shard locks by canonical resource key. |

### Class B — Domain & Semantic Honesty

| Pattern | Failure Mode | How to Detect |
|---|---|---|
| **Silent default zeros / masked incompleteness** | Writing `0`, empty strings, or `status: ok` / `exact` when upstream rates, metrics, parsers, or inputs are missing — silently corrupting derived records instead of emitting `null`, an explicit `Estimated`/`Unparsed` state, or failing closed. | Trace `None`/missing-input fallback branches in calculation, scoring, telemetry, and verification logic. |
| **Divergent clock, date, or rate paths** | Hardcoding ambient wall-clock `now()` in mutating services (blocking backdating and deterministic replay) or evaluating time-sensitive rates at different dates across two paths for the same entity. | Search ambient wall-clock calls; inject an explicit `Clock` / `effective_at` parameter across all mutating paths. |
| **Stale downstream derivations** | Mutating an upstream value, price, or configuration without recalculating derived outputs, surfacing variance, or invalidating composite cache epochs. | Trace every mutation's downstream dependents and cache keys via impact analysis. |
| **Shadow 1-to-1 wrapper abstractions** | Retaining a degraded domain model or adapter as an invisible 1-to-1 mirror after a design pivot, forcing hidden sync hooks or phantom permissions with zero direct user/API workflow. | Audit models/DTOs that lack direct creation/editing flows or mirror another entity 1-to-1. |
| **Hardcoded locale prose in persistent data** | Seeding bootstrap/starter dictionaries with hardcoded human-language strings instead of language-neutral keys resolved at presentation time. | Audit seed/bootstrap modules and default database fixtures. |

### Class C — Contracts, Typing, Errors & Dependency Hygiene

| Pattern | Failure Mode | How to Detect |
|---|---|---|
| **Untyped bags at boundaries** | Passing dynamic JSON/dict/`Any`/`cast()` maps across CLI, RPC, hook, persistence, or formatter boundaries, hiding schema drift and causing silent key clobbering on map merges. | Enforce typed DTO structs/enums with `deny_unknown_fields` and explicit `schema_version`/`version` across every boundary. |
| **Regex parsing of human error prose** | Formatting English sentences in core services and parsing them back with regex in UI/CLI/MCP layers for translation or branching, silently breaking whenever wording changes. | Search regex/substring matching on error strings; enforce closed `ErrorCode` enums plus structured typed parameters. |
| **Error tunneling & Drop-bypass exits** | Tunneling domain errors as opaque strings, overloading unrelated error codes for storage/I/O failures, or calling hard process `exit()` that bypasses destructors/telemetry/lock cleanup. | Audit error conversions and CLI exit paths; propagate typed errors to `main()` returning an exit code. |
| **Unversioned or unbounded wire/disk schemas** | Persisted files, DB JSON columns, or IPC streams lacking schema versions, unknown-field rejection, `CHECK (json_valid(...))`, or frame-size limits. | Audit every serialized disk, DB, and IPC contract for version validation and frame caps. |
| **Derived schema vs custom serializer drift** | Auto-deriving JSON/OpenAPI schemas on types that implement custom string or wire serialization, advertising an object schema that contradicts actual wire payloads. | Pair every custom serializer/deserializer with a matching manual schema implementation and a schema-roundtrip assertion. |
| **Undeclared dependencies & stale lock checks** | Importing transitive packages directly without declaring them in the project manifest, or running CI install commands that skip lockfile freshness verification. | Cross-check direct imports against manifest dependencies and verify CI uses strict locked installs. |

### Class D — Security, Confinement, Secrets & Resource Bounds

| Pattern | Failure Mode | How to Detect |
|---|---|---|
| **Fake redaction & secret leakage** | Comments or schemas claiming redaction while logging raw CLI args, tool payloads, or DB credentials verbatim; `Debug` representations printing tokens/DSNs; child processes inheriting ambient secret env vars. | Audit loggers, `Debug`/`Display` impls on credential/URL types, and subprocess environment scrubbing. |
| **Symlink TOCTOU & unconfined filesystem ops** | Raw file copies after metadata checks, unconfined recursive directory removal, rootless atomic writes, or predictable shared temp-directory sockets/files. | Confine all workspace I/O through a canonical root handle (`O_NOFOLLOW`) and private runtime directories. |
| **Database & file permission gaps** | Opening databases without disabling untrusted schema triggers/views, or creating databases, logs, and IPC files with world-readable default permissions instead of owner-only modes (`0o600`/`0o700`). | Audit every database opener and file/directory creation mode. |
| **OOM & algorithmic DoS vectors** | Unbounded compressed-stream decompression (zip bombs), unbounded `stdin`/`@file` reads, unmemoized recursive wildcard glob matching (exponential ReDoS), or unbounded user regex compilation. | Enforce explicit byte caps (`.take(MAX)`), shrinkable scratch buffers, memoized glob matching, and regex size limits. |
| **Unconfined `unsafe` / FFI & unwind hazards** | Scattering raw FFI outside the platform layer, omitting `SAFETY` justifications, or registering C callbacks with stack pointers without RAII `Drop` cleanup on panic/unwind. | Confine FFI to the platform boundary and audit every callback/handle for unwind safety. |

### Class E — Concurrency, Lifecycle & Platform Traps

| Pattern | Failure Mode | How to Detect |
|---|---|---|
| **Live-DB torn file copies** | Copying or reflinking an active WAL-mode database file without write coordination or WAL-checkpoint verification, producing torn or stale copies missing WAL frames. | Audit every file copy targeting database files against writer journal modes; use checkpointed locks or online backup APIs. |
| **Async & multi-threaded hazards** | Mutating process environment variables in concurrent/async code, running blocking filesystem/VCS/YAML I/O directly on async executors, holding sync mutexes across `.await`, or panicking on poisoned locks. | Audit `async` entrypoints for blocking I/O and env mutation; recover cleanly from poisoned locks. |
| **Lifecycle & resource leaks** | Missing `SIGINT`/`SIGTERM` graceful drain, unbounded blocking file locks or lock-order inversions, detached unjoinable background threads, permanent thread-local DB connections, or unbounded global caches. | Enforce ranked bounded locks, cancellation tokens, explicit thread joins, and bounded/evicting caches. |
| **OS & CLI environment traps** | Automated VCS commands hanging on interactive signing/credential prompts, locale-sensitive CLI parsing (`LC_ALL=C` missing), OS code-signing cold-start stalls, or case-insensitive filesystem path collisions. | Audit every VCS/subprocess wrapper for non-interactive, locale-independent flags and cross-platform CI parity. |

### Class F — UI, UX & Agent Surface Parity

| Pattern | Failure Mode | How to Detect |
|---|---|---|
| **Silent truncation vs unbounded export** | Hard-coded small row limits in UI lists/drawers with no pagination alongside unbounded export endpoints (`limit=None`) that dump entire histories in one request. | Audit read models and exports for consistent filters, pagination, and explicit upper bounds. |
| **Brittle UI shortcuts** | Full page reloads after single-row mutations, massive inline script attributes breaking strict CSP, or magic placeholder IDs patched via string replacement. | Audit templates and client scripts for declarative fragment updates and clean separation of behavior. |
| **Surface parity drift** | Mutating domain operations exposed on one interface (Web UI) while missing on CLI/MCP agent surfaces (or vice versa), forcing brittle workarounds. | Compare domain service catalogs against CLI/MCP command registrations. |

---

## 3. Closed-Loop Lifecycle (`audit` ↔ `blueprint_synthesis` ↔ `reconcile` ↔ `integration_review`)

1. **Discover (intentional `audit` workflow)**: Run `.acdd/workflows/audit.yaml` manually or on schedule. Produce `docs/specs/audit/AUD-NNN-*.md` + non-blocking `warn` ratchet rules in `.acdd/lint/`.
2. **Adopt (`blueprint_synthesis`)**: `audit.relevant_findings` surfaces all `active` findings for the spec plus unassigned `planned` findings whose `affected_paths` intersect `owners:`/`scope:`.
3. **Learn (`reconcile`)**: After `tasks`, evaluate both **executable lint rule gaps** AND **instruction/guidance sufficiency** (*did instructions let agents succeed cleanly on attempt 1?*). Patch repository instructions/lint directly in `reconcile`, and promote only **domain-agnostic** anti-slop patterns into this playbook.
4. **Close (`integration_review`)**: `audit.closure` verifies that every `status: active` finding assigned to the spec is fixed, passes its `lint_guard.rules` at `0` violations, and transitions to `status: completed` with `verified_in`. Once all findings in an audit file are closed/cancelled, archive it to `docs/specs/audit/archive/`.
