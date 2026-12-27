---
title: "ADR 0019: Chunked Stream CAS, Pre-Hash Secret Scrubbing, CoW Overlays, and GC Leases"
doc_type: adr
status: accepted
---

# ADR 0019: Chunked Stream CAS, Pre-Hash Secret Scrubbing, CoW Overlays, and GC Leases

## Status

Accepted for the `v0.10` architecture. Extends [ADR 0007](0007-sqlite-code-map-concurrency-and-staged-publication.md) and [ADR 0009](0009-incremental-delta-and-transitive-relinking.md).

## Context

Multi-worktree swarm runs and cross-host execution produce two classes of high-volume artifacts:

1. Live `verify` command logs, ACP/MCP transcripts, and egress audit trails that grow incrementally and cannot wait for process exit or rewrite multi-megabyte files on every flush, yet must never persist raw secrets under content-addressed hashes.
2. Per-worktree `.composed.sqlite` code-map overlays (`~160+ MiB` each) and `/tmp` scratch trees that cause disk I/O storms when copied eagerly or leaked after `SIGKILL`, plus distributed `CAS_HAVE`/`CAS_WANT` transfers that race concurrent garbage collection.

## Decision

### 1. Lock-Free `acdd-cas` Layout and `Chunked Stream + Manifest` Sealing

- `crates/acdd-cas` (`[lib]` + `[[bin]] acdd-cas`, depending only on `acdd-core`, `blake3`, `zstd`, `clap`, and `serde`/`serde_json`) manages `~/.acdd/cas/` (`0700` root):
  - `blobs/b3/<ab>/<blake3_hex>.zst`: immutable compressed blobs written via `tmp/<pid>-<rand>` under `O_NOFOLLOW`, file `fsync`, chmod `0400`, atomic `rename`, and parent directory `fsync`.
  - `leases/<id>/`: TTL-governed ephemeral working directories (`acdd-cas lease-dir --ttl <dur>`, std timestamp + BLAKE3 IDs) with `flock`/heartbeat renewal replacing unmanaged `/tmp` directories for remote runners, `NEED_BASE` isolated Git `candidate_object_dir` packs (so rebases never accumulate orphaned packfiles on remote hosts), and scratch builds.
- Content enters `acdd-cas` under two explicit content classes:
  - **`CasContentClass::Stream` (live transcripts, `verify` logs, egress audits)**: Output appends directly to `<workspace>/.acdd/run/<run_id>/live.log` for zero-latency local tailing while completed `64–256 KiB` line/frame segments pass **streaming pre-hash secret scrubbing** (`*_KEY`, `*_SECRET`, `*_TOKEN`, `*_PASSWORD`, Bearer/JWT headers, PEM blocks; `scrubber_version` recorded in manifests) **before** computing **BLAKE3 over the scrubbed plaintext** (ensuring cross-host Zstd-version-independent deduplication) and compressing into Zstandard frames (`INV-CAS-SCRUB-BEFORE-HASH`). Session streams seal both `--mode raw` and `--mode compact`.
  - **`CasContentClass::Opaque` (`DirtyOverlayFrame`, isolated Git bundles)**: Hashed over exact raw bytes without text mutation, enforcing secret hygiene by excluding sensitive workspace paths (`.env*`, keys, `.acdd/*.sqlite*`) at frame assembly time.
  - **Gate receipt manifest (`acdd.gate_receipt.v1`)**: Sealed on gate completion by the control-plane receipt usecase (`STATE-004`), referencing `task_diff`, `session_transcript_chunks`, `verify_output`, and `sandbox_egress_audit`.

### 2. CoW Reflink Overlays and Bounded LRU Composition Cache

- `acdd_core::fs::clone_or_copy_confined` performs copy-on-write reflinks (`FICLONE` on Linux Btrfs/XFS, `clonefile` on macOS APFS) with confined regular-file copy fallback on non-reflink filesystems (`ext4`, `tmpfs`).
- Worktree code-map composition in `crates/acdd-code` enforces a lock-safe FS-agnostic LRU cap of **2** idle `.composed.sqlite` files per repository (`INV-OVERLAY-CACHE-BOUNDED-FS-AGNOSTIC`), uses `clone_or_copy_confined` where reflinks exist and confined copy on `ext4`/`tmpfs`, matches `primary_db` `32 KiB` `page_size`, transfers pre-persisted delta rows in one pass without re-decoding `local_facts`, and prunes orphaned `.lint-report-*.json` sidecars and dead-worktree lock files.

### 3. Distributed GC Grace Windows, Dedup Touch, and Stale-Submit Salt

- Every newly sealed CAS blob carries an immutable initial grace-TTL window during which `acdd-cas gc --max-size` never evicts it; deduplicating `put` calls on an existing blob refresh (`touch`) its grace timestamp to prevent dedup-vs-GC races; and in-flight L4 RPC envelopes hold in-memory leases on referenced `cas://b3:*` digests until `CAS_WANT` replication completes.
- `acdd-cas shred <hash>` provides explicit emergency physical removal of an unpinned blob.
- `acdd-code` folds `(base_tree_oid, overlay_generation)` into `execution_digest_salt` so `acdd submit` fails closed whenever workspace overlay state drifts after verification.

## Consequences

- Worktree overlay storage stays $O(1)$ across all filesystems and near-instantaneous on CoW volumes.
- Secrets never enter content-addressed blob hashes or replicated chunks.
- Mobile and TUI clients stream live tails and fetch compact gate receipts without multi-megabyte log transfers.
