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
| Ephemeral runner scratch cleanup | Unmanaged `/tmp` trees leaked on `SIGKILL` | **`leases/<id>/` with `flock` + heartbeat** and deterministic TTL reclamation |
| Remote/mobile receipt inspection | Multi-megabyte full-log fetches | **Compact `acdd.gate_receipt.v1` JSON** + $O(1)$ tail-chunk materialization |

## Governing Decisions

| Decision | Constraint for this specification |
|---|---|
| [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md) | `crates/acdd-cas` depends strictly on `acdd-core`, `blake3`, `zstd`, `clap`, `serde`, and `serde_json` (zero SQLite, Tree-sitter, `libc`, `regex`, `ulid`, `rand`, or async runtime); manifests and `install.sh` are owned by `CORE-001`; `CasError` converts into `AcddError` and `main.rs` returns `std::process::ExitCode` with zero `std::process::exit()`. |
| [ADR 0019](../../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md) | Pre-hash scrubbing on `CasContentClass::Stream`, BLAKE3 over scrubbed plaintext prior to Zstd, `O_NOFOLLOW` + parent-dir `fsync` + `0400` atomic rename, `acdd_core::fs::clone_or_copy_confined`, `acdd.gate_receipt.v1`, grace-TTL GC, and `lease-dir`. |
| [ADR 0023](../../adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md) | `crates/acdd-cas` implements the **Content-Addressed Vault** metaphor and co-evolves its explicit submodule ownership map in `crates/acdd-cas/AGENTS.md` in Wave 0 so all downstream builders and `arch_review` receive live ownership rules via `paths.instructions`. |

## Planned Public Seam Surface

Wave 0–3 domain modules expose narrow public facades consumed by Wave 4 `[[bin]] acdd-cas` (`crates/acdd-cas/src/cli/`) and Wave 2–3 sibling crates (`GW-001`, `CODE-002`, `STATE-004`, `UI-001`):

- **Vault Core & Confined Layout (`crates/acdd-cas/src/{error,digest,layout}.rs`)**: `CasError`, `CasDigest::from_bytes`, `CasDigest::parse_hex`, `CasDigest::parse_uri`, `CasDigest::to_uri`, `CasDigest::as_hex`, `CasDigest::shard_prefix`, `CasContentClass`, `ScrubberVersion::new`, `ScrubberVersion::as_str`, `CasLayout::open`, `CasLayout::root`, `CasLayout::blob_path`, `CasLayout::ensure_shard_dir`, `CasLayout::open_temp_file`, `CasLayout::sync_parent_dir`, `CasLayout::read_confined_bounded`, `CasLayout::remove_confined_tree`.
- **CoW & Atomic Blob Store (`crates/acdd-core/src/fs/cow.rs`, `crates/acdd-cas/src/blob/`)**: `acdd_core::fs::clone_or_copy_confined`, `CopyMethod`, `BlobEntry`, `MaterializeMode`, `PutOutcome`, `BlobStore::open`, `BlobStore::put`, `BlobStore::cat`, `BlobStore::materialize`, `BlobStore::list_blobs`, `BlobStore::blob_metadata`, `BlobStore::remove_blob`.
- **Pre-Hash Scrubber (`crates/acdd-cas/src/scrub/`)**: `CURRENT_SCRUBBER_VERSION`, `StreamScrubber::new`, `StreamScrubber::version`, `StreamScrubber::scrub_chunk`, `StreamScrubber::finish`.
- **Chunked Streams & Live Tail (`crates/acdd-cas/src/stream/`)**: `StreamMode`, `SealedStream`, `StreamSealer::new`, `StreamSealer::push`, `StreamSealer::finish`, `LiveLogTailer::open`, `LiveLogTailer::read_available`, `materialize_tail_chunks`.
- **GateReceipt v1 (`crates/acdd-cas/src/receipt/`)**: `GATE_RECEIPT_V1_SCHEMA`, `TranscriptStreams`, `TranscriptTrack`, `GateReceiptV1`, `GateReceiptV1::validate`, `GateReceiptV1::referenced_digests`, `ReceiptStore::new`, `ReceiptStore::store_receipt`, `ReceiptStore::load_receipt`, `ReceiptStore::tail_verify_output`, `ReceiptStore::tail_transcript`.
- **Managed Lease Dirs (`crates/acdd-cas/src/lease/`)**: `LeaseId::parse`, `LeaseId::as_str`, `LeaseMetadata`, `LeaseDir::acquire`, `LeaseDir::lease_id`, `LeaseDir::path`, `LeaseDir::work_dir`, `LeaseDir::renew_heartbeat`, `LeaseDir::set_referenced_digests`, `LeaseReapReport`, `LeaseReaper::reap_expired`, `LeaseReaper::active_lease_digests`.
- **Pins, GC & Shred (`crates/acdd-cas/src/{pin,gc}/`)**: `PinKind`, `PinEntry`, `PinRegistry::new`, `PinRegistry::pin`, `PinRegistry::unpin`, `PinRegistry::list`, `PinRegistry::reachable_digests`, `GcPolicy`, `GcReport`, `ShredPolicy`, `GcEngine::new`, `GcEngine::collect_garbage`, `GcEngine::shred`.

## Tasks in this milestone

### task: cas-vault-core-contracts-layout-and-agents

```yaml
task_ref: cas-vault-core-contracts-layout-and-agents
target: "Establish Wave 0 Content-Addressed Vault foundation in crates/acdd-cas: typed CasError -> AcddError, validated CasDigest/CasContentClass/ScrubberVersion, confined 0700 CasLayout routing all O_NOFOLLOW staging/reads/dirs through public acdd_core::fs::confined_{dirs,io} seams (zero libc in acdd-cas, bounded-depth recursive remove_confined_tree obeying ARCH-READ-DIR-WALK-SINGLE-OWNER and ARCH-V010-NO-UNCONFINED-FS-COPY-OR-REMOVE), Wave 0 crates/acdd-cas/AGENTS.md with explicit submodule ownership map, doc-only Wave 1-3 module stubs in lib.rs, and canonical tests/cas_matrix.rs harness with shared deterministic TestClock"
contract_revision: 1
depends_on: []
tags:
  - default
max_net_loc: 460
scope:
  - crates/acdd-cas/AGENTS.md
  - crates/acdd-cas/src/lib.rs
  - crates/acdd-cas/src/error.rs
  - crates/acdd-cas/src/digest.rs
  - crates/acdd-cas/src/layout.rs
  - crates/acdd-cas/src/blob/mod.rs
  - crates/acdd-cas/src/scrub/mod.rs
  - crates/acdd-cas/src/stream/mod.rs
  - crates/acdd-cas/src/receipt/mod.rs
  - crates/acdd-cas/src/lease/mod.rs
  - crates/acdd-cas/src/pin/mod.rs
  - crates/acdd-cas/src/gc/mod.rs
  - crates/acdd-cas/tests/cas_matrix.rs
  - crates/acdd-cas/tests/cas_matrix/blob_layout.rs
  - crates/acdd-cas/tests/cas_matrix/stream.rs
  - crates/acdd-cas/tests/cas_matrix/receipt.rs
  - crates/acdd-cas/tests/cas_matrix/lease.rs
  - crates/acdd-cas/tests/cas_matrix/pin_gc.rs
  - crates/acdd-cas/tests/cas_matrix/cli.rs
invariants:
  - 'INV-CAS-ATOMIC-CONFINED-STORE: `~/.acdd/cas/` root confinement enforces `0700` permissions, `O_NOFOLLOW` temp staging and parent-dir sync strictly through public `acdd_core::fs::confined_{dirs,io}` seams (zero `libc`/`unsafe` in `crates/acdd-cas`), bounded metadata reads, and symlink-safe confined recursive removal without `fs::remove_dir_all` or stack-driven `read_dir` loops; `crates/acdd-cas/AGENTS.md` publishes the Content-Addressed Vault submodule ownership map in Wave 0.'
acceptance_criteria:
  - 'AC-1: `CasDigest`, `ScrubberVersion`, `CasError -> AcddError`, `CasLayout` (`0700` bootstrap, shard validation, `O_NOFOLLOW` staging/symlink rejection, bounded reads, symlink-safe `remove_confined_tree`), and shared `TestClock` pass in `crates/acdd-cas/tests/cas_matrix.rs` with zero `unused_public_api` or `over_wide_visibility` findings; `crates/acdd-cas/AGENTS.md` documents the full submodule ownership map.'
status: planned
subtasks:
  - subtask_ref: vault-contracts-error-digest-and-agents
    title: "Implement CasError -> AcddError, CasDigest/CasContentClass/ScrubberVersion, doc-only module stubs in lib.rs, and Wave 0 crates/acdd-cas/AGENTS.md submodule ownership map"
  - subtask_ref: confined-cas-layout-and-test-clock-harness
    title: "Implement 0700 confined CasLayout over public acdd_core::fs::confined_{dirs,io} seams plus canonical tests/cas_matrix.rs with shared TestClock and layout isolation tests"
```

### task: cas-layout-atomic-blob-store-and-content-class

```yaml
task_ref: cas-layout-atomic-blob-store-and-content-class
target: "Implement acdd_core::fs::clone_or_copy_confined (Linux FICLONE, macOS clonefile, O_NOFOLLOW fallback returning CopyMethod) in crates/acdd-core/src/fs/cow.rs and atomic plaintext-BLAKE3 + Zstd BlobStore (open, put with Clock-driven dedup grace-TTL mtime touch, bounded-decode BLAKE3-verified cat, materialize via Isolated CoW/copy or ReadOnlyHardlink, plus GC-facing list_blobs/blob_metadata/remove_blob) in crates/acdd-cas/src/blob/"
contract_revision: 4
depends_on:
  - cas-vault-core-contracts-layout-and-agents
tags:
  - default
max_net_loc: 420
scope:
  - crates/acdd-core/src/fs/cow.rs
  - crates/acdd-core/src/fs/mod.rs
  - crates/acdd-cas/src/blob/
  - crates/acdd-cas/tests/cas_matrix/blob_layout.rs
invariants:
  - 'INV-CAS-ATOMIC-CONFINED-STORE: `clone_or_copy_confined` confines OS reflink `unsafe` strictly inside `crates/acdd-core/src/fs/cow.rs`; BLAKE3 digests (`CasDigest`) compute strictly over uncompressed plaintext prior to Zstd framing; `put` updates grace-TTL mtime on deduplicated hits; `materialize` preserves isolation via CoW reflink/copy (never sharing mutable `0400` hardlinks unless explicitly requested read-only); and `BlobStore` owns GC blob enumeration, mtime inspection, and physical removal.'
acceptance_criteria:
  - 'AC-1: `clone_or_copy_confined`, `BlobStore::{put, cat, materialize, list_blobs, blob_metadata, remove_blob}` pass symlink-rejection (`O_NOFOLLOW`), `0700`/`0400` mode checks, cross-version deterministic plaintext BLAKE3 identity, `Opaque` binary round-trips, zip-bomb cap, and deduplicated grace-TTL refresh checks via shared `TestClock` in `crates/acdd-cas/tests/cas_matrix/blob_layout.rs` with zero `unused_public_api` or `over_wide_visibility` findings.'
status: planned
subtasks:
  - subtask_ref: cow-reflink-confined-core
    title: "Implement acdd_core::fs::clone_or_copy_confined and CopyMethod in crates/acdd-core/src/fs/{cow.rs,mod.rs} with Linux FICLONE, macOS clonefile, and O_NOFOLLOW copy fallback"
  - subtask_ref: atomic-blob-store-and-gc-ops
    title: "Implement plaintext-BLAKE3 + Zstd BlobStore put/cat/materialize/list_blobs/blob_metadata/remove_blob with parent-dir fsync, 0400 mode, dedup grace-TTL touch, and blob_layout isolation matrix"
```

### task: prehash-streaming-secret-scrubber

```yaml
task_ref: prehash-streaming-secret-scrubber
target: "Implement deterministic byte-level streaming pre-hash secret scrubber (zero regex crate dependency) with bounded sliding overlap window and stateful multi-line PEM suppression for chunk-boundary secrets (API_KEY, *_SECRET, *_TOKEN, *_PASSWORD, Bearer, JWT, PEM blocks) reusing ScrubberVersion in crates/acdd-cas/src/scrub/"
contract_revision: 3
depends_on:
  - cas-layout-atomic-blob-store-and-content-class
tags:
  - default
max_net_loc: 360
scope:
  - crates/acdd-cas/src/scrub/
invariants:
  - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Streaming scrubbing emits identical redacted byte streams regardless of input buffer split points and increments `scrubber_version` on pattern updates.'
acceptance_criteria:
  - 'AC-1: Pure in-memory pattern-matrix tests spanning `API_KEY`, `*_SECRET`, `*_TOKEN`, `*_PASSWORD`, Bearer/JWT headers, and multi-line PEM blocks split across arbitrary byte offsets produce zero raw secrets.'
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
target: "Implement live.log hot-tail writer/tailer and 64-256 KiB deterministic chunk sealer calling pre-hash scrubbing continuously before BLAKE3+Zstd blob storage plus O(1) trailing-chunk stream materialization"
contract_revision: 3
depends_on:
  - prehash-streaming-secret-scrubber
tags:
  - default
max_net_loc: 360
scope:
  - crates/acdd-cas/src/stream/
  - crates/acdd-cas/tests/cas_matrix/stream.rs
invariants:
  - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: `CasContentClass::Stream` chunks scrub continuously before chunk cutoffs and BLAKE3 hashing, never persisting unredacted chunk digests.'
acceptance_criteria:
  - 'AC-1: Sealing multi-megabyte streams produces deterministic `64–256 KiB` scrubbed Zstd chunks, hot `live.log` tailing works concurrently, and tail-chunk extraction reads only trailing chunks in `crates/acdd-cas/tests/cas_matrix/stream.rs`.'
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
target: "Implement acdd.gate_receipt.v1 JSON manifest schema (deny_unknown_fields), CAS-backed serialization, scrubber_version tracking, referenced_digests projection, and raw/compact transcript + task_diff + verify_output + sandbox_egress_audit tail readers"
contract_revision: 3
depends_on:
  - cas-layout-atomic-blob-store-and-content-class
tags:
  - default
max_net_loc: 300
scope:
  - crates/acdd-cas/src/receipt/
  - crates/acdd-cas/tests/cas_matrix/receipt.rs
invariants:
  - 'INV-CAS-CONTENT-CLASS-AND-PREHASH: Every `acdd.gate_receipt.v1` records `scrubber_version`, ordered chunk `cas://b3:*` digests, and separates `raw` operator logs from caller-supplied `compact` projections.'
acceptance_criteria:
  - 'AC-1: `GateReceiptV1` round-trips cleanly via CAS manifests, rejects unknown schema versions and unknown fields fail-closed, and resolves tail chunks for `verify_output` and `session_transcript_chunks` in `crates/acdd-cas/tests/cas_matrix/receipt.rs`.'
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
target: "Implement TTL-governed ephemeral lease-dir directories under ~/.acdd/cas/leases/<id>/ (std timestamp + BLAKE3 IDs, zero ulid/rand crate dependency) with bounded advisory flock (via acdd_core::platform::lock, zero unsafe in acdd-cas) + Clock-driven heartbeat renewal, active-lease digest reporting, and symlink-safe orphan reclamation via CasLayout::remove_confined_tree"
contract_revision: 3
depends_on:
  - cas-layout-atomic-blob-store-and-content-class
tags:
  - default
max_net_loc: 320
scope:
  - crates/acdd-cas/src/lease/
  - crates/acdd-cas/tests/cas_matrix/lease.rs
invariants:
  - 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: Active `lease-dir` handles maintain bounded `flock` (via `acdd_core::platform::lock`) and heartbeat timestamp updates so live processes never suffer premature TTL eviction.'
acceptance_criteria:
  - 'AC-2: Live leased directories survive expired nominal TTLs while held under `flock`/heartbeat, active lease digest references stay visible to GC, and dead/expired `lease-dir` trees outside `/tmp` reclaim cleanly via shared `TestClock` in `crates/acdd-cas/tests/cas_matrix/lease.rs`.'
status: planned
subtasks:
  - subtask_ref: lease-dir-create-flock-and-heartbeat
    title: "Implement leases/<id>/ creation (0700), bounded advisory flock acquisition via acdd-core, and periodic lease heartbeat renewal"
  - subtask_ref: lease-dir-reaper-and-cleanup
    title: "Implement safe non-blocking lease inspection, active-lease digest query, and expired orphan lease-dir tree reclamation"
```

### task: pin-registry-grace-ttl-gc-and-shred

```yaml
task_ref: pin-registry-grace-ttl-gc-and-shred
target: "Implement concurrent-safe pin registry (acdd_core::platform::lock bounded lock + atomic rename) reusing crate::receipt::GateReceiptV1 for transitive chunk reachability, initial grace-TTL + active-lease protection reusing crate::lease and BlobStore::{list_blobs,blob_metadata,remove_blob}, deterministic gc --max-size eviction, and emergency shred in crates/acdd-cas"
contract_revision: 4
depends_on:
  - cas-layout-atomic-blob-store-and-content-class
  - gate-receipt-v1-manifest-reader-writer
  - lease-dir-ttl-lifecycle-and-heartbeat
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-cas/src/pin/
  - crates/acdd-cas/src/gc/
  - crates/acdd-cas/tests/cas_matrix/pin_gc.rs
invariants:
  - 'INV-CAS-GRACE-TTL-AND-LEASE-DIR: `gc --max-size` never deletes blobs inside grace-TTL, active leases, or pinned manifests (transitively via `GateReceiptV1`), evicts strictly in oldest-unpinned-LRU order, and `shred` refuses pinned targets unless `ShredPolicy::Force`.'
acceptance_criteria:
  - 'AC-2: Concurrent `put` + `gc` races preserve newly referenced blobs via grace-TTL touch, `pin` protects receipt manifests transitively, active leases protect referenced blobs, `gc --max-size` meets target quotas deterministically, and `shred` removes target blobs physically via shared `TestClock` in `crates/acdd-cas/tests/cas_matrix/pin_gc.rs`.'
status: planned
subtasks:
  - subtask_ref: locked-pin-registry-and-manifest-reachability
    title: "Implement bounded-flock pin registry and transitive GateReceiptV1 chunk reachability walk via crate::receipt"
  - subtask_ref: grace-ttl-deterministic-gc-and-shred
    title: "Implement grace-TTL + active-lease protection, deterministic LRU gc --max-size eviction, and emergency blob shred"
```

### task: cas-cli-binary-wiring-and-library-exports

```yaml
task_ref: cas-cli-binary-wiring-and-library-exports
target: "Wire standalone acdd-cas [[bin]] CLI subcommands (put, cat, materialize, seal-stream, receipt, lease-dir, pin, gc, shred; Class 3 BinaryManifestBundle describe-manifest defers to Wave 3 STATE-004 per spec) under crates/acdd-cas/src/cli/ (owned by mod cli in src/main.rs, obeying ARCH-CLAP-SINGLE-OWNER and returning std::process::ExitCode with zero std::process::exit() and typed CasError -> AcddError), finalize crates/acdd-cas/src/lib.rs pub use library exports (exercising every pub item with zero unused_public_api or over_wide_visibility), and verify CLI subcommands and symlink rejection in crates/acdd-cas/tests/cas_matrix/cli.rs"
contract_revision: 1
depends_on:
  - chunked-stream-sealer-and-live-log-tail
  - gate-receipt-v1-manifest-reader-writer
  - lease-dir-ttl-lifecycle-and-heartbeat
  - pin-registry-grace-ttl-gc-and-shred
tags:
  - default
max_net_loc: 460
scope:
  - crates/acdd-cas/src/lib.rs
  - crates/acdd-cas/src/cli/
  - crates/acdd-cas/src/main.rs
  - crates/acdd-cas/tests/cas_matrix/cli.rs
invariants:
  - 'INV-CAS-ATOMIC-CONFINED-STORE: All `acdd-cas` CLI invocations honor `O_NOFOLLOW`, bounded stdin/chunk/memory caps, `ARCH-CLAP-SINGLE-OWNER` (`crates/acdd-cas/src/cli/**`), `ARCH-V010-NO-PROCESS-EXIT-IN-CLI`, and zero `unused_public_api` or `over_wide_visibility`.'
acceptance_criteria:
  - 'AC-2: All 9 `acdd-cas` CLI subcommands, typed JSON/text outputs, `ExitCode` mappings, symlink rejection, and `acdd lint --categories all` pass in `crates/acdd-cas/tests/cas_matrix/cli.rs`.'
status: planned
subtasks:
  - subtask_ref: acdd-cas-binary-cli-wiring
    title: "Implement crates/acdd-cas/src/{cli/,main.rs} exposing put, cat, materialize, seal-stream, receipt, lease-dir, pin, gc, and shred with std::process::ExitCode and finalize lib.rs exports"
  - subtask_ref: cli-subcommand-and-confinement-matrix
    title: "Add CLI subcommand, ExitCode, JSON envelope, and symlink-rejection tests in crates/acdd-cas/tests/cas_matrix/cli.rs"
```

### task: cas-cli-concurrency-matrix-and-docs

```yaml
task_ref: cas-cli-concurrency-matrix-and-docs
target: "Add multi-thread/multi-process concurrent put/gc/pin/lease stress and /tmp zero-leakage integration matrices in crates/acdd-cas/tests/cas_matrix/{mod,cli}.rs, reconcile crates/acdd-cas/AGENTS.md with finalized CLI and library exports under ADR 0019 + ADR 0023, and author complete operator reference documentation in docs/reference/cli-acdd-cas.md"
contract_revision: 4
depends_on:
  - cas-cli-binary-wiring-and-library-exports
tags:
  - default
max_net_loc: 300
scope:
  - crates/acdd-cas/tests/cas_matrix.rs
  - crates/acdd-cas/tests/cas_matrix/cli.rs
  - crates/acdd-cas/AGENTS.md
  - docs/reference/cli-acdd-cas.md
invariants:
  - 'INV-CAS-ATOMIC-CONFINED-STORE: End-to-end concurrent `put`/`gc`/`pin`/`lease-dir` stress runs leave zero `/tmp` scratch leakage (`BEFORE == AFTER`), zero lost or corrupt blobs, and `docs/reference/cli-acdd-cas.md` + `crates/acdd-cas/AGENTS.md` stay synchronized with live CLI and library surfaces.'
acceptance_criteria:
  - 'AC-2: Concurrent `put`/`gc` stress tests, chunk-boundary CLI secret scrubbing, `lease-dir` heartbeat tests, `acdd lint --categories all`, and `acdd docs check` pass with zero findings.'
status: planned
subtasks:
  - subtask_ref: cas-concurrency-stress-and-leak-matrix
    title: "Add multi-thread/multi-process put/gc/pin/lease stress and /tmp BEFORE==AFTER assertions in crates/acdd-cas/tests/cas_matrix/"
  - subtask_ref: cas-agents-reconcile-and-reference-doc
    title: "Finalize crates/acdd-cas/AGENTS.md under ADR 0019 + ADR 0023 and author docs/reference/cli-acdd-cas.md covering all commands, GateReceipt v1, exit codes, and invariants"
```

## Negative boundaries

- No SQLite, `tree-sitter`, HTTP, `unsafe`, or async runtime dependencies inside `crates/acdd-cas` (reflink `unsafe` is strictly confined inside `crates/acdd-core/src/fs/cow.rs`).
- No raw secret bytes entering `Stream` chunk payloads or BLAKE3 digests, and no byte-level scrubbing mutating `Opaque` binary blobs.
- No unmanaged `/tmp` directories created by `lease-dir` or blob staging.
- No silent deletion of active pinned blobs, live-heartbeat `lease-dir` trees, or blobs within their initial grace-TTL window.

## Three-axis audit (Completeness, Correctness, Coherence)

- **Completeness**: Covers `clone_or_copy_confined`, `CasDigest`, `CasContentClass::Stream | Opaque`, plaintext-BLAKE3 + Zstd, `scrubber_version`, `64–256 KiB` chunking, `acdd.gate_receipt.v1`, `flock`-heartbeat `lease-dir`, concurrent pin registry, grace-TTL GC, `shred`, `cli/` + `main.rs`, `AGENTS.md`, and reference docs across 9 tasks.
- **Correctness**: Closes every P1/P2 gap from the DAG audit (`Opaque` vs `Stream`, Zstd non-determinism, `put`/GC touch race, directory `fsync`, `0700`/`0400` permissions, `materialize` reflink/copy safety, `ARCH-CLAP-SINGLE-OWNER` `cli/**`, `unused_public_api`).
- **Coherence**: Builds cleanly on `CORE-001` scaffolding in strictly disjoint waves with zero `protected_paths`, `Cargo.lock`, or Wave 1 overlap.
