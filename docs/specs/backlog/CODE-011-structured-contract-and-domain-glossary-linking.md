---
id: CODE-011-structured-contract-and-domain-glossary-linking
title: "Structured OpenAPI/JSON-Schema/SQL-ORM/GraphQL/Proto/AsyncAPI/env contract indexing, cross-language drift lints, and domain glossary verification"
spec: contract
status: planned
track: code
binary: acdd-code
release: "backlog"
supersedes:
  - LS-010-structured-spec-indexing-and-contract-linking
  - LS-011-domain-glossary-spec-verification-and-init-workflow
depends_on:
  - CODE-004-closed-world-lint-precision-security-sinks-and-corpus-ratchet
  - STATE-005-fold-acdd-state-into-root-control-plane
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-code/src/
  - crates/acdd-code/tests/
  - crates/acdd/src/state_bridge/
  - crates/acdd/src/workflow/
  - crates/acdd/src/mcp/
  - crates/acdd/tests/
  - docs/architecture/
  - docs/reference/
  - skills/acdd/SKILL.md
  - website/pages/
  - ROADMAP.md
invariants:
  - 'INV-CONTRACT-INDEXING-DETERMINISTIC: Structured specification extraction (OpenAPI/Swagger 2.0, JSON Schema, SQL DDL + Prisma/Drizzle/SQLAlchemy/Django ORM schemas, GraphQL, Protobuf, AsyncAPI, `.env.example`/deploy schemas) runs strictly deterministically in Rust with zero LLM calls and zero network I/O, reusing existing YAML/JSON/TOML/Proto/manifest parsers.'
  - 'INV-CONTRACT-PROVENANCE-LOCATOR: Every indexed contract entity carries a typed `ContractLocator` (file path, line/byte span, content digest, and canonical contract URI such as `openapi:POST:/v1/orders` or `sql:table:orders.user_id`) so incremental `DeltaSymbolDiff` updates re-extract only changed contracts and `acdd_read` slices exact definitions without loading full spec files.'
  - 'INV-CONTRACT-AUTO-ACTIVATED: Contract extractors and contract-drift lint rules activate only when matching contract files are present in the workspace (or explicitly enabled in `acdd.yaml`) and default to `Warn` for external workspaces, adding zero overhead or noise to repositories without those contract formats.'
  - 'INV-CONTRACT-TYPED-EXTENSIBLE-SPI: Format parsing is isolated behind a typed `ContractFormat` trait (`crates/acdd-code/src/contracts/`) emitting closed `ContractEntity`, `ContractLocator`, and `ContractBindingFact` values, while framework and repository contract-to-code bindings are declared in extensible Contract Pack manifests (built-in packs plus repo-local `.acdd/contracts/*.toml|yaml`) so adding a new framework or spec format requires zero changes in shared linker or lint code.'
  - 'INV-SINGLE-OWNER-CONTRACT-GRAPH: Contract nodes and `ImplementsContract`/`ReadsContract`/`WritesContract` edges live inside `ValenceShell`/`CoreBody` (`code-map.sqlite`) and flow through `code_map_impact`, `code_map_inspect`, `acdd_read`, and `acdd-code lint` without parallel graph stores.'
  - 'INV-GLOSSARY-SPEC-REUSE: Embedded `glossary` specs (`crates/acdd-core/src/spec/embedded/glossary.yaml`) reuse `SpecSchemaDef` (`acdd_core::spec`) and existing `symbols` item resolution (`src/state_bridge/spec_collection.rs`) without introducing a parallel schema format or shadow parser, while term-drift lints and `pre_edit_shield` terms stay confined to the edited file''s bounded-context `scope`, and standalone `glossary_init` workflow leaves `acdd init` unchanged.'
acceptance_criteria:
  - 'AC-1: GIVEN OpenAPI 3.x / Swagger 2.0 specs and JSON Schema (`*.schema.json`) alongside backend/frontend code, WHEN `acdd-code build` runs, THEN endpoints (`openapi:<METHOD>:<path>`), status codes, schemas, and DTO fields persist with `ContractLocator` spans and link to route handlers and HTTP clients; `acdd_read(selector="openapi:POST:/v1/orders")` returns the bounded slice.'
  - 'AC-2: GIVEN SQL DDL/migrations (`.sql` `CREATE`/`ALTER TABLE`) and ORM models (Prisma `.prisma`, Drizzle, SQLAlchemy, Django), WHEN `acdd-code build` runs, THEN tables, columns, PK/FKs, and indexes persist (`sql:table:<name>.<col>`) and link to ORM models, SQL queries, and tests; changing a column reports downstream impact across backend, frontend, and tests via `code_map_impact`.'
  - 'AC-3: GIVEN GraphQL (`.graphql`/`.gql`), Protobuf (`.proto`), AsyncAPI (`asyncapi.{yaml,yml,json}`), and environment/deploy contracts (`.env.example`, typed config schemas, optional `docker-compose.yml` / CI inputs), WHEN `acdd-code build` runs, THEN GraphQL types/operations, Protobuf services/RPCs/messages, AsyncAPI channels/payloads, and env vars/ports link to resolvers, gRPC handlers, publishers/subscribers, and `env::var`/`os.environ`/`process.env` reads.'
  - 'AC-4: GIVEN contract-to-code mismatches, WHEN `acdd-code lint` runs on workspaces containing those contracts, THEN built-in rules (`contract.unimplemented_endpoint`, `contract.undocumented_route`, `contract.unused_schema_field`, `contract.dead_column`, `contract.missing_env_declaration`) report exact `ContractLocator` coordinates with `0` false positives on matched fixtures and `0` overhead/findings on repos without contract files.'
  - 'AC-5: GIVEN embedded `glossary` Spec schema (`### term: <canonical_name>` with `context`, `definition`, `scope`, optional `symbols`, optional `aliases_forbidden`) and standalone `glossary_init` workflow, WHEN `acdd validate`, `acdd docs check`, `acdd-code lint`, `pre_edit_shield`, and `acdd start --workflow glossary_init` run, THEN invalid schemas or stale `symbols` fail closed, `aliases_forbidden` flags drift only inside the owning bounded-context `scope`, `pre_edit_shield` surfaces scoped terms within budget, and `glossary_init` gates fail closed on invalid glossaries.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# CODE-011: Structured OpenAPI / JSON Schema / SQL-ORM / GraphQL / Proto / AsyncAPI / env contract indexing, cross-language drift lints, and domain glossary verification

`CODE-011` consolidates and restores deferred milestones [`LS-010`](../archive/superseded/LS-010-structured-spec-indexing-and-contract-linking.md) and [`LS-011`](../archive/superseded/LS-011-domain-glossary-spec-verification-and-init-workflow.md) on top of `crates/acdd-code` (`CODE-004`) and `acdd_core::spec` (`CORE-001`) ([ADR 0014](../../adr/0014-declarative-spec-schemas-and-items.md), [ADR 0018](../../adr/0018-five-binary-six-crate-workspace-and-native-harness-plugin.md), [ADR 0022](../../adr/0022-two-plane-fact-storage-scoped-delta-and-closed-world-linking.md)).

## Supersedes Mapping (`LS-010` + `LS-011` -> `CODE-011`)

| Former Task (`LS-010` / `LS-011`) | Consolidated `CODE-011` Task | Wave |
|---|---|---|
| `LS-010/contract-locator-and-graph-schema` + `LS-011/glossary-spec-schema-and-validation` | `contract-locator-spi-and-glossary-schema` | `0` |
| `LS-010/openapi-and-json-schema-contracts` + `LS-010/sql-and-orm-schema-contracts` | `openapi-json-schema-sql-orm-contracts` | `1` (parallel) |
| `LS-010/graphql-protobuf-and-asyncapi-contracts` + `LS-010/env-and-deploy-config-contracts` | `graphql-proto-asyncapi-and-env-contracts` | `1` (parallel) |
| `LS-011/glossary-lint-and-shield-context` + `LS-011/glossary-init-workflow-and-docs` | `glossary-lint-shield-and-init-workflow` | `1` (parallel) |
| `LS-010/cross-language-contract-impact-and-drift-lint` + `LS-011/glossary-docs` | `contract-impact-drift-lint-and-docs` | `2` |

## Tasks in this milestone

### task: contract-locator-spi-and-glossary-schema

```yaml
task_ref: contract-locator-spi-and-glossary-schema
target: "Introduce typed ContractFormat extractor SPI, ContractEntity, ContractLocator provenance (file path, span, content digest, canonical URI), declarative Contract Pack manifest loader (built-in + .acdd/contracts/*.toml|yaml), ValenceShell/CoreBody contract node/edge kinds (ImplementsContract, ReadsContract, WritesContract), selector-based acdd_read/code_map_inspect, auto-activation detection, embedded glossary Spec schema (acdd_core::spec), and spec_collection.rs symbols anchor verification"
contract_revision: 1
depends_on: []
tags:
  - default
max_net_loc: 450
scope:
  - crates/acdd-core/src/contracts/
  - crates/acdd-core/src/spec/
  - crates/acdd-code/src/contracts/
  - crates/acdd-code/src/models/
  - crates/acdd-code/src/store/
  - crates/acdd-code/src/spectrum/
  - crates/acdd-code/src/reader/
  - crates/acdd/src/state_bridge/spec_collection.rs
  - crates/acdd/src/mcp/
  - crates/acdd/tests/acdd/
invariants:
  - 'INV-CONTRACT-TYPED-EXTENSIBLE-SPI: Format parsing is isolated behind `ContractFormat` + declarative Contract Packs without hardcoded format branches in shared linker/lint code.'
  - 'INV-CONTRACT-PROVENANCE-LOCATOR: Every contract entity carries `ContractLocator` (path, span, digest, URI) enabling bounded `acdd_read` slicing and `DeltaSymbolDiff` invalidation.'
  - 'INV-GLOSSARY-SPEC-REUSE: Embedded `glossary.yaml` reuses `SpecSchemaDef` and `spec_collection.rs` `symbols` resolution.'
acceptance_criteria:
  - 'AC-1: `acdd_read(selector="openapi:POST:/v1/orders")` / `code_map_inspect("sql:table:orders")` return bounded contract slices; `acdd validate` fails closed on invalid `glossary` specs (`### term:`, `context`, `definition`, `scope`); `acdd docs check` flags dangling `symbols` anchors.'
status: planned
subtasks:
  - subtask_ref: contract-spi-locator-and-pack-loader
    title: "Implement ContractFormat SPI, ContractLocator provenance, Contract Pack loader, and ValenceShell/CoreBody contract edges"
  - subtask_ref: embedded-glossary-schema-and-anchors
    title: "Add embedded glossary.yaml SpecSchemaDef in crates/acdd-core/src/spec/ and wire spec_collection.rs symbols verification"
```

### task: openapi-json-schema-sql-orm-contracts

```yaml
task_ref: openapi-json-schema-sql-orm-contracts
target: "Add deterministic OpenAPI 3.x / Swagger 2.0 and JSON Schema (*.schema.json) extractors plus sequential SQL DDL/migration (.sql CREATE/ALTER TABLE) and Prisma (.prisma) / Drizzle / SQLAlchemy / Django ORM model contract extractors linked to handlers, HTTP clients, SQL queries, and tests"
contract_revision: 1
depends_on:
  - contract-locator-spi-and-glossary-schema
tags:
  - default
max_net_loc: 450
scope:
  - crates/acdd-code/src/languages/config/
  - crates/acdd-code/src/linker/contracts/
  - crates/acdd-code/tests/languages/
invariants:
  - 'INV-CONTRACT-INDEXING-DETERMINISTIC: OpenAPI/Swagger 2.0, JSON Schema, SQL DDL migration order, and ORM schema linking execute deterministically with zero LLM or network calls.'
acceptance_criteria:
  - 'AC-1: OpenAPI 3.x/Swagger 2.0 endpoints, status codes, and JSON Schema DTO fields link to backend routes and frontend HTTP clients.'
  - 'AC-2: Sequential `.sql` migrations and Prisma/Drizzle/SQLAlchemy/Django models emit `sql:table:<name>.<col>` nodes linked to ORM models, queries, and tests.'
status: planned
subtasks:
  - subtask_ref: openapi-swagger2-and-json-schema
    title: "Implement OpenAPI 3.x / Swagger 2.0 and JSON Schema contract extractors and route/client linkers"
  - subtask_ref: sql-migrations-and-orm-alignment
    title: "Implement ordered SQL DDL/migration and Prisma/Drizzle/SQLAlchemy/Django ORM contract extractors and linkers"
```

### task: graphql-proto-asyncapi-and-env-contracts

```yaml
task_ref: graphql-proto-asyncapi-and-env-contracts
target: "Add deterministic GraphQL (.graphql/.gql), AsyncAPI (asyncapi.{yaml,yml,json}), upgraded Protobuf (.proto), and environment/deployment (.env.example, typed config schemas, optional docker-compose.yml / CI inputs) extractors linked to resolvers, gRPC handlers, publishers/subscribers, and env reads"
contract_revision: 1
depends_on:
  - contract-locator-spi-and-glossary-schema
tags:
  - default
max_net_loc: 420
scope:
  - crates/acdd-code/src/languages/schema/
  - crates/acdd-code/src/linker/env/
  - crates/acdd-code/tests/core/
invariants:
  - 'INV-CONTRACT-AUTO-ACTIVATED: Schema and environment extractors activate only when matching contract artifacts exist in the workspace.'
acceptance_criteria:
  - 'AC-3: GraphQL types/operations, Protobuf services/RPCs/messages, AsyncAPI channels/payloads, and `.env.example` / deploy ports link semantically to implementing handlers, publishers/subscribers, and `env::var` / `os.environ` / `process.env` reads.'
status: planned
subtasks:
  - subtask_ref: graphql-protobuf-asyncapi-extractors
    title: "Implement GraphQL and AsyncAPI extractors and upgrade Protobuf semantic service/RPC/message linking"
  - subtask_ref: env-and-deploy-schema-extractors
    title: "Implement .env.example, config schema, and compose/CI input/port linking to env reads and scripts"
```

### task: glossary-lint-shield-and-init-workflow

```yaml
task_ref: glossary-lint-shield-and-init-workflow
target: "Implement scoped glossary alias-drift lint rule, pre_edit_shield bounded-context glossary term projection, and standalone embedded glossary_init workflow (src/workflow/embedded/glossary_init.yaml)"
contract_revision: 1
depends_on:
  - contract-locator-spi-and-glossary-schema
tags:
  - default
max_net_loc: 320
scope:
  - crates/acdd-code/src/spectrum/lint/docs_lint.rs
  - crates/acdd-code/src/reader/shields.rs
  - crates/acdd/src/workflow/
  - crates/acdd-code/tests/query_context/
invariants:
  - 'INV-GLOSSARY-SPEC-REUSE: Term-drift lint findings and `pre_edit_shield` terms stay confined to the bounded context owning the edited file, and `glossary_init` does not alter `acdd init`.'
acceptance_criteria:
  - 'AC-5: Glossary drift lint flags `aliases_forbidden` inside owning `scope` with canonical-term fix hints and zero cross-context FPs; `pre_edit_shield` surfaces compact terms without evicting `inv=`/`callers=`; `acdd validate --workflow glossary_init` and fail-closed verification gates pass.'
status: planned
subtasks:
  - subtask_ref: glossary-drift-lint-and-shield
    title: "Add scoped glossary alias-drift lint rule (with fail/pass/skip evals) and bounded pre_edit_shield term projection"
  - subtask_ref: embedded-glossary-init-workflow
    title: "Author embedded glossary_init.yaml workflow, register in src/workflow/inherit.rs, and verify fail-closed gate graph"
```

### task: contract-impact-drift-lint-and-docs

```yaml
task_ref: contract-impact-drift-lint-and-docs
target: "Wire contract nodes into code_map_impact for cross-language blast radius, ship all 5 built-in contract-drift lint rules (contract.unimplemented_endpoint, contract.undocumented_route, contract.unused_schema_field, contract.dead_column, contract.missing_env_declaration) with Warn defaults and eval fixtures, verify cold == delta Merkle parity, and update docs, skill, and website"
contract_revision: 1
depends_on:
  - openapi-json-schema-sql-orm-contracts
  - graphql-proto-asyncapi-and-env-contracts
  - glossary-lint-shield-and-init-workflow
tags:
  - default
max_net_loc: 380
scope:
  - crates/acdd-code/src/lint_contract/
  - crates/acdd-code/src/spectrum/lint/contracts/
  - crates/acdd-code/src/spectrum/traversal/
  - docs/architecture/
  - docs/reference/
  - skills/acdd/SKILL.md
  - website/pages/
  - ROADMAP.md
invariants:
  - 'INV-SINGLE-OWNER-CONTRACT-GRAPH: `code_map_impact` and the 5 `contract.*` lint rules evaluate persisted `ValenceShell`/`CoreBody` contract nodes and preserve `cold == delta` Merkle parity.'
acceptance_criteria:
  - 'AC-4: All 5 `contract.*` rules pass `acdd-code lint eval` fail/pass/skip fixtures with exact `ContractLocator` spans, `Warn` external defaults, and `0` overhead/findings when contract files are absent; `./website/build.sh --check` passes.'
status: planned
subtasks:
  - subtask_ref: contract-impact-and-5-drift-rules
    title: "Wire contract nodes into code_map_impact and implement the 5 contract.* drift lint rules with eval fixtures"
  - subtask_ref: contract-glossary-docs-and-website
    title: "Document contract linking, drift rules, glossary specs, and glossary_init in docs/, skill, and website/"
```
