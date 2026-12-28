---
id: CAS-001-chunked-stream-store-and-scrubbing
title: "Standalone crates/acdd-cas ([[bin]] acdd-cas): BLAKE3 + Zstd chunked stream store, pre-hash secret scrubbing, GateReceipt v1, and managed lease-dir"
spec: contract
status: planned
track: cas
binary: acdd-cas
release: "v0.10"
supersedes:
  - AR-011-cas
depends_on:
  - CORE-001-core-seams-spec-absorption-and-cutover
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/fs/cow.rs
  - crates/acdd-core/src/fs/mod.rs
  - crates/acdd-cas/AGENTS.md
  - crates/acdd-cas/src/
  - crates/acdd-cas/tests/
  - docs/reference/cli-acdd-cas.md
invariants:
  - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: `CasContentClass::Stream` chunks pass deterministic boundary-safe secret scrubbing prior to BLAKE3 digest calculation (`scrubber_version` recorded in `acdd.gate_receipt.v1`), while `CasContentClass::Opaque` blobs (such as `DirtyOverlayFrame` and git bundles) bypass byte scrubbing and rely on sensitive-path exclusion at frame assembly; BLAKE3 hashes are always computed over uncompressed plaintext before Zstandard compression.'
  - 'INV-CAS-ATOMIC-CONFINED-STORE: `~/.acdd/cas/` enforces `0700` root permissions, `O_NOFOLLOW` temp writes under `tmp/<pid>-<rand>`, `fsync` of both file and parent directory after atomic `rename` to `0400` `blobs/b3/<ab>/<hash>.zst`, `acdd_core::fs::clone_or_copy_confined` (CoW reflink with confined `O_NOFOLLOW` copy fallback, OS `unsafe` strictly inside `crates/acdd-core/src/fs/`), and `put` grace-TTL touch updates so concurrent GC cannot race deduplication.'
  - 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: `acdd-cas gc --max-size` evicts expired unpinned blobs in deterministic oldest-unpinned-LRU order, never deletes blobs inside initial grace-TTL or active pin/lease sets, and `lease-dir` maintains `flock` (via `acdd-core::platform::lock`, zero `unsafe` in `crates/acdd-cas`) + heartbeat renewal outside `/tmp` while alive.'
acceptance_criteria:
  - 'AC-1: GIVEN live command output and ACP session transcripts containing `API_KEY`, `*_SECRET`, `*_TOKEN`, `*_PASSWORD`, Bearer/JWT headers, and PEM blocks split across 64–256 KiB chunk edges, WHEN sealed as `CasContentClass::Stream` into `~/.acdd/cas/` and `acdd.gate_receipt.v1` (`raw` and `compact` chunk lists with `scrubber_version`), THEN zero raw secrets enter chunk payloads or BLAKE3 digests, `Opaque` binary payloads round-trip bit-identically, and tail-chunk materialization succeeds without reading full streams.'
  - 'AC-2: GIVEN `put`, `cat`, `materialize` (via `acdd_core::fs::clone_or_copy_confined` or explicit read-only hardlink), `lease-dir` (with `flock`/heartbeat), `pin`, `gc --max-size`, and `shred`, WHEN concurrent writers and GC run, THEN deduplicated `put` refreshes grace-TTL, pinned and active-lease blobs survive GC, expired unpinned blobs evict in deterministic order, expired `lease-dir` trees reclaim cleanly, and `acdd lint --categories all` reports zero `unused_public_api` or `ARCH-CLAP-SINGLE-OWNER` findings.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# CAS-001: Standalone `crates/acdd-cas` (`[[bin]] acdd-cas`): BLAKE3 + Zstd chunked stream store, pre-hash secret scrubbing, `GateReceipt v1`, and managed `lease-dir`

`CAS-001` implements the lock-free content-addressed artifact and stream plane specified in [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md) on top of the `CORE-001` crate scaffold (`crates/acdd-cas/Cargo.toml` with frozen `blake3`/`zstd`/`clap` deps, `install.sh`, and `acdd cas` delegation already wired in Wave 0). It also lands `acdd_core::fs::clone_or_copy_confined` alongside its first real production consumer (`materialize`) so `dead_tails.unused_public_api` stays at `0`, while keeping `crates/acdd-core/src/fs/` disjoint from all other Wave 1 specs.

## Quantified Baseline and Target

| Capability | Measured Baseline (`v0.9.5`) | `CAS-001` Target |
|---|---|---|
| Command/transcript log storage | Unbounded raw files in `.acdd/` and `/tmp/contextunity-*` | **BLAKE3 + Zstd `64–256 KiB` chunks** under `~/.acdd/cas/` (`0700` dir, `0400` blobs) with `scrubber_version` tracking |
| Secret exposure & binary safety | Ad-hoc log redaction after write; no `Stream` vs `Opaque` split | **`0` raw secrets** across chunk-boundary pattern matrix (`Stream`), bit-exact `Opaque` bundles |
| Ephemeral runner scratch cleanup | Unmanaged `/tmp` trees leaked on `SIGKILL` | **`leases/<ulid>/` with `flock` + heartbeat** and deterministic TTL reclamation |
| Remote/mobile receipt inspection | Multi-megabyte full-log fetches | **Compact `acdd.gate_receipt.v1` JSON** + $O(1)$ tail-chunk materialization |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | `crates/acdd-cas` depends strictly on `acdd-core`, `blake3`, `zstd`, and `clap` (zero SQLite, Tree-sitter, or async runtime); manifests and `install.sh` are owned by `CORE-001`. |
| [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md) | Pre-hash scrubbing on `CasContentClass::Stream`, BLAKE3 over scrubbed plaintext prior to Zstd, `O_NOFOLLOW` + parent-dir `fsync` + `0400` atomic rename, `acdd_core::fs::clone_or_copy_confined`, `acdd.gate_receipt.v1`, grace-TTL GC, and `lease-dir`. |

## Tasks in this milestone

### task: cas-layout-atomic-blob-store-and-content-class

```yaml
task_ref: cas-layout-atomic-blob-store-and-content-class
target: "Implement acdd_core::fs::clone_or_copy_confined (Linux FICLONE, macOS clonefile, O_NOFOLLOW fallback) in crates/acdd-core/src/fs/cow.rs, CasDigest and ~/.acdd/cas layout confinement (0700 root, O_NOFOLLOW tmp writes, fsync file+dir, 0400 blobs/b3/<ab>/<hash>.zst), CasContentClass::Stream vs Opaque handling, plaintext-BLAKE3+Zstd put/cat/materialize, and deduplication grace-TTL touch in crates/acdd-cas (using pub(crate) internal modules until Wave 2 binary wiring avoids unused_public_api)"
contract_revision: 2
depends_on: []
tags:
  - default
max_net_loc: 420
scope:
  - crates/acdd-core/src/fs/cow.rs
  - crates/acdd-core/src/fs/mod.rs
  - crates/acdd-cas/src/lib.rs
  - crates/acdd-cas/src/digest.rs
  - crates/acdd-cas/src/layout.rs
  - crates/acdd-cas/src/blob/
invariants:
  - 'INV-CAS-ATOMIC-CONFINED-STORE: `clone_or_copy_confined` confines OS reflink `unsafe` strictly inside `crates/acdd-core/src/fs/cow.rs`; BLAKE3 digests (`CasDigest`) compute strictly over uncompressed plaintext prior to Zstd framing; `put` updates grace-TTL mtime on deduplicated hits; and `materialize` preserves isolation via CoW reflink/copy (never sharing mutable `0400` hardlinks unless explicitly requested read-only).'
acceptance_criteria:
  - 'AC-1: `clone_or_copy_confined`, `put`, `cat`, and `materialize` pass symlink-rejection (`O_NOFOLLOW`), `0700`/`0400` mode checks, cross-version deterministic plaintext BLAKE3 identity, `Opaque` binary round-trips, and deduplicated grace-TTL refresh checks with zero `unused_public_api` findings.'
status: planned
subtasks:
  - subtask_ref: cow-reflink-and-cas-root-layout
    title: "Implement acdd_core::fs::clone_or_copy_confined in crates/acdd-core/src/fs/cow.rs, CasDigest, confined ~/.acdd/cas bootstrap (0700), shard path validation, and O_NOFOLLOW temp staging"
  - subtask_ref: atomic-blob-put-cat-and-materialize
    title: "Implement plaintext-BLAKE3 + Zstd blob put/cat/materialize with parent-dir fsync, CasContentClass::Stream|Opaque, and deduplication grace-TTL touch (declaring module stubs cleanly in lib.rs)"
```

### task: prehash-streaming-secret-scrubber

```yaml
task_ref: prehash-streaming-secret-scrubber
target: "Implement deterministic byte-level streaming pre-hash secret scrubber (zero regex crate dependency) with sliding overlap buffer for chunk-boundary secrets (API_KEY, *_SECRET, *_TOKEN, *_PASSWORD, Bearer, JWT, PEM blocks) and explicit scrubber_version tracking in crates/acdd-cas/src/scrub/"
contract_revision: 2
depends_on:
  - cas-layout-atomic-blob-store-and-content-class
tags:
  - default
max_net_loc: 320
scope:
  - crates/acdd-cas/src/scrub/
invariants:
  - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Streaming scrubbing emits identical redacted byte streams regardless of input buffer split points and increments `scrubber_version` on pattern updates.'
acceptance_criteria:
  - 'AC-1: Pattern-matrix tests spanning `API_KEY`, `*_SECRET`, `*_TOKEN`, `*_PASSWORD`, Bearer/JWT headers, and multi-line PEM blocks split across arbitrary byte offsets produce zero raw secrets.'
status: planned
subtasks:
  - subtask_ref: boundary-safe-overlap-redactor
    title: "Build sliding-window streaming secret redactor handling secrets split across buffer and chunk boundaries"
  - subtask_ref: scrubber-version-and-pattern-matrix
    title: "Expose ScrubberVersion metadata and verify zero-leakage across pattern-boundary matrices"
```

### task: chunked-stream-sealer-and-live-log-tail

```yaml
task_ref: chunked-stream-sealer-and-live-log-tail
target: "Implement live.log hot-tail writer and 64-256 KiB deterministic chunk sealer calling pre-hash scrubbing before BLAKE3+Zstd blob storage plus O(1) tail-chunk materialization"
contract_revision: 2
depends_on:
  - prehash-streaming-secret-scrubber
tags:
  - default
max_net_loc: 360
scope:
  - crates/acdd-cas/src/stream/
invariants:
  - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: `CasContentClass::Stream` chunks scrub continuously before chunk cutoffs and BLAKE3 hashing, never persisting unredacted chunk digests.'
acceptance_criteria:
  - 'AC-1: Sealing multi-megabyte streams produces deterministic `64–256 KiB` scrubbed Zstd chunks, hot `live.log` tailing works concurrently, and tail-chunk extraction reads only trailing chunks.'
status: planned
subtasks:
  - subtask_ref: deterministic-chunk-boundary-sealer
    title: "Implement 64-256 KiB deterministic chunk boundary sealer piping through scrub/ into blob/ storage"
  - subtask_ref: live-log-hot-tail-and-range-reader
    title: "Implement live.log concurrent tailer and O(1) trailing-chunk stream materializer"
```

### task: gate-receipt-v1-manifest-reader-writer

```yaml
task_ref: gate-receipt-v1-manifest-reader-writer
target: "Implement acdd.gate_receipt.v1 JSON manifest schema, CAS-backed serialization, scrubber_version tracking, and raw/compact transcript + task_diff + verify_output + sandbox_egress_audit readers"
contract_revision: 2
depends_on:
  - cas-layout-atomic-blob-store-and-content-class
tags:
  - default
max_net_loc: 280
scope:
  - crates/acdd-cas/src/receipt/
invariants:
  - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Every `acdd.gate_receipt.v1` records `scrubber_version`, ordered chunk `cas://b3:*` digests, and separates `raw` operator logs from caller-supplied `compact` projections.'
acceptance_criteria:
  - 'AC-1: `GateReceiptV1` round-trips cleanly via CAS manifests, rejects unknown schema versions fail-closed, and resolves tail chunks for `verify_output` and `session_transcript_chunks`.'
status: planned
subtasks:
  - subtask_ref: gate-receipt-v1-schema-and-codec
    title: "Define GateReceiptV1 struct (scrubber_version, task_diff, raw/compact chunks, verify_output, sandbox_egress_audit) and strict JSON validation"
  - subtask_ref: receipt-cas-store-and-tail-query
    title: "Implement CAS manifest store/load and selective tail-chunk resolution for remote UI and audit consumers"
```

### task: lease-dir-ttl-lifecycle-and-heartbeat

```yaml
task_ref: lease-dir-ttl-lifecycle-and-heartbeat
target: "Implement TTL-governed ephemeral lease-dir directories under ~/.acdd/cas/leases/<id>/ (std timestamp + BLAKE3 IDs, zero ulid/rand crate dependency) with advisory flock (via acdd-core::platform::lock, zero unsafe in acdd-cas) + active heartbeat renewal and orphan reclamation"
contract_revision: 2
depends_on:
  - cas-layout-atomic-blob-store-and-content-class
tags:
  - default
max_net_loc: 300
scope:
  - crates/acdd-cas/src/lease/
invariants:
  - 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: Active `lease-dir` handles maintain `flock` (via `acdd-core::platform::lock`) and heartbeat timestamp updates so live processes never suffer premature TTL eviction.'
acceptance_criteria:
  - 'AC-2: Live leased directories survive expired nominal TTLs while held under `flock`/heartbeat, and dead/expired `lease-dir` trees outside `/tmp` reclaim cleanly.'
status: planned
subtasks:
  - subtask_ref: lease-dir-create-flock-and-heartbeat
    title: "Implement leases/<ulid>/ creation (0700), advisory flock acquisition via acdd-core, and periodic lease heartbeat renewal"
  - subtask_ref: lease-dir-reaper-and-cleanup
    title: "Implement safe non-blocking lease inspection and expired orphan lease-dir tree reclamation"
```

### task: pin-registry-grace-ttl-gc-and-shred

```yaml
task_ref: pin-registry-grace-ttl-gc-and-shred
target: "Implement concurrent-safe pin registry (acdd-core::platform::lock + atomic rename), initial grace-TTL protection, deterministic gc --max-size eviction, and emergency shred in crates/acdd-cas"
contract_revision: 2
depends_on:
  - cas-layout-atomic-blob-store-and-content-class
tags:
  - default
max_net_loc: 340
scope:
  - crates/acdd-cas/src/pin/
  - crates/acdd-cas/src/gc/
invariants:
  - 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: `gc --max-size` never deletes blobs inside grace-TTL or pinned manifests, evicts strictly in oldest-unpinned-LRU order, and `shred` refuses pinned targets unless `--force`.'
acceptance_criteria:
  - 'AC-2: Concurrent `put` + `gc` races preserve newly referenced blobs via grace-TTL touch, `pin` protects receipt manifests transitively, `gc --max-size` meets target quotas deterministically, and `shred` removes target blobs physically.'
status: planned
subtasks:
  - subtask_ref: locked-pin-registry-and-manifest-reachability
    title: "Implement flock-serialized pin registry and transitive GateReceiptV1 chunk reachability walk"
  - subtask_ref: grace-ttl-deterministic-gc-and-shred
    title: "Implement grace-TTL protection, deterministic LRU gc --max-size eviction, and emergency blob shred"
```

### task: cas-cli-concurrency-matrix-and-docs

```yaml
task_ref: cas-cli-concurrency-matrix-and-docs
target: "Wire acdd-cas [[bin]] CLI subcommands (put, cat, materialize, seal-stream, receipt, lease-dir, pin, gc, shred; Class 3 BinaryManifestBundle describe-manifest publication wires in Wave 3 STATE-004 alongside CasDomainProvider after STATE-001/STATE-002 extension manifest host caching lands so Wave 1 stays 100% disjoint from STATE-001) under crates/acdd-cas/src/cli/ (matching ARCH-CLAP-SINGLE-OWNER) + main.rs (returning std::process::ExitCode with zero std::process::exit() and typed CasError -> AcddError) + lib.rs library exports (CasDigest, blob/pin/lease/receipt APIs for Wave 2 GW-001 CAS_HAVE/CAS_WANT & GC leases, exercising every pub item with zero unused_public_api), add concurrency and symlink-rejection integration matrices, and rewrite crates/acdd-cas/AGENTS.md (Content-Addressed Vault + ADR 0023 Class 3 contract) and docs/reference/cli-acdd-cas.md"
contract_revision: 2
depends_on:
  - chunked-stream-sealer-and-live-log-tail
  - gate-receipt-v1-manifest-reader-writer
  - lease-dir-ttl-lifecycle-and-heartbeat
  - pin-registry-grace-ttl-gc-and-shred
tags:
  - default
max_net_loc: 360
scope:
  - crates/acdd-cas/src/lib.rs
  - crates/acdd-cas/src/cli/
  - crates/acdd-cas/src/main.rs
  - crates/acdd-cas/tests/cas_matrix.rs
  - crates/acdd-cas/AGENTS.md
  - docs/reference/cli-acdd-cas.md
invariants:
  - 'INV-CAS-ATOMIC-CONFINED-STORE: All `acdd-cas` CLI invocations honor `O_NOFOLLOW`, bounded chunk/memory caps, `ARCH-CLAP-SINGLE-OWNER` (`crates/acdd-cas/src/cli/**`), zero `unused_public_api`, and zero `/tmp` scratch leakage (`BEFORE == AFTER`).'
acceptance_criteria:
  - 'AC-2: `acdd-cas` CLI subcommands, concurrent `put`/`gc` stress tests, chunk-boundary secret scrubbing, `lease-dir` heartbeat tests, `acdd lint --categories all`, and `acdd docs check` pass.'
status: planned
subtasks:
  - subtask_ref: acdd-cas-binary-cli-wiring
    title: "Implement crates/acdd-cas/src/{cli/,main.rs} exposing put, cat, materialize, seal-stream, receipt, lease-dir, pin, gc, and shred with std::process::ExitCode and finalize lib.rs exports"
  - subtask_ref: cas-concurrency-matrix-and-reference-doc
    title: "Add crates/acdd-cas/tests/cas_matrix.rs, rewrite crates/acdd-cas/AGENTS.md under ADR 0019 + ADR 0023, and document all commands and invariants in docs/reference/cli-acdd-cas.md"
```

## Negative boundaries

- No SQLite, `tree-sitter`, HTTP, `unsafe`, or async runtime dependencies inside `crates/acdd-cas` (reflink `unsafe` is strictly confined inside `crates/acdd-core/src/fs/cow.rs`).
- No raw secret bytes entering `Stream` chunk payloads or BLAKE3 digests, and no byte-level scrubbing mutating `Opaque` binary blobs.
- No unmanaged `/tmp` directories created by `lease-dir` or blob staging.
- No silent deletion of active pinned blobs, live-heartbeat `lease-dir` trees, or blobs within their initial grace-TTL window.

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: Covers `clone_or_copy_confined`, `CasDigest`, `CasContentClass::Stream | Opaque`, plaintext-BLAKE3 + Zstd, `scrubber_version`, `64–256 KiB` chunking, `acdd.gate_receipt.v1`, `flock`-heartbeat `lease-dir`, concurrent pin registry, grace-TTL GC, `shred`, `cli/` + `main.rs`, `AGENTS.md`, and reference docs across 7 tasks.
- **Correctness**: Closes every P1/P2 gap from the DAG audit (`Opaque` vs `Stream`, Zstd non-determinism, `put`/GC touch race, directory `fsync`, `0700`/`0400` permissions, `materialize` reflink/copy safety, `ARCH-CLAP-SINGLE-OWNER` `cli/**`, `unused_public_api`).
- **Coherence**: Builds cleanly on `CORE-001` scaffolding in strictly disjoint waves with zero `protected_paths`, `Cargo.lock`, or Wave 1 overlap.
