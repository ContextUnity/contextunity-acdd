---
id: CODE-006-one-shot-context-pack-and-subtoken-search
title: "CamelCase/PascalCase subtoken search with 3-gram fuzzy rerank, standalone <= 10 KiB one-shot context pack with allow.yaml legacy traps, and Cyclic Tangle Surgery (MFAS cut edges)"
spec: contract
status: planned
track: code
binary: acdd-code
release: "v0.10"
supersedes: []
depends_on:
  - CODE-001-standalone-acdd-code-extraction-and-linter-unification
guidance:
  hitl: pro
owners:
  - crates/acdd-code/src/store/
  - crates/acdd-code/src/spectrum/analyze/
  - crates/acdd-code/src/spectrum/lint/
  - crates/acdd-code/src/cli/
  - crates/acdd-code/tests/query_context.rs
  - docs/reference/cli.md
  - docs/reference/mcp-tools.md
invariants:
  - 'INV-SUBTOKEN-SEARCH-SCHEMA-COMPATIBLE: Indexing split `camelCase`/`PascalCase` subtokens into `node_search` preserves the existing FTS5 table schema, deterministic tie-breaking, and 17-domain Merkle parity without adding trigram table bloat or external embedding dependencies.'
  - 'INV-CONTEXT-PACK-BOUNDED-ZERO-BLOAT: `code_map_analyze(mode="context")` and `acdd query context "<query>"` stay strictly within `<= 10 KiB` by default, omit raw file dumps, surface baselined `allow.yaml` entries in subgraph files as `legacy_traps`, and add zero new top-level MCP tools.'
acceptance_criteria:
  - 'AC-1: GIVEN `camelCase`/`PascalCase` identifiers in TypeScript, Java, Go, or Rust (e.g. `WorkspaceMigrationRunnerActionHandler`, `invalidateAndRecompute`), WHEN queried with natural-language or partial terms (e.g. `"migration handler"`, `"recompute"`, or 1-char typos), THEN `acdd_search` returns them via FTS5 BM25 + 3-gram fuzzy rerank in deterministic order.'
  - 'AC-2: GIVEN a natural-language or symbol query outside any active workflow run, WHEN an agent invokes `code_map_analyze(mode="context")` or `acdd query context "<query>"`, THEN `acdd-code` returns one `<= 10 KiB` deterministic pack containing RRF anchors, 1-hop callers/callees, import-cycle verdicts, covering tests, linked docs/`INV-*`, active lint rules, `legacy_traps` from `allow.yaml`, and a prioritized `acdd_read` plan.'
  - 'AC-3: GIVEN cyclic module dependencies detected by Tarjan SCC in `spectrum/lint/`, WHEN cycle diagnostics render, THEN greedy Minimum Feedback Arc Set computes minimal `surgical_cut_edges` that break the cycle deterministically.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# CODE-006: `camelCase`/`PascalCase` subtoken search and standalone `<= 10 KiB` one-shot `context` pack (`v0.10`)

`CODE-006` delivers two low-cost, high-ROI discovery upgrades on top of standalone `crates/acdd-code` (`CODE-001`) without blocking `CODE-002..005` or expanding the top-level MCP tool count.

## Tasks in this milestone

### task: camelcase-subtoken-search-and-3gram-rerank

```yaml
task_ref: camelcase-subtoken-search-and-3gram-rerank
target: "Append split camelCase/PascalCase subtokens during node_search ingestion and add lightweight character 3-gram + subtoken overlap fuzzy reranking in RRF search"
max_net_loc: 180
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/store/
  - crates/acdd-code/tests/query_context.rs
invariants:
  - 'INV-SUBTOKEN-SEARCH-SCHEMA-COMPATIBLE'
acceptance_criteria:
  - 'AC-1: Multi-term queries and minor typos over camelCase/PascalCase symbols rank cleanly via FTS5 BM25 + 3-gram rerank with deterministic ordering and zero schema migration.'
status: planned
subtasks:
  - subtask_ref: emit-camelcase-subtokens-in-node-search
    title: "Split camelCase/PascalCase identifiers into lowercase subtokens appended during node_search ingestion"
  - subtask_ref: add-3gram-subtoken-fuzzy-rerank
    title: "Add bounded character 3-gram and subtoken overlap reranking in RRF search with table-driven multi-language tests"
```

### task: one-shot-context-pack-and-legacy-traps

```yaml
task_ref: one-shot-context-pack-and-legacy-traps
target: "Add mode='context' to code_map_analyze and CLI alias 'acdd query context' composing RRF anchors, 1-hop impact, import-cycle safety, covering tests, linked docs/invariants, active lint rules, and allow.yaml legacy_traps within <= 10 KiB"
max_net_loc: 280
contract_revision: 1
depends_on:
  - camelcase-subtoken-search-and-3gram-rerank
tags:
  - default
scope:
  - crates/acdd-code/src/spectrum/analyze/
  - crates/acdd-code/src/cli/
  - crates/acdd-code/tests/query_context.rs
  - docs/reference/cli.md
  - docs/reference/mcp-tools.md
invariants:
  - 'INV-CONTEXT-PACK-BOUNDED-ZERO-BLOAT'
acceptance_criteria:
  - 'AC-2: One-shot context pack works standalone without an active run, enforces <= 10 KiB default cap, surfaces allow.yaml legacy_traps for subgraph files, and adds zero new MCP tools.'
status: planned
subtasks:
  - subtask_ref: implement-analyze-context-pack
    title: "Compose RRF anchors, 1-hop impact, module import-cycle verdicts, covering tests, linked docs/INV-*, and allow.yaml legacy_traps under a 10 KiB byte budget"
  - subtask_ref: wire-cli-alias-tests-and-docs
    title: "Wire code_map_analyze(mode='context') and 'acdd query context', add integration tests, and document in cli.md and mcp-tools.md"
```

### task: cyclic-tangle-surgery-mfas-cut-edges

```yaml
task_ref: cyclic-tangle-surgery-mfas-cut-edges
target: "Compute greedy Minimum Feedback Arc Set (Eades-Lin-Szymanski) surgical_cut_edges over Tarjan SCC module cycles in spectrum/lint/ so cycle diagnostics name the minimal 1–2 edges to break"
max_net_loc: 140
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-code/src/spectrum/lint/
  - crates/acdd-code/tests/query_context.rs
invariants:
  - 'INV-CONTEXT-PACK-BOUNDED-ZERO-BLOAT'
acceptance_criteria:
  - 'AC-3: Cycle diagnostics emit deterministic minimal surgical_cut_edges whose removal breaks the Tarjan SCC.'
status: planned
subtasks:
  - subtask_ref: compute-mfas-surgical-cut-edges
    title: "Add greedy Minimum Feedback Arc Set surgical_cut_edges computation to module-cycle diagnostics with deterministic tie-breaking and unit/integration tests"
```
