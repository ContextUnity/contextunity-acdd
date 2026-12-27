# ContextUnity ACDD

[![Documentation](https://img.shields.io/badge/docs-acdd.contextunity.com-00d2ff.svg)](https://acdd.contextunity.com)
[![Rust](https://img.shields.io/badge/rust-2021%20edition-blue.svg)](https://www.rust-lang.org)
[![MCP + CLI](https://img.shields.io/badge/surface-MCP%20%2B%20CLI-10b981.svg)](https://modelcontextprotocol.io)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**Augmented Context & Dispatch Discipline (ACDD)** is a local-first, zero-daemon **meta-harness** for AI coding agents and CI, packaged as one pure-Rust binary.

`acdd` is both a **stdio [MCP](https://modelcontextprotocol.io) server** (17 tools + plugin SPI) and a **flat CLI**. It gives any agent a Tree-sitter code & docs graph, a design linter, and a gate state machine that requires proof before work lands.

**[Website & Docs](https://acdd.contextunity.com)** · **[5-Minute Quickstart](https://acdd.contextunity.com/docs/getting-started/quickstart/)** · **[Install Guide](INSTALL.md)** · **[Architecture](docs/architecture/README.md)** · **[Roadmap](ROADMAP.md)**

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://acdd.contextunity.com/assets/acdd-architecture-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://acdd.contextunity.com/assets/acdd-architecture-light.svg">
    <img alt="ContextUnity ACDD — Meta-Harness Architecture &amp; Verified Gate Pipeline" src="https://acdd.contextunity.com/assets/acdd-architecture-dark.svg" width="100%">
  </picture>
</p>

---

## Why ACDD?

Unguided agents burn tokens in `grep` loops, erode module boundaries, and declare work "done" without proof. ACDD sits above your harness and fixes that without a daemon, a cloud service, or lock-in:

- **Any agent, any harness** — Claude Code, Codex, Antigravity, Cursor, or plain CI. MCP and CLI expose the same engine, and 5 companion skills teach agents how to use it.
- **Any codebase** — 21 Tree-sitter languages and declarative framework packs (FastAPI, Django, SQLAlchemy, NestJS, Vue/Nuxt, HTMX, axum, clap, sqlx, …); add your own in `.acdd/frameworks/`.
- **Any process** — workflows are YAML: feature delivery (`code`), quick fixes (`hotfix`), read-only security or PR audits (`audit` + `security-sast`, `pr-code-review`), docs-only work, or your own. Gates run `mode: linear` or `parallel`, and `swarm:` shards any collection (spec tasks, blueprint slices, files, a count) across concurrent workers with a zero-token supervisor and a shared `@mention` blackboard.
- **Any kind of spec** — milestones, plans, repository memories, retrospectives, or your own schema (incidents, RFCs, migrations). Each `specs:` collection declares its fields, items, ID prefixes, and default workflow, and feeds diff-aware context into gate prompts.
- **Rules that work everywhere** — a built-in, language-agnostic lint pack (design depth, complexity ratchets, clones, dead code, weakened tests) runs with zero config; add your own zone rules or executable `acdd-rule` blocks next to the invariants in your docs.
- **Proof, not promises** — every gate claims a budgeted contract, runs real checks, and needs an independent reviewer before an atomic commit lands.

---

## Quick Start

```bash
# 1. Install the binary + 5 agent skills (Linux/macOS, SHA-256 verified; --nightly for pre-releases)
curl -fsSL https://raw.githubusercontent.com/ContextUnity/contextunity-acdd/main/install.sh | sh

# 2. Initialize, index & lint any Git repository
acdd init                        # starter acdd.yaml, .acdd/workflows/default.yaml, .gitignore rules
acdd build .                     # .acdd/code-map.sqlite (MCP keeps it fresh automatically)
acdd lint --categories all       # architecture, docs, syntax, clones, dead code, cycles

# 3a. Everyday fix or focused feature — no spec file needed
acdd start --goal "Reject expired JWTs before DB lookup" --scope src/auth/ --scope tests/

# 3b. Multi-task spec — parallel waves in isolated Git worktrees
acdd draft milestones jwt-rotation --title "JWT Key Rotation"
acdd start docs/milestones/AC-001-jwt-rotation.md --worktree
```

`install.sh` puts `acdd` in `~/.local/bin`, links the skills for Claude Code, Codex, Antigravity/Gemini, and Cursor, and configures `.mcp.json`. See [`INSTALL.md`](INSTALL.md) for `cargo install` and manual MCP setup.

---

## Three Engines, One Binary

| Engine | Storage | What agents get |
| --- | --- | --- |
| **Index** | `.acdd/code-map.sqlite` | SHA-256-verified symbol reads (`acdd_read`), federated search over code, docs, rules, and config (`acdd_search`), caller blast radius, covering tests, removal safety, AST pattern search, and code ↔ doc ↔ `INV-*` links across `linked_workspaces` |
| **Lint** | same graph | Built-in rule pack + your rules in one pass; diff-scoped (`--staged`, `--changed`, `--base`), fixture-tested (`acdd lint eval`), legacy findings baselined in `allow.yaml`, and a read-only `--live-edit` pulse for agent hooks |
| **State** | `.acdd/state.sqlite` | Specs and `--goal` tasks become DAG runs: claim a 6-tier budgeted contract, verify, submit, review independently, and deliver atomic commits in managed worktrees |

### Graph Tools, Linked Workspaces & Universal Specs

- **Graph tools instead of `grep` loops** — query verified AST relationships directly from the SQLite graph: callers and blast radius (`impact`), full edge inspection (`explain`), covering tests (`query tests`), static removal checks (`query remove`), clone and dead-code sweeps (`query run duplicates | dead_tails`), PageRank hotspots, diff impact, file-domain cohesion (`analyze --mode hotspots | diff_impact | cochange | file_domains`), and bounded read-only SQL (`query sql`).
- **Linked workspaces** — add sibling repositories under `linked_workspaces` in `acdd.yaml` so search, `inspect`, `explain`, and `impact` cross repository boundaries in one graph, with opt-in `lint: true` per linked repo.
- **Universal specs & gates** — declare any Markdown collection under `specs:` (milestones, plans, memories, retrospectives, RFCs, incidents) with typed fields, items, ID prefixes, and default workflows. Customize gate DAGs in YAML (`inherit:`, `gates_patch:`, `swarm:`, `context:` lenses, `proof:` schemas):

```yaml
# acdd.yaml (excerpt)
linked_workspaces:
  - path: ../shared-lib
    lint: false
specs:
  incidents:
    path: docs/incidents
    prefixes: [INC]
    workflow: hotfix
```

```bash
acdd query impact "src/auth.rs:verify_token" --depth 2   # Inbound blast radius across files & linked repos
acdd query tests "src/auth.rs:verify_token"                # Verified test paths reaching the symbol
acdd query analyze --mode file_domains src/cli/            # Domain cohesion clusters for splitting large files
```

Lint example — keep a machine-checked rule next to the invariant it enforces:

````markdown
> [!IMPORTANT]
> - INV-HTTP-SINGLE-OWNER: Outbound HTTP clients are confined to `src/http_client/`.

```acdd-rule
id: INV-HTTP-SINGLE-OWNER
invariant: INV-HTTP-SINGLE-OWNER
severity: error
kind: single_owner
from: { paths: ["src/**"] }
to: { external_symbols: ["reqwest::Client"] }
owner_paths: ["src/http_client/**"]
```
````

Rules: [`acdd lint`](docs/reference/cli.md#unified-architectural-and-documentation-lint-acdd-lint) · [built-in rule IDs](docs/reference/mcp-tools.md#built-in-lint-rule-ids) · [lint configuration](docs/reference/configuration.md#architectural-zones-rules-and-built-in-rule-settings-lint_dirs--acddlintyaml) · [score weights & formula](https://acdd.contextunity.com/docs/lint/score/).

---

## Performance & Architecture Score

Measured on this repository (`schema 22`, release build: **1,623 files**, **46,586 nodes**, **165,963 edges**, **2,078 doc sections**, **0 parse errors**): a cold build finishes in **7.01 s** wall time (`6.36 s` worktree median), with AST extraction taking **1.60 s** wall time (**23.3 s** total CPU time across cores), link in **2.75 s**, persist in **3.25 s**, and FTS5 seal in **11.4 ms**. A repeat build reusing unchanged local facts finishes in **~4.97 s**.

The resulting SQLite index is **159 MB** with peak RSS **~955 MB** (under a **1.50 GiB** default budget cap). Resolution coverage reaches **85.3%** overall (**88.5%** in production code, `110,210 / 129,163` non-external references; `176,483` external references excluded). On the full **110-rule** lint suite, this repository reports **0 errors, 0 warnings, and 0 partial coverage** — a **100.00 / 100** Cleanliness Score (**Grade A**, **AI-Slop Index `0.00`**) across all **7 / 7** axes.

```bash
acdd score --top 10 --suggest-rules   # 0–100 Cleanliness Score, AI-Slop Index & PageRank hotspots
acdd score --base main                # Compare current tree against a baseline ref
```

Full axis weights, decay constants (`100 × exp(−k × density)`), and penalties: **[Architecture Cleanliness Score](https://acdd.contextunity.com/docs/lint/score/)**.

---

## Languages

| Build | Languages |
| --- | --- |
| **Default (13)** | Python, Rust, TypeScript, JavaScript, Vue, HTML/Jinja2, SQL, Protocol Buffers, Bash, CSS, JSON, YAML, TOML |
| **`--features all-languages` (+8)** | Go, Java, C#, Kotlin, PHP, Ruby, C, C++ |

Markdown/MDX docs are always indexed. Framework packs and project overrides: [framework manifests](docs/reference/framework-manifests.md).

---

## MCP Tools & CLI

| Area | MCP | CLI |
| --- | --- | --- |
| **Navigate** | `code_map_overview`, `acdd_search`, `code_map_inspect`, `code_map_explain`, `code_map_impact`, `ast_grep_search` | `query overview \| inspect \| explain \| impact`, `search`, `ast grep` |
| **Analyze** | `code_map_query` (tests, removal, clones, dead code, SQL…), `code_map_analyze` (score, hotspots, boundary, diff impact, co-change…) | `score`, `query tests \| remove \| run <op> \| sql \| analyze` |
| **Read & docs** | `acdd_read`, `get_doc` | `read`, `docs get \| check` |
| **Lint** | `code_map_lint` | `lint`, `lint eval` |
| **Runs & gates** | `acdd_state`, `acdd_claim`, `acdd_verify`, `acdd_submit`, `acdd_blackboard` | `start`, `next`, `claim`, `verify`, `submit`, `blackboard`, `roadmap`, `draft`, `run`, `exec` |
| **Help & plugins** | `acdd_guide`, `<domain>_<name>` | `guide`, `validate`, `tool <domain>_<name>` |

Full reference: **[MCP tools](docs/reference/mcp-tools.md)** · **[CLI](docs/reference/cli.md)** · **[Workflows](docs/reference/workflows.md)**.

---

## Workflows & Skills

- **Embedded workflows**: `code` (blueprint → parallel `build`/`review`/`deliver` per task → `run_tests` → `integration_review` → `handoff`), `documentation`, and the minimal `base`. Customize them in `.acdd/workflows/default.yaml` with `inherit:` and `gates_patch:`.
- **Copyable templates** in [`skills/acdd/references/acdd-workflow-examples/`](skills/acdd/references/acdd-workflow-examples/README.md): `hotfix`, `audit` (plus architecture-hygiene, PR review, and SAST overlays), `spec_planning`, and `memory_optimize`.
- **Agent skills** in [`skills/`](skills/): [`acdd`](skills/acdd/SKILL.md), [`contract-planning`](skills/contract-planning/SKILL.md), [`test-suite-rules`](skills/test-suite-rules/SKILL.md), [`close-review-findings`](skills/close-review-findings/SKILL.md), and [`agent-instructions`](skills/agent-instructions/SKILL.md).

---

## What's Next

Current stable: `v0.9.5` ([changelog](CHANGELOG.md)). Details in [`ROADMAP.md`](ROADMAP.md) and the [next-release page](https://acdd.contextunity.com/docs/releases/next/).

- **Next (`v0.10`)** — Live Gate Board with Prometheus/OTLP telemetry (`AC-007`), offline Web UI architecture map and diff viewer (`UX-007`), structured specification indexing (`LS-010`), graph-anchored incident ledger with CI PR gatekeeper (`AC-014`/`AC-015`), zero-daemon approvals and timers (`acdd tick`, `AC-008`), and an ACP multi-harness connector (`AC-010`).
- **Later** — authenticated HTTP MCP, interactive web steering, HMAC webhook ingress, and pluggable domain crates.

---

## Contributing

Contributions to language profiles, framework manifests, performance, and docs are welcome. Before opening a pull request:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets
cargo run -- docs check
cargo run -- validate
```

See [`CONTRIBUTING.md`](CONTRIBUTING.md), [`TESTS.md`](TESTS.md), and [`docs/README.md`](docs/README.md).

## License

Licensed under the [MIT License](LICENSE).
