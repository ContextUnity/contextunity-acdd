---
id: plan-capability-spikes-and-kill-criteria
title: 'Post-v0.9.1 Capability Spikes and Kill Criteria'
doc_type: plan
status: cancelled
cancellation_reason: "superseded by PLAN-001"
---

# Post-v0.9.1 Capability Spikes and Kill Criteria

> [!NOTE]
> Superseded in the `v0.10` 6-crate organ cutover by [`PLAN-001-capability-spikes-and-kill-criteria.md`](../../backlog/PLAN-001-capability-spikes-and-kill-criteria.md).

This plan records exploratory capability ideas that are **not yet admitted** as milestones. Each idea must pass a cheap, falsifiable pilot on live repositories before any Rust implementation is scoped. If a pilot triggers its kill criterion, drop the idea or downgrade it to a lightweight manual convention.

## 1. Incident -> Lint Rule / Memory Loop

- **Hypothesis:** Closing a real `INC-NNN` incident (`AC-014`) with `prevention: lint_rule | memory` can systematically turn recurring bug classes into `ast_pattern` rules (proven via `acdd lint eval`) or `docs/memories/` entries.
- **Cheap pilot:** Take 3-5 real defects from `docs/memories/.retro/` and attempt to express each as an `ast_pattern` rule + `fail`/`pass` fixtures on this repository.
- **Proof metric:** At least 2 of 3 real bug classes express cleanly as static rules with zero false positives across the workspace.
- **Kill criterion:** Most real bugs are business-logic or cross-step coordination flaws that cannot be captured by static AST rules; keep `prevention` as a manual checklist field without automated rule synthesis.

## 2. Model and Harness A/B Arena (`Benchmarks` + `Scorers`)

- **Hypothesis:** Replaying pinned-SHA tasks (`startingRepoRefs`) across models and ACP harnesses (`AC-010`) with deterministic `acdd verify` gates + independent LLM rubrics (`Scorers`) produces objective quality/cost rankings.
- **Cheap pilot:** Run 1 real archived task twice on the *same* model and once on a *different* model from the exact same pinned commit SHA using existing `acdd start` worktrees.
- **Proof metric:** Inter-model differences in review cycles, pass rate, and token usage consistently exceed intra-model run-to-run variance.
- **Kill criterion:** Intra-model variance is larger than inter-model signal, or reaching statistical confidence requires an uneconomical number of paid runs.

## 3. Cross-Repo Contract Migrations (`linked_workspaces` + `spawn_run`)

- **Hypothesis:** Combining `acdd-index` `linked_workspaces` impact analysis with `AC-008` `spawn_run` child runs enables deterministic multi-repository API/contract refactoring.
- **Cheap pilot:** Measure how many times over 30 days a real contract change breaks a sibling repository (`contextunity` / extensions / frontend) and requires coordinated multi-repo edits.
- **Proof metric:** Real cross-repo contract breakage occurs at least 1-2 times per month and automated child-run coordination saves > 30 minutes per event.
- **Kill criterion:** > 95% of day-to-day work stays inside a single repository; keep `linked_workspaces` read-only for impact visibility without cross-repo run orchestration.

## 4. Debt-Driven Spec Drafting and Onboarding Map (`acdd draft --from-debt`)

- **Hypothesis:** Existing `acdd-index` signals (PageRank centrality, `LN-004` domain clusters, hotspots/cochange, `INV-*`, open `INC-*`) can generate accurate onboarding maps and parallelizable refactoring spec drafts.
- **Cheap pilot:** Generate a draft refactoring plan from current `code_map_analyze` output on `contextunity-acdd` and compare its proposed task boundaries against human-authored `AR-009` and `LS-007`.
- **Proof metric:** At least 70% of generated task boundaries and `scope:` splits match real domain seams with minimal manual rework.
- **Kill criterion:** More than 80% of generated spec drafts require manual rewriting; keep spec authoring with the architect workflow instead of adding a debt-to-spec generator.

## 5. Thin Container `runner:` / `sandbox:` for `WorkflowDef`

- **Hypothesis:** A minimal CLI wrapper (`docker run --rm` / `podman run --rm`, ~150 LOC, zero Docker SDK) configured declaratively in `WorkflowDef` (`image`, fail-closed `network: none`, `mount: readonly | worktree`, `env_allowlist`) lets `security`, `code`, and external tools (`semgrep`, `trivy`, `ffuf`) run safely without polluting the host.
- **Cheap pilot:** Run one `security` scan (`trivy`/`semgrep`) and one isolated `cargo test` inside a read-only container via a plain shell wrapper in `commands:` on Linux and macOS.
- **Proof metric:** Setup stays under 20 lines of YAML, adds < 3s overhead per command, and works cleanly on both Linux and macOS without daemon/permission friction.
- **Kill criterion:** Host/container UID permissions, macOS bind-mount latency, or rootless Podman differences create ongoing maintenance drag; leave container wrapping to repository-local `commands:` scripts.
