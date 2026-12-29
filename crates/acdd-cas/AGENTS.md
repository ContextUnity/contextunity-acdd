# `acdd-cas` — Crate Router

Read [root instructions](../../AGENTS.md), [ADR 0001](../../docs/adr/0001-crate-dag-and-layer-boundaries.md), [ADR 0018](../../docs/adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0019](../../docs/adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md), and [ADR 0023](../../docs/adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md) before editing this crate.

For operator CLI usage, schemas, exit codes, and lease lifecycle semantics, see [CLI reference: `acdd-cas`](../../docs/reference/cli-acdd-cas.md).

## Local Rules & Ownership

- Keep `acdd-cas` focused on content-addressable chunk storage, pre-hash secret scrubbing, CoW overlays, `GateReceiptV1` manifests, GC leases, and pin-aware garbage collection.
- Depend only on `acdd-core` and frozen CAS dependencies; never pull `acdd-state`, `acdd-index`, `rusqlite`, or `tree-sitter`.
- Keep `#![forbid(unsafe_code)]` at both crate roots (`src/lib.rs`, `src/main.rs`); delegate OS CoW reflinks and confined filesystem/lock primitives to `acdd-core`.
- Confine `clap` parsing to `src/cli/**` (`ARCH-CLAP-SINGLE-OWNER`), return `std::process::ExitCode` from `main`, and never call `std::process::exit`.
- Keep internal dependencies strictly acyclic: `error`/`digest` -> `layout` -> `blob`/`scrub`/`lease` -> `stream`/`receipt` -> `pin` -> `gc`.
- Align future Class 3 `BinaryManifestBundle` publication (`describe-manifest`) with [ADR 0023](../../docs/adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md) without pulling `acdd-state` into this crate.

## Submodule Ownership Map

| Path | Responsibility & Key Exports |
| --- | --- |
| `src/lib.rs` | Library root re-exporting public vault APIs (`#![forbid(unsafe_code)]`). |
| `src/main.rs` | Standalone `acdd-cas` binary entry point returning `std::process::ExitCode`. |
| `src/error.rs` | Closed `CasError` domain enum with typed `AcddError` conversions and `CAS_*` diagnostic codes. |
| `src/digest.rs` | `CasDigest` (BLAKE3, `cas://b3:<hex>`), `CasContentClass` (`Stream`/`Opaque`), and `ScrubberVersion`. |
| `src/layout.rs` | `CasLayout` confined `0700` directory layout, symlink-safe traversal, atomic temp files, and bounded-depth cleanup over `acdd_core::fs::confined_{dirs,io}`. |
| `src/blob/mod.rs` | `BlobStore`, `BlobEntry`, `PutOutcome`, and `MaterializeMode` (`Isolated`, `ReadOnlyHardlink`) with Zstd compression and bounded reads. |
| `src/scrub/mod.rs` | `StreamScrubber` and `CURRENT_SCRUBBER_VERSION` for streaming pre-hash secret redaction across chunk boundaries. |
| `src/stream/mod.rs` | `StreamSealer`, `SealedStream`, `StreamMode` (`Raw`/`Compact`), `LiveLogTailer`, and `materialize_tail_chunks`. |
| `src/receipt/mod.rs` | `GateReceiptV1` (`acdd.gate_receipt.v1`), `ReceiptStore`, `TranscriptStreams`, and `TranscriptTrack`. |
| `src/lease/mod.rs` | `LeaseDir`, `LeaseId`, `LeaseMetadata`, `LeaseReaper`, and `LeaseReapReport` (`flock` + TTL + heartbeat renewal on the library handle). |
| `src/pin/mod.rs` | `PinRegistry`, `PinEntry`, and `PinKind` (`Blob`/`ReceiptManifest`). |
| `src/gc/mod.rs` | `GcEngine`, `GcPolicy`, `GcReport`, and `ShredPolicy` (grace TTL, pin/lease/receipt reachability protection, quota eviction, and shredding). |
| `src/cli/mod.rs` | `clap` parser, global `--root`/`--format` flags, and subcommand dispatch. |
| `src/cli/blob_stream.rs` | Handlers for `put`, `cat`, `materialize`, `seal-stream`, and `tail-live`. |
| `src/cli/receipt_lease_gc.rs` | Handlers for `receipt`, `lease-dir`, `pin`, `gc`, and `shred`. |
| `src/cli/output.rs` | Shared bounded input readers, symlink-checked file opens, typed JSON output DTOs, and `ErrorEnvelope` formatting. |
| `tests/cas_matrix.rs` | Canonical integration test binary and shared deterministic `TestClock`. |
| `tests/cas_matrix/{blob_layout,stream,receipt,lease,pin_gc,cli}.rs` | Submodule contract, concurrency stress, symlink rejection, and zero-`/tmp`-leak matrices. |

## Verification

```bash
cargo clippy -p acdd-cas --all-targets -- -D warnings
cargo test -p acdd-cas --lib
cargo test -p acdd-cas --test cas_matrix
cargo test --test commitment_integrity
```
