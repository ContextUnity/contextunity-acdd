---
doc_type: reference
title: Related Systems & Acknowledgements
---

# Related Systems & Acknowledgements

This page tracks related agentic development systems, specifications, and architectural linters that overlap with ContextUnity ACDD, directly inspired shipped capabilities, or offer useful patterns for future design.

## Software Factory & Multi-Agent Orchestration

### Open Factory Spec (Warp)

- **Repository:** [warpdotdev/open-factory-spec](https://github.com/warpdotdev/open-factory-spec)
- **Focus:** Declarative, repository-native specification (JSON Schema 2020-12 + YAML + Markdown frontmatter) for defining AI Software Factories (`factory.yaml`, `workers/<name>/worker.md`, `stages/`, `automations/`, `webhooks/`, `runners/`, `scorers/`, and `benchmarks/`).
- **Overlap with ACDD:** Both define versioned workflow graphs, role-scoped worker configurations, human gates, and event/cron automation triggers inside the repository.
- **Ideas to watch:**
  - Independent `scorers/<slug>/scorer.md` LLM-as-a-judge rubrics with separate model inheritance (`scorerDefaults` isolated from `workerDefaults`).
  - Reproducible `benchmarks/<suite-slug>/` suites pinning `startingRepoRefs` to exact 40-character Git SHAs for A/B comparison across models and harnesses.
  - Strict core schemas paired with `x-*` extension namespaces, path-derived worker identities, and webhook security invariants (disallowing credential headers in `deliveryIdHeader`).
- **How ACDD differs:** ACDD enforces deterministic gate state machines with typed `fail:` routing, AST/SQLite code-map queries, static architectural lints, and immutable Git `TreeOid` candidate verification rather than relying on natural-language stage transition evaluation by an LLM foreman.

### Beads & Gas Town

- **Repositories:** [gastownhall/beads](https://github.com/gastownhall/beads), [gastownhall/gastown](https://github.com/gastownhall/gastown)
- **Focus:** Git-backed structured memory and issue-graph tracking for AI agents (`beads`), paired with a multi-agent workspace orchestrator (`gastown`) for coordinating parallel worker sessions.
- **Overlap with ACDD:** Persistent, structured task state across agent restarts and parallel multi-agent execution in isolated Git workspaces.
- **How ACDD differs:** ACDD stores run state, claims, leases, and blackboard threads in a single local SQLite state machine coupled with scope enforcement, review contours, and code-map verification gates.

## Spec-Driven Development (SDD)

### OpenSpec

- **Repository:** [Fission-AI/OpenSpec](https://github.com/Fission-AI/OpenSpec)
- **Focus:** Lightweight, brownfield-first Spec-Driven Development using repository-local Markdown artifacts (`proposal.md`, `spec.md`, `design.md`, `tasks.md`), incremental delta specs, and a fluid `/opsx:*` lifecycle (`explore`, `propose`, `apply`, `verify`, `archive`) across 30+ AI coding tools.
- **Overlap with ACDD:** Treats specifications as versioned repository artifacts, targets existing codebases, and archives completed specs once delivered.
- **How ACDD differs:** ACDD binds specs directly to a deterministic state machine, per-task write scopes, AST-backed slice generation, and automated lint/test/review proof gates.

### GitHub Spec Kit

- **Repository:** [github/spec-kit](https://github.com/github/spec-kit)
- **Focus:** Structured SDD toolkit (`specify-cli`) guiding AI assistants through explicit phases: `constitution` -> `specify` -> `clarify` -> `plan` -> `checklist` -> `tasks` -> `implement`.
- **Overlap with ACDD:** Separates architectural principles, requirements, planning, and atomic task execution before code generation.
- **How ACDD differs:** ACDD enforces phase boundaries and independent review in Rust at the CLI/MCP boundary rather than relying on prompt-level slash commands alone.

## Architectural Linting & Rule Verification

### deslop-please

- **Repository:** [deterministic-machines/deslop-please](https://github.com/deterministic-machines/deslop-please)
- **Focus:** Rust-first architectural linter built on `rust-analyzer` applying *A Philosophy of Software Design* principles (deep modules, narrow interfaces) to detect `module-cycle`, `tangle`, `field-leak`, and `shallow-module` smells with allow-list baselines.
- **Adopted in ACDD:** Directly inspired ACDD's design-depth lints (`tangle`, `shallow-module`, `field-leak`, `wide-directory`) and operator-regenerated allow-file baselines over the Tree-sitter code map.

### agentests

- **Repository:** [feuersteiner/agentests](https://github.com/feuersteiner/agentests)
- **Focus:** Turns plain-language engineering and product rules into narrow, testable checks proven against local evaluation fixtures and enforced at pre-commit time.
- **Adopted in ACDD:** Directly inspired `acdd lint eval`, ensuring every lint rule proves itself on fail/pass/skip fixtures before gating repository workflows.

## Code Graph & Architecture Intelligence

### CodeExplorer

- **Repository:** [vmikhailov/code-explorer](https://github.com/vmikhailov/code-explorer)
- **Focus:** Zero-daemon Rust binary and VS Code extension indexing polyglot repositories into a local SQLite 5-layer architectural ontology (files, projects, AST/DI call graphs, HTTP/gRPC/GraphQL endpoints, message brokers, SQL/ORM table lineage, and cloud/CI-CD topology), queried via an embedded OpenCypher-to-SQL compiler, hybrid trigram+vector search, one-shot `ce context` packs, and SHA-256-ratcheted Semantic Invariant Gates.
- **Overlap & ideas to watch:**
  - Compact one-shot task context packs (`< 10 KiB`) combining focal anchors, canonical data owners, side effects, import-cycle safety, and active guardrails (tracked in [CODE-013](../specs/backlog/CODE-013-one-shot-context-pack-and-semantic-graph-discovery.md)).
  - L4–L5 cross-service and data-lineage semantics (canonical SQL/ORM table ownership, queue flows, and demand-driven backward provenance for assembled URLs/topics).
  - Read-only declarative graph-pattern queries (OpenCypher subset) and optional local hybrid semantic retrieval for zero-spoiler discovery.
- **How ACDD differs:** ACDD combines its Tree-sitter code map with first-class Markdown/ADR/`INV-*` documentation linking, `ast-grep` body pattern search, 110+ built-in design-depth/anti-slop lint rules, and a full delivery state machine (YAML workflows, budgeted contracts, isolated Git worktrees, independent review, and atomic verified commits).

## Operator UI & Runtime Perimeter UX

### Ovis

- **Repository:** [ovis-sh/ovis](https://github.com/ovis-sh/ovis)
- **Focus:** Lightweight mobile-friendly remote control UI for coding-agent sessions (Bun/React/xterm) emphasizing low-noise operator ergonomics over raw terminal streaming.
- **Ideas to watch (clean-room MIT patterns for `acdd-ui`):**
  - Folded single-line turn streams and bounded live tail previews (`16–32 KiB`) instead of raw log dumps on mobile screens.
  - Tap-to-answer decision cards backed by atomic revision checks (`claim_revision`) to reject stale approvals.
  - Dual-mode steering separating queued follow-ups (with pre-delivery `Discard`/edit) from immediate cancel/park signals.
  - Cloudless QR pairing, one-click device revocation, and post-restart interrupted-run resume cards.
- **How ACDD differs:** ACDD implements these operator ergonomics from scratch in its zero-framework Rust + HTML5 Canvas/SVG `acdd-ui` client (`UI-001`, `UI-002`) over L4 `Noise_IK` / `gw.sock` and read-only snapshots, with zero code reuse.

### Wiretap

- **Repository:** [aixisstudio/Wiretap](https://github.com/aixisstudio/Wiretap)
- **Focus:** AGPL-3.0 desktop runtime security and perimeter observability tool (Electron/React/D3/Python) visualizing process/network trust boundaries and causal incident trails.
- **Ideas to watch (clean-room UX patterns only — `INV-UI-CLEANROOM-MIT`):**
  - Concentric perimeter trust radar (`Local Workspace -> Trusted Mesh Ring -> Untrusted External World`) highlighting `TaintClass::UntrustedExternal` flows.
  - Presence-aware guardrails correlating OS input idle time with sensitive unattended agent actions (`UNATTENDED_ACTION` freeze/deny or mobile push approval).
  - Causal kill-chain lineage linking external triggers, worker identity, scope/egress events, symbol diffs, and sealed `GateReceipt` records, backed by a BLAKE3 hash-chained audit log.
  - Strictly unprivileged UI with Polkit peer attestation and a synthetic `--demo` event generator for deterministic UI testing.
- **How ACDD differs:** `Wiretap` is AGPL-3.0 on an Electron/Python stack; ACDD enforces strict clean-room MIT boundaries (`INV-UI-CLEANROOM-MIT`, zero copied code, styles, or assets) and integrates these UX concepts natively with `acdd-gw` (`SEC-001`, `GW-001..003`, `ADAPT-002`) and `acdd-cas`.

## Agent Harness Protocols & Tool Enforcement

### Agent Client Protocol (ACP)

- **Repository:** [agentclientprotocol/agent-client-protocol](https://github.com/agentclientprotocol/agent-client-protocol)
- **Focus:** Open JSON-RPC 2.0 standard (originated by Zed Industries) decoupling coding agents from editors and orchestrators, with client-mediated filesystem, terminal, and permission controls.
- **Overlap & adoption in ACDD:** Provides a standard protocol layer for driving external coding harnesses (Claude Code, Codex, Gemini CLI, OpenCode) under ACDD's `scope:` and `protected_paths` guardrails.

### claude-code-lsp-enforcement-kit

- **Repository:** [nesaminua/claude-code-lsp-enforcement-kit](https://github.com/nesaminua/claude-code-lsp-enforcement-kit)
- **Focus:** Physical `PreToolUse` / `PostToolUse` hook enforcement for Claude Code that intercepts `Grep`, `Glob`, `Bash(grep/rg)`, and full-file `Read` calls on code symbols and blocks with parameterized LSP MCP suggestions (`cclsp`, `Serena`).
- **Overlap & inspiration for ACDD:** Directly inspired ACDD's planned `acdd hook pre-tool` and `acdd init --hooks` (`UX-006`) — enforcing ACDD-first navigation (including `lean-ctx` guards and pre-write `scope:`/`protected_paths` enforcement) directly against the read-only SQLite code map in one Rust binary without Node.js scripts or casing regex heuristics.

## Agent Evaluation, Simulation & Guardrails

### Future AGI

- **Repository:** [future-agi/future-agi](https://github.com/future-agi/future-agi)
- **Focus:** Open-source (Apache-2.0) end-to-end LLMOps platform combining OpenTelemetry-native tracing, evaluation/simulation/optimization tooling, versioned datasets and CI experiments, and an AI Gateway with real-time guardrails (note: some self-improving features are enterprise-gated and self-hosted defaults include telemetry unless disabled).
- **Overlap & ideas to watch:**
  - Closing the `failure trace -> versioned golden dataset -> experiment -> CI` loop so past rejections and `RETRO-*` defects drive regression checks for workflow prompts, skills, and lint rules (see [Golden Evals, Reflective Instruction Optimization & Adversarial Simulation](../specs/backlog/PLAN-003-golden-evals-and-adversarial-simulation.md)).
  - Composite evaluation rubrics pairing hard deterministic checks with structured judge criteria.
  - Telemetry invariants adopted in `AC-007` (content-off by default with exception redaction, `null != 0`, leaf-only token accounting, loaded instruction hashes).
  - Scripted adversarial tool-call sequences to stress-test `acdd hook pre-tool` and workflow guardrails.
- **How ACDD differs:** ACDD stays a local-first, deterministic Rust engineering engine — no Python/React/Docker control plane, voice simulator, LLM provider gateway, phone-home telemetry, or LLM-as-a-judge checks inside `acdd hook pre-tool` (sub-20ms design budget) or `acdd lint`.
