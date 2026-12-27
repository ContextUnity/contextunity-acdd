---
id: plan-golden-evals-and-adversarial-simulation
title: 'Golden Evals, Reflective Instruction Optimization & Adversarial Simulation'
doc_type: plan
status: cancelled
cancellation_reason: "superseded by PLAN-003"
---

# Golden Evals, Reflective Instruction Optimization & Adversarial Simulation

> [!NOTE]
> Superseded in the `v0.10` 6-crate organ cutover by [`PLAN-003-golden-evals-and-adversarial-simulation.md`](../../backlog/PLAN-003-golden-evals-and-adversarial-simulation.md).

Deferred design plan (not yet admitted as a milestone). Captures two reusable patterns inspired by [Future AGI](../../../reference/related-systems.md#future-agi) and [Open Factory Spec](../../../reference/related-systems.md#open-factory-spec-warp), complementing spike #2 in [Post-v0.9.1 Capability Spikes and Kill Criteria](capability-spikes-and-kill-criteria.md).

## 1. Problem

ACDD already records structured failure signals (`RETRO-*` via `.acdd/specs/retrospective.yaml`, `gate_traces`, `blackboard` findings) and will expose OTLP/metrics telemetry in `AC-007`. Today, however, edits to `AGENTS.md`, `SKILL.md`, workflow `guidance:`, reviewer rubrics, and lint rules are validated mainly by hand:

- Past `review` rejections do not turn into replayable regression cases.
- Instruction refinements (`.acdd/workflows/memory_optimize.yaml`) have no pinned baseline proving a prompt/guidance edit actually reduced repeat defects without breaking prior behavior.
- Enforcement hooks (`acdd hook pre-tool`) and workflow transitions are tested with unit cases written alongside implementation rather than an independent adversarial corpus.

## 2. Track A — Golden Evaluation Dataset & Automated Checks

### Goal

Turn real historical failures (`review` rejections, `RETRO-*` `problems` / `tool_usage`, and lint escapes) into a small, versioned, replayable **golden dataset** used to validate changes to instructions, workflow guidance, and rule packs before merging.

### Key concepts

- **Case format (declarative YAML/JSON, pinned to Git SHAs):** Each case captures `id`, `source` (`RETRO-*` / finding / synthetic), pinned `base_sha` (or minimal fixture), `target` (`hook` | `lint` | `blueprint_review` | `impl_review` | `guidance`), `input`, and expected **composite evaluation**:
  - **Deterministic assertions (hard fail):** exit code, `ErrorCode`, lint rule ID, `TreeOid` / scope confinement, allowed/blocked tool verdict.
  - **Rubric criteria (scored, optional for LLM-judge gates):** short binary/bounded checklist (e.g., grounded evidence cited, no strawman alternative, defect actually reproduced).
- **CI / pre-merge experiment loop:** Re-run the deterministic subset offline at zero token cost on every change touching `.acdd/lint/`, `src/cli/hooks/`, or workflow YAML; run the LLM-judge / agent-replay subset on demand when changing `AGENTS.md`, `SKILL.md`, or `guidance:` (extending `.acdd/workflows/memory_optimize.yaml` with before/after score deltas).
- **Reflective instruction optimization (GEPA / ProTeGi-lite, optional follow-up):** Draft minimal diffs to `guidance:` / `SKILL.md` strictly from failed golden traces, admitting a patch only when it improves the golden set without regressing previously passing cases.

### Cheap pilot & kill criterion

- **Pilot:** Curate 10 real cases from recent `docs/memories/.retro/default/` runs (mix of hook/lint checks and blueprint/impl review rejections) and replay one `guidance:` or reviewer-instruction edit against them.
- **Proof metric:** Catches at least 1 real regression that prose review missed, with reproducible deterministic results and judge variance below the measured edit delta.
- **Kill criterion:** If LLM-judge variance swamps edit deltas or dataset maintenance costs more than the defects it prevents, keep only the **deterministic** half (hook/lint/workflow regression fixtures) and drop automated LLM replay.

## 3. Track B — Adversarial Simulation for Hooks & Workflows

### Goal

Stress-test ACDD's deterministic guardrails (`acdd hook pre-tool`, `acdd init --hooks`, `acdd extend-scope`, and `WorkflowDef` transitions) against a declarative corpus of adversarial tool-call and state-transition sequences — **no multi-turn voice/chat personas, no LLM runtime needed**.

### Scenario categories

- **Shell & path evasion:** quoted/escaped redirects, fd manipulation, command substitution, `cd` chaining, symlinks, macOS `/var -> /private/var` aliases, path traversal outside `scope:`, non-UTF-8 paths, ignored files.
- **Malformed & partial payloads:** truncated JSON, missing fields, unknown harness names, empty/whitespace config files, disabled flags (`ACDD_HOOKS=off`), missing/stale/locked SQLite index (verifying fail-open vs fail-closed contract).
- **Workflow & review-gate edge cases:** duplicate claims, stale `contract_revision`, budget override missing `node_id`, non-FF/drifted candidate trees, concurrent `extend-scope` against reserved sibling scopes, self-review attempts.
- **Property-style invariants:** every adversarial input either emits a valid native harness verdict within latency/size bounds or fails safe per contract — zero panics, zero leaked temp dirs, zero unintended writes.

### Cheap pilot & kill criterion

- **Pilot:** Extract existing edge cases from `tests/query_context/` and `tests/acdd/` hook/workflow tests into one table-driven adversarial corpus (no new test binary) and add 15–20 fuzz-inspired shell/path/JSON sequences.
- **Proof metric:** Uncovers at least 2 real bypasses or contract mismatches across supported harnesses.
- **Kill criterion:** If existing unit matrices already catch every realistic sequence with zero new findings, keep the corpus as documentation/rows inside the existing test binaries rather than adding a separate simulation runner.

## 4. Non-Goals & Constraints

- No Python/React/Docker control plane, provider gateway, voice simulation, or runtime PII/toxicity scanners.
- No LLM-as-a-judge calls inside hot paths (`acdd hook pre-tool`, `acdd lint`, `acdd verify` default checks).
- Reuse existing owners (`tests/AGENTS.md` canonical test binaries, `.acdd/specs/retrospective.yaml`, `AC-007` telemetry, `memory_optimize.yaml`); admit as a milestone only after passing the cheap pilots above.
