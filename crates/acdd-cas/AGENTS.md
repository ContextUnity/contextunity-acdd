# `acdd-cas` — Crate Router

Read [root instructions](../../AGENTS.md), [ADR 0001](../../docs/adr/0001-crate-dag-and-layer-boundaries.md), [ADR 0018](../../docs/adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0019](../../docs/adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md), and [ADR 0023](../../docs/adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md) before editing this crate.

## Architecture: Content-Addressed Vault

Acyclic internal DAG: `error / digest -> layout -> blob / scrub / lease -> stream / receipt -> pin -> gc -> cli`.

## Submodule Ownership Map

| Path | Sole Owner Of |
|---|---|
| `src/error.rs` | `CasError` and `From<CasError> for AcddError` (`CAS_*` diagnostic codes and hints) |
| `src/digest.rs` | `CasDigest` (64-hex BLAKE3 plaintext digest, `cas://b3:*` URI), `CasContentClass`, `ScrubberVersion` |
| `src/layout.rs` | `CasLayout` (`0700` root confinement, shard/tmp/leases/pins paths, `O_NOFOLLOW` staging/reads/parent-dir sync via `acdd_core::fs::confined_{dirs,io}`, byte caps, bounded-depth `remove_confined_tree`) |
| `src/blob/` | Atomic plaintext-BLAKE3 + Zstd `BlobStore` (`put`, `cat`, `materialize`, `list_blobs`, `blob_metadata`, `remove_blob`) |
| `src/scrub/` | Boundary-safe streaming pre-hash secret scrubber (`StreamScrubber`, `CURRENT_SCRUBBER_VERSION`) |
| `src/stream/` | Deterministic `64–256 KiB` chunk sealer, `live.log` hot tailer, and tail-chunk materializer |
| `src/receipt/` | `acdd.gate_receipt.v1` manifest codec, CAS store, and tail readers |
| `src/lease/` | `0700` `leases/<id>/` lifecycle, bounded `flock`, heartbeat renewal, and expired-lease reaper |
| `src/pin/` | Bounded-flock pin registry and transitive `GateReceiptV1` reachability walk |
| `src/gc/` | Grace-TTL + active-lease protection, deterministic LRU `gc --max-size`, and emergency `shred` |
| `src/cli/` + `src/main.rs` | `[[bin]] acdd-cas` CLI (sole `clap` owner, returns `ExitCode`, zero `std::process::exit`) |
| `tests/cas_matrix.rs` + `tests/cas_matrix/*.rs` | Single canonical integration test binary and shared deterministic `TestClock` |

## Local Rules & Ownership

- Depend only on `acdd-core`, `blake3`, `zstd`, `clap`, `serde`, and `serde_json`. Never pull `acdd-state`, `acdd-index`, `rusqlite`, `tree-sitter`, `libc`, `rustix`, `regex`, `ulid`, `rand`, or async runtimes.
- Keep `#![forbid(unsafe_code)]` at the crate root; delegate CoW reflinks to `acdd_core::fs::cow`.
- Route all confined directory, `O_NOFOLLOW` staging, parent-dir sync, and bounded read calls through public `acdd_core::fs::confined_{dirs,io}` seams.
- Never use raw `std::fs::copy`, `std::fs::remove_dir_all`, or stack-driven `while-pop fs::read_dir` loops in `src/`.
- Never call `std::env::temp_dir()`, `tempfile::*`, or `ScopedTempDir::create` inside `src/`.

## Verification

```bash
cargo clippy -p acdd-cas --all-targets -- -D warnings
cargo test -p acdd-cas --test cas_matrix
cargo test --test commitment_integrity
```
