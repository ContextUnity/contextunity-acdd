---
doc_type: api
title: acdd-cas CLI Reference
description: Operator and agent reference for the standalone acdd-cas Content-Addressed Vault binary.
---

# `acdd-cas` CLI reference

`acdd-cas` is the standalone Content-Addressed Vault binary from `crates/acdd-cas` (see [ADR 0018](../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0019](../adr/0019-chunked-stream-cas-cow-overlays-and-gc-leases.md), and [ADR 0023](../adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)). It provides BLAKE3 + Zstd blob storage, streaming pre-hash secret scrubbing, chunked stream sealing, live-log tailing, `GateReceiptV1` manifest handling, TTL lease directories, pin management, garbage collection, and shredding.

See [CLI reference](cli.md) for the main `acdd` binary.

## Global options

| Flag | Default | Description |
| --- | --- | --- |
| `--root <PATH>` | `~/.acdd/cas` | Confined CAS vault root directory. Symlinks are rejected. |
| `--format <text\|json>` | `text` | Output format for structured responses and error envelopes. |
| `--version` | — | Print the `acdd-cas` crate version and exit `0`. |
| `--help` | — | Print command help and exit `0`. |

Digests accepted by commands may be either a bare 64-character lowercase hex BLAKE3 digest or a `cas://b3:<hex>` URI.

## Subcommands

### Blob and stream commands

#### `put`

Store a blob from `--input` or stdin with BLAKE3 addressing and Zstd compression.

```bash
acdd-cas [--root <PATH>] [--format text|json] put \
  [--class <opaque|stream>] [--input <PATH>] [--max-bytes <N>]
```

- `--class opaque` (default): stores bytes verbatim without scrubbing; JSON output omits `scrubber_version`.
- `--class stream`: runs `StreamScrubber` before hashing and storing; JSON output includes `"scrubber_version": "1"`.
- `--max-bytes`: bounded read limit (default and hard cap: `268435456` bytes / 256 MiB).
- JSON output fields: `digest`, `outcome` (`"stored"` or `"deduplicated"`), optional `compressed_len`, optional `scrubber_version`.

#### `cat`

Write the decompressed bytes of a stored blob directly to stdout.

```bash
acdd-cas [--root <PATH>] cat <DIGEST>
```

#### `materialize`

Materialize a stored blob to `--dst` outside or inside the target workspace.

```bash
acdd-cas [--root <PATH>] [--format text|json] materialize <DIGEST> \
  --dst <PATH> [--mode <isolated|readonly-hardlink>]
```

- `--mode isolated` (default): publishes verified `0600` plaintext bytes via CoW reflink or copy (from `acdd-core`).
- `--mode readonly-hardlink`: hardlinks the immutable `0400` compressed `.zst` blob directly (destination contains compressed Zstd bytes, not plaintext).
- Rejects symlink destinations.
- JSON output fields: `digest`, `destination`, `method`.

#### `seal-stream`

Scrub input with `StreamScrubber` across chunk boundaries, split into content-addressed chunks, and optionally tee to a confined relative live log.

```bash
acdd-cas [--root <PATH>] [--format text|json] seal-stream \
  [--mode <raw|compact>] [--input <PATH>] [--live-log <REL_PATH>] \
  [--tail-chunks <N>] [--max-bytes <N>]
```

- JSON output fields: `mode` (`"raw"` or `"compact"`), `scrubber_version` (`ScrubberVersion`, e.g. `"1"`), `chunks`, `total_bytes`, optional `tail_utf8`.

#### `tail-live`

Read available scrubbed bytes from a confined relative live-log file under `--root`.

```bash
acdd-cas [--root <PATH>] [--format text|json] tail-live <RELATIVE_PATH> \
  [--max-bytes <N>]
```

- `--max-bytes`: defaults to `262144` (256 KiB) and is capped at `268435456` (256 MiB).
- Each CLI invocation opens the live log at byte offset `0`; the reported `offset` reflects bytes read in that invocation and cannot resume a later CLI read (use library `acdd_cas::LiveLogTailer` for stateful incremental tailing).
- Text mode writes raw bytes to stdout; JSON mode emits `{ path, offset, bytes_read, content_utf8 }`.
- Rejects symlink live-log targets.

### Receipt commands

#### `receipt store`

Validate and store a `GateReceiptV1` JSON manifest from `--input` or stdin.

```bash
acdd-cas [--root <PATH>] [--format text|json] receipt store [--input <PATH>]
```

- JSON output fields: `digest`, `schema_version` (`"acdd.gate_receipt.v1"`).

#### `receipt load`

Load and print a stored `GateReceiptV1` manifest.

```bash
acdd-cas [--root <PATH>] [--format text|json] receipt load <DIGEST>
```

#### `receipt tail`

Materialize and write the tail chunks of a receipt stream track to stdout.

```bash
acdd-cas [--root <PATH>] receipt tail <DIGEST> \
  [--track <verify|raw|compact>] [--max-chunks <N>]
```

- `--track`: defaults to `verify`.
- `--max-chunks`: defaults to `4`.

### Lease directory commands

#### `lease-dir acquire` and `lease-dir reap`

```bash
acdd-cas [--root <PATH>] [--format text|json] lease-dir acquire \
  [--ttl-ms <N>] [--ref <DIGEST> ...]
acdd-cas [--root <PATH>] [--format text|json] lease-dir reap
```

- `acquire` creates a `0700` lease directory under `leases/<id>/` with TTL metadata (default `--ttl-ms 60000`) and optional referenced blob digests (`--ref`).
  - JSON output fields: `lease_id`, `path`, `work_dir`, `ttl_ms`, `created_at_ms`.
- `reap` removes expired lease directories whose advisory lock is not held by a live process.
  - JSON output fields: `inspected`, `reclaimed`, `active_lock_skipped`, `unexpired_skipped`.

> **CLI vs. library lease lifecycle**: CLI `acdd-cas lease-dir` is **TTL-only** (`acquire` and `reap`) because OS advisory `flock`s are process-bound and release when a short-lived CLI process exits. Long-lived `flock` ownership, heartbeat renewal, and dynamic reference updates live strictly on the in-process Rust library API `acdd_cas::LeaseDir` (`acquire`, `renew_heartbeat`, `set_referenced_digests`).

### Pin, GC, and shred commands

#### `pin add`, `pin unpin`, and `pin list`

```bash
acdd-cas [--root <PATH>] [--format text|json] pin add <DIGEST> \
  [--kind <blob|receipt-manifest>] [--label <TEXT>]
acdd-cas [--root <PATH>] [--format text|json] pin unpin <DIGEST>
acdd-cas [--root <PATH>] [--format text|json] pin list
```

- `receipt-manifest` pins transitively protect all digests referenced by that `GateReceiptV1`.

#### `gc`

Run pin-, lease-, receipt-, and grace-TTL-aware garbage collection.

```bash
acdd-cas [--root <PATH>] [--format text|json] gc \
  [--max-size <BYTES>] [--grace-ttl-ms <MS>] [--protect <DIGEST> ...]
```

- `--max-size`: target maximum store size in bytes (default `u64::MAX`).
- `--grace-ttl-ms`: grace period protecting recently touched blobs (default `60000`).
- `--protect`: additional digest to protect for this sweep (repeatable).
- JSON output fields: `scanned`, `bytes_before`, `bytes_after`, `evicted`, `protected_pinned`, `protected_leased`, `protected_extra`, `protected_grace`.

#### `shred`

Remove a specific blob immediately.

```bash
acdd-cas [--root <PATH>] [--format text|json] shred <DIGEST> [--force]
```

- Without `--force`, shredding a pinned blob fails with exit code `3` (`CAS_BLOB_PINNED`).
- With `--force`, the blob is removed even if pinned.
- JSON output fields: `digest`, `changed`.

## `GateReceiptV1` schema

Constant: `GATE_RECEIPT_V1_SCHEMA = "acdd.gate_receipt.v1"`.
Serialized manifests are bounded to **1 MiB** (`1048576` bytes) before JSON parsing. Both `GateReceiptV1` and `TranscriptStreams` enforce `#[serde(deny_unknown_fields)]`, so unrecognized keys are rejected.

| Field | Required | Default | Description |
| --- | --- | --- | --- |
| `schema_version` | Yes | — | Must equal `"acdd.gate_receipt.v1"`. |
| `scrubber_version` | Yes | — | `ScrubberVersion` string (e.g. `"1"`). |
| `task_diff` | No | `None` (omitted) | Optional `cas://b3:<hex>` digest for the task diff blob. |
| `verify_output` | No | `[]` | Ordered chunk digests for verification command output. |
| `session_transcript_chunks` | No | `{ raw: [], compact: [] }` | `TranscriptStreams` separating `raw` and `compact` chunk digests. |
| `sandbox_egress_audit` | No | `[]` | Chunk digests for sandbox egress audit logs. |
| `config_epoch` | No | `None` (omitted) | Optional configuration epoch identifier. |
| `created_at_utc` | No | `None` (omitted) | Optional UTC timestamp string. |

```json
{
  "schema_version": "acdd.gate_receipt.v1",
  "scrubber_version": "1",
  "task_diff": "cas://b3:<64-hex>",
  "verify_output": ["cas://b3:<64-hex>"],
  "session_transcript_chunks": {
    "raw": ["cas://b3:<64-hex>"],
    "compact": ["cas://b3:<64-hex>"]
  },
  "sandbox_egress_audit": [],
  "config_epoch": null,
  "created_at_utc": null
}
```

## Exit codes and error envelopes

In `--format json` mode, errors are written to stderr as a single JSON line:

```json
{
  "error_code": "CAS_INVALID_DIGEST",
  "exit_code": 2,
  "message": "...",
  "hint": "..."
}
```

In `--format text` mode, errors are written to stderr as `error[<error_code>]: <message>`.

| Exit code | Diagnostic codes | Meaning |
| --- | --- | --- |
| `0` | — | Command succeeded. |
| `2` | `CAS_CLI_USAGE`, `CAS_INVALID_DIGEST`, `CAS_INVALID_INPUT`, `CAS_SIZE_LIMIT_EXCEEDED`, `CAS_DEPTH_LIMIT_EXCEEDED` | Invalid CLI usage, malformed digest/input, or size/depth limit exceeded. |
| `3` | `CAS_SYMLINK_REJECTED`, `CAS_BLOB_PINNED` | Confinement violation (symlink rejected) or pinned blob refused without `--force`. |
| `4` | `CAS_NOT_FOUND`, `CAS_IO_ERROR` | Missing path/blob or filesystem I/O failure. |

## Core invariants

- **Pre-hash secret scrubbing**: `put --class stream` and `seal-stream` scrub secrets across chunk boundaries before BLAKE3 hashing and Zstd compression.
- **Confined, symlink-safe layout**: All vault paths stay confined beneath `--root` with `0700` directories; symlinks are rejected on root, inputs, live logs, and materialize destinations.
- **Zero `unsafe` in `acdd-cas`**: Both `lib.rs` and `main.rs` enforce `#![forbid(unsafe_code)]`; OS CoW reflinks and confined fs/lock primitives come from `acdd-core`.
- **Zero `/tmp` leakage**: Concurrent `put`, `gc`, `pin`, and `lease-dir` operations leave no unmanaged scratch files behind.
