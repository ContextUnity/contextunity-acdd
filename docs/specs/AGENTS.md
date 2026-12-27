---
title: "Specification Authoring & Governance (docs/specs/)"
doc_type: guide
---

# Specification Authoring & Governance (`docs/specs/`)

This guide defines the `SpecDocument` contract format and organ-level governance enforced across `docs/specs/` (cutover baseline `2026-12-27`, `v0.9.5` -> `v0.10.0`) under [ADR 0003](../adr/0003-unified-profile-graph-and-state-machine.md), [ADR 0014](../adr/0014-declarative-spec-schemas-and-items.md), [ADR 0018](../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0021](../adr/0021-operator-ui-separation-dual-plane-metrics-and-organ-specs.md), and [ADR 0022](../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md).

## 1. Frontmatter Contract (`#[serde(deny_unknown_fields)]`)

```yaml
---
id: <PREFIX>-<NNN>-<slug>
title: "Concise architectural outcome title"
spec: contract
status: planned
track: core
binary: acdd-core
release: "v0.10"
supersedes:
  - <legacy-spec-id>
depends_on:
  - <upstream-spec-id>
  - <upstream-spec-id>:<task_ref>
guidance:
  hitl: pro
owners:
  - crates/acdd-core/
invariants:
  - 'INV-SLOT-NAME: Testable, self-contained invariant statement.'
acceptance_criteria:
  - 'AC-1: Precondition -> Action -> Observable, quantified outcome.'
required_skills:
  - acdd
  - contract-planning
repositories: []
linked_to: []
---
```

- Declare only `SpecDocument` keys (`id`, `title`, `doc_type`, `workflow`, `status`, `cancellation_reason`, `spec`, `goal`, `depends_on`, `owners`, `invariants`, `acceptance_criteria`, `guidance`, `required_skills`, `repositories`, `linked_to`, `closure`, `spec_deltas`) plus the organ collection `fields:` declared in `acdd.yaml`:
  - `track`: `core | sec | code | state | cas | gw | ui`
  - `binary`: `acdd-core | acdd | acdd-code | acdd-cas | acdd-gw | acdd-ui`
  - `release`: `"v0.10" | "backlog"`
  - `supersedes`: list of replaced legacy milestone or plan IDs (`[]` when none)
- Release line grouping also appears in [`ROADMAP.md`](../../ROADMAP.md).
- Match `id` prefixes to the owning organ directory (`CORE`/`SEC` in `core/`, `CODE` in `code/`, `STATE` in `state/`, `CAS` in `cas/`, `GW` in `gw/`, `UI` in `ui/`, and `CODE`/`STATE`/`SEC`/`ADAPT`/`PLAN` in `backlog/`).
- Active directories hold `planned` or `active` specifications only. Terminal `handoff` archives completed organ specifications to `docs/specs/<organ>/archive/`, while historical pre-`v0.10` receipts live in `docs/specs/archive/`.
- **Superseded specification preservation**: Never delete superseded planned specifications or plans without preserving them. Move replaced specifications to `docs/specs/archive/superseded/` with `status: cancelled` and `cancellation_reason: "superseded by <new-id>"`, list their IDs in `supersedes:`, and include a `Supersedes` mapping table in the replacement specification.
- **Cross-spec task dependencies (`<spec_id>:<task_ref>`)**: Both `depends_on` in frontmatter and task `depends_on` accept `<spec_id>:<task_ref>` (or `<ws>/<spec_id>:<task_ref>`). Prefer `<spec_id>:<task_ref>` whenever a downstream specification depends on a single upstream seam rather than an entire specification, eliminating false cross-track serialization.

## 2. Task Blocks, Disjoint Waves, and Parallel-Safety Rules

Every task (`### task: <task_ref>`) uses strict `TaskSpecYaml` keys (`task_ref`, `target`, `max_net_loc`, `spec`, `scope`, `extended_scope`, `depends_on`, `tags`, `invariants`, `acceptance_criteria`, `contract_revision`, `status`, `subtasks`, `receipt`), where `max_net_loc` is a positive integer task field declared in `acdd.yaml`:

1. **Exact Cargo manifest literals**: Only tasks whose `scope:` names exact literal manifest paths (`Cargo.toml`, `Cargo.lock`, `crates/<name>/Cargo.toml`) may edit Cargo manifests. Never place broad crate directories (`crates/<x>/`) or `.acdd/lint/` / `.acdd/workflows/` directories in task `scope:`; they collide with `protected_paths` wildcards (`crates/*/Cargo.toml`, `.acdd/lint/**`, `.acdd/workflows/**`) and fail `acdd validate` with `OUT_OF_SCOPE_CHANGES`.
2. **`Cargo.lock` regeneration**: Never hand-merge `Cargo.lock` on rebase conflicts; regenerate it cleanly and verify `cargo metadata --locked` during `reconcile`.
3. **Separate monolith splits from feature edits**: Decompose oversized files (`> 1000` prod LOC) in a dedicated seam task before or after concurrent functional edits to that file, preserving public paths via `pub use` re-exports—never in parallel.
4. **Registration files (`mod.rs`, CLI enums, test harness roots)**: A seam task creates registration files by relocating existing code; parallel fan-out tasks insert entries into distinct anchored regions separated by unchanged context and list the registration file as an exact literal path in `scope:`.
5. **Single schema-bump owner**: At most one task per specification owns a persistent schema version bump (for example, SQLite `SCHEMA_VERSION` / `user_version`).
6. **Live consumer for every seam type**: Because `unused_public_api` detection is active in `.acdd/lint/settings.yaml`, every seam task introducing new public types or ports either pairs them with at least one live workspace consumer or performs a pure relocation of existing used code.
7. **No broad directories in fan-out scopes**: Broad directory roots (`tests/`, `src/`, `docs/`, `scripts/`, `crates/<x>/`) are forbidden in concurrent fan-out task scopes; reserve them for single-owner seam or terminal gate tasks, and ensure tasks in the same `depends_on` wave declare 100% disjoint `scope:` paths (`scopes_overlap == false`).
8. **Quantified baseline, decision table, and `max_net_loc`**: Every specification includes a `Quantified Baseline and Target` section, a `Governing Decisions` table, and an explicit integer `max_net_loc` (`<= ~400–500` prod LOC, counting inline tests) on every task.
9. **Co-evolved documentation and zero shadow derivation**: Admit affected `docs/` and `website/` files directly in the task's initial `scope:`. Never add secondary AST walkers, text scans, or SQL re-derivation passes to stay inside a narrow `scope:`; extend the single upstream owner or escalate to `rearchitect`, and split any touched `> 1000` prod LOC file or `> 20` cognitive-complexity callable along cohesive domain seams (`INV-SPLIT-ALONG-DOMAIN-SEAMS`).

## 3. Mandatory Verification Gate for `CODE-*` Specifications

Every specification in `docs/specs/code/` MUST enforce four empirical verification gates before `handoff`:

1. **Cryptographic Merkle parity**: `cargo test --test commitment_integrity` proving bit-identical 17-domain `acdd-owner-sha256-v2` `output_root` digests across cold builds, incremental deltas, and `.composed.sqlite` worktree overlays.
2. **Compile-time feature parity**: Clean compilation and test execution under both default features and `--features all-languages` (plus `--no-default-features --features lang-rust` where applicable).
3. **Pinned Multi-Repo Live-Corpus Verification**: `./scripts/verify-live-corpus.sh` across all seven pinned control repositories (`contextunity`, `grid-view-spec`, `contextunity-ext-commerce`, `contextunity-erp`, `traverse-pim`, `mempalace`, `omarchy`) plus `contextunity-acdd` self-check (`0` errors, `0` warnings, `0` partial rules), ratcheting `scripts/live-corpus/manifest.json` bounds down as false positives and unresolved gaps close while preserving every `retained_defects` canary.
4. **Scale & Delta Fan-Out Bounds**: `--release` benchmarks verifying bounded delta `affected_owners` fan-out (`< 10%` on localized edits) and bounded-RAM completion on kernel-scale corpora (`~/Projects/linux`, `75,287` files) without OOM, `-EIO`, or leaked `/tmp/{contextunity-test-*,acdd-*}` entries (`BEFORE == AFTER`).
