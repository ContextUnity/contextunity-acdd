# `acdd-core` — Crate Router

Read [root instructions](../../AGENTS.md), [source router](../../src/AGENTS.md), [ADR 0001](../../docs/adr/0001-crate-dag-and-layer-boundaries.md), [ADR 0023](../../docs/adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md), and [modularity](../../docs/architecture/modularity.md) before editing this crate.

## Local Rules & Ownership

- Reinforce the crate's **Constitution (`core_pure`) & Border (`core_host`)** metaphor ([ADR 0023](../../docs/adr/0023-two-plane-domain-extensions-first-class-audit-and-reconcile-loop.md)): keep immutable workspace laws, contracts, policies, IDs, errors, and spec schemas strictly IO-free in `core_pure`, and confine OS/FS/Git/process boundary primitives to `core_host`.
- Enforce `INV-CORE-LEAF`: keep `crates/acdd-core` a strict leaf crate. Add zero workspace or heavy runtime dependencies (`acdd-code`, `acdd-state`, `rusqlite`, `tree-sitter`, `chrono`, `rayon`, `zstd`, `hashbrown`, `clap`, `rmcp`, `tokio`).
- Route shared workspace primitives through their single owners here:
  - `config/` (including `limits.rs`, `specs.rs`, `env.rs` `AcddEnv`), `path_policy` (`CompiledGlobSet`), `ports/{domain,composite}`, `contracts/{ids,model,schema,swarm}`, `response`, `fs/` (`walk`, `ConfinedDir`, `WriteDurability`, `durable_rename`), `markdown`, `platform/{lock,sys,telemetry,failpoint}` (`Clock`), and `format`.
  - Keep `WriteDurability::Durable` as the default for authoritative writes; reserve `WriteDurability::AtomicRename` strictly for advisory sidecars (while preserving the parent `O_NOFOLLOW` probe), and use `durable_rename` when an authoritative rename owns its destination directory durability fence.
  - `contracts/guard/`: pure IO-free guard PDP and diff-scan contracts (zero `std::fs`, `std::process`, `std::net`, `std::env`, or `core_host` imports; keeps `crates/acdd-core/src/` at `15/15`):
    - `mod.rs`: curated re-exports only.
    - `verdict.rs`: `TaintClass`, `GuardVerdict`, `GuardRuleKind`, `GuardRule`, `GuardPolicy`, `GuardRequest`, `GuardDecision`, rule matching (`rule_matches`), built-in default floor policy (`default_floor_rules`), and deterministic `evaluate_guard` (floor-over-allow dominance).
    - `effect.rs`: `guard_enum!` macro, `GuardEffect`, and validated `GuardRuleId`.
    - `unicode.rs`: `HiddenUnicodeKind` (`BidiControl`, `ZeroWidth`, `TagCharacter`, `InvalidUtf8InTextClaim`) and `scan_hidden_unicode` (mid-file `U+FEFF` rejected while permitting leading BOM).
    - `diff.rs`: `GuardDiffChangeKind`, `GuardDiffFindingKind`, `GuardDiffEntry`, `GuardDiffInput`, `GuardDiffFinding`, `GuardDiffReport` (`schema_version: 1`), and `scan_guard_diff` (protected control-plane paths via `path_policy`, hidden HTML comments, hook-bypass directives, obfuscated blobs in `skills/**`, byte-budget fail-closed checks).
  - `spec/`: canonical frontmatter extraction (`frontmatter`), `SpecDocument` parsing/rendering (`spec/document`), drafting (`draft`), confined workspace/archive discovery (`discovery`), static dependency validation (`deps`, `validate`), static roadmap DAG (`roadmap/`), and narrowed runtime overlay role ports (`overlay`: `SpecNumberSource`, `DepRuntimeLookup`, `RoadmapRuntimeReader`, and composite `SpecRuntimeOverlay`). `acdd-code` enters `spec/` exclusively through `src/spec/frontmatter.rs` (`ARCH-INDEX-SPEC-ENTRY`).
  - `errors`: sole `AcddError` + `ErrorCode` (zero `anyhow` in `acdd-core`).
  - `file_roles`: sole file-role classifier (test, bench, archive, generated, documentation).
  - `subsystems`: `SubsystemId`, `SubsystemPreset`.
  - `git`: sole permitted `Command::new("git")` owner (`GitWorktree` facade and typed `GitError`).
- Keep thin generic wrappers (`impl AsRef<Path>`, `impl Serialize`) that delegate immediately to non-generic inner functions.
- Derive `schemars::JsonSchema` on wire DTOs.
- Preserve public signatures (`INV-SURFACE-COMPATIBILITY`).
- Escalate via `acdd_blackboard` (`topic: decisions` / `--action escalate`) before you add new subsystems, expand public `acdd-core` surfaces, or exceed `~80-100` net production LOC for a defect fix.

## Verification

```bash
cargo clippy -p acdd-core --all-targets --all-features -- -D warnings
cargo test -p acdd-core --lib
cargo test --test commitment_integrity
```
