---
id: CORE-010-windows-and-case-insensitive-fs-parity
title: "Windows native process/FS/lock parity (JobObject, MoveFileExW, reparse-point confinement) and APFS/NTFS case-insensitive path collision detection"
spec: contract
status: planned
track: core
binary: acdd-core
release: "backlog"
supersedes: []
depends_on:
  - STATE-005-fold-acdd-state-into-root-control-plane
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/fs/
  - crates/acdd-core/src/platform/
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd/src/state/runner/process.rs
  - crates/acdd-code/src/store/cache.rs
  - crates/acdd-code/src/store/reader/open.rs
  - crates/acdd-code/src/store/writer/payload_store.rs
  - docs/architecture/cross-platform.md
invariants:
  - 'INV-XPLAT-WINDOWS-AND-CASE-PARITY: Windows hosts execute `acdd verify`, `acdd run`, atomic file replacement, confined symlink/reparse-point rejection, and `acdd-code` reader locking without hard `#[cfg(not(unix))]` failures, while APFS and NTFS case-insensitive filesystems detect case-colliding paths deterministically.'
acceptance_criteria:
  - 'AC-1: GIVEN Windows CI (`windows-latest`), WHEN `acdd verify`, `acdd run`, `ConfinedDir::atomic_write`, and `acdd-code` read/lock suites execute, THEN Windows JobObject teardown, `FILE_FLAG_BACKUP_SEMANTICS` + `MoveFileExW` atomic replacement, reparse-point open guards, and cross-platform `FileIdentity` pass with zero `requires a Unix host` errors.'
  - 'AC-2: GIVEN case-colliding paths on APFS or NTFS (`Foo.rs` vs `foo.rs`), WHEN `WorkspacePathPolicy`, `path_dictionary`, and `ReadDedupCache` evaluate scope and lookup identity, THEN case collisions surface deterministic diagnostics instead of silent misrouting.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---

# CORE-010: Windows Native Parity & Case-Insensitive Filesystem Guardrails (`v0.11+` Backlog)

`CORE-010` tracks full Windows native support and APFS/NTFS case-insensitivity hardening deferred beyond `v0.10.0` (while Linux + macOS native fixes, including `exceeds_memory_budget()` RSS, native macOS `sysctl` process start time, and APFS `clonefile` CoW verification, ship in `v0.10.0` under `STATE-001` and `CODE-002`).

## Tasks in this milestone

### task: windows-jobobject-fs-confinement-and-case-parity

```yaml
task_ref: windows-jobobject-fs-confinement-and-case-parity
target: "Implement Windows JobObject process-group isolation in crates/acdd/src/state/runner/process.rs, FILE_FLAG_BACKUP_SEMANTICS + MoveFileExW atomic replacement in crates/acdd-core/src/fs/atomic.rs, reparse-point confinement in crates/acdd-core/src/fs/confined_io.rs, cross-platform FileIdentity/locks in crates/acdd-code/src/store/{cache.rs,reader/open.rs}, replace global SPOOL_READ_LOCK mutex in crates/acdd-code/src/store/writer/payload_store.rs with Windows FileExt::seek_read, and add APFS/NTFS case-collision detection in crates/acdd-core/src/path_policy.rs"
max_net_loc: 460
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/fs/
  - crates/acdd-core/src/platform/
  - crates/acdd-core/src/path_policy.rs
  - crates/acdd/src/state/runner/process.rs
  - crates/acdd-code/src/store/cache.rs
  - crates/acdd-code/src/store/reader/open.rs
  - crates/acdd-code/src/store/writer/payload_store.rs
  - docs/architecture/cross-platform.md
invariants:
  - 'INV-XPLAT-WINDOWS-AND-CASE-PARITY: Zero hard `#[cfg(not(unix))]` error walls remain in `runner/process.rs`, `store/cache.rs`, or `store/reader/open.rs`, and Windows atomic/confined I/O honors reparse-point and replacement semantics.'
acceptance_criteria:
  - 'AC-1, AC-2: Windows CI and case-collision unit/integration suites pass with updated `docs/architecture/cross-platform.md`.'
status: planned
subtasks:
  - subtask_ref: windows-jobobject-atomic-and-reparse-confinement
    title: "Implement Windows JobObject runner teardown, MoveFileExW + FILE_FLAG_BACKUP_SEMANTICS atomic writes, reparse-point open guards, and cross-platform FileIdentity"
  - subtask_ref: apfs-ntfs-case-collision-guardrails
    title: "Add deterministic APFS/NTFS case-collision detection across path_policy.rs and update docs/architecture/cross-platform.md"
```
