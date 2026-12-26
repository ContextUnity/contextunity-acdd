---
title: "Worktree Standalone --db Bypass for OVERLAY_POLICY_DRIFT"
doc_type: plan
purpose: >-
  Superseded exploratory plan folded into PF-012 task `standalone-worktree-db-overlay-bypass`.
depends_on: []
---

# Worktree Standalone `--db` Bypass for `OVERLAY_POLICY_DRIFT`

> **Status: Superseded / Folded into [PF-012](../../milestones/archive/PF-012-scale-safe-ingestion-graph-budgets-and-standalone-worktree-db.md) (`standalone-worktree-db-overlay-bypass`).**

## Problem

Linked Git worktrees use delta overlays anchored to `<primary>/.acdd/code-map.sqlite` (`PF-007`). When a worktree modifies indexing policy inputs—such as adding or editing `.acdd/frameworks/<pack>.yaml` or changing `acdd.yaml`—overlay updates fail closed with:

```text
OVERLAY_POLICY_DRIFT: linked worktree adapter or dependency manifest digest differs from primary index; rebuild primary index before updating overlay
```

That fail-closed guard is correct for **overlay mode**. However, even after an operator explicitly runs a full standalone cold build inside the worktree (`acdd -C <worktree> build`, producing `<worktree>/.acdd/code-map.sqlite`) and passes `--db <worktree>/.acdd/code-map.sqlite` to `acdd -C <worktree> query` or `acdd -C <worktree> lint`, the reader still routes through the linked-worktree overlay drift check against the primary checkout and refuses with `OVERLAY_POLICY_DRIFT`.

As a result, testing a new `.acdd/frameworks/*.yaml` pack or `acdd.yaml` change inside a Git worktree is currently blocked without mutating or rebuilding the primary checkout's index.

## Repro

1. Create a linked worktree: `git worktree add .worktrees/pack-test -b test/pack develop`
2. Add a local framework manifest inside the worktree: `.worktrees/pack-test/.acdd/frameworks/custom.yaml`
3. Build the worktree index: `acdd -C .worktrees/pack-test build` (succeeds, writes `.worktrees/pack-test/.acdd/code-map.sqlite`)
4. Query using that explicit DB: `acdd -C .worktrees/pack-test query overview --db .worktrees/pack-test/.acdd/code-map.sqlite`
5. Actual: fails with `OVERLAY_POLICY_DRIFT` against the primary checkout's index.
6. Expected: when `--db` points to a valid standalone index built for the target worktree (or when the worktree owns a fresh standalone `code-map.sqlite` matching its own `adapter.digest` and `manifest_digest`), read-only queries and lint read that DB directly without consulting the primary overlay anchor.

## Proposed Fix

- In the CLI/host reader opening path (`crates/acdd-index/src/pipeline/delta.rs` and `src/state_bridge/`), honor an explicit `--db <path>` (or a standalone worktree-local `code-map.sqlite` whose `metadata` matches the worktree's `workspace_root`, `adapter.digest`, and `manifest_digest`) as a direct standalone index instead of forcing an overlay check against `<primary>/.acdd/code-map.sqlite`.
- Keep `OVERLAY_POLICY_DRIFT` strictly fail-closed whenever a linked worktree actually relies on a `<primary>/.acdd/overlays/*.sqlite` delta overlay.
