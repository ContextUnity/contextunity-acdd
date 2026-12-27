---
id: LS-010-structured-spec-indexing-and-contract-linking
title: "Structured specification indexing, cross-language contract linking, and contract-drift lint rules"
doc_type: contract
status: cancelled
cancellation_reason: "superseded by CODE-011"
depends_on:
  - LS-006-language-facts-layer-and-tier2-parity
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-index/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/reference/
  - docs/milestones/LS-010-structured-spec-indexing-and-contract-linking.md
  - ROADMAP.md
  - CHANGELOG.md
  - website/
invariants:
  - 'INV-CONTRACT-INDEXING-DETERMINISTIC: Structured specification extraction (OpenAPI, SQL/ORM schemas, GraphQL, Protobuf, JSON Schema, AsyncAPI, environment/deploy schemas) runs strictly deterministically in Rust with zero LLM calls and zero network I/O, reusing existing YAML/JSON/TOML/Proto/manifest parsers.'
  - 'INV-CONTRACT-PROVENANCE-LOCATOR: Every indexed contract entity carries a typed `ContractLocator` (file path, line/byte span, content digest, and canonical contract URI such as `openapi:POST:/v1/orders` or `sql:table:orders.user_id`) so incremental updates re-extract only changed contracts and `acdd_read` slices exact definitions without loading full spec files.'
  - 'INV-CONTRACT-AUTO-ACTIVATED: Contract extractors and contract-drift lint rules activate only when matching contract files are present in the workspace (or explicitly enabled in `acdd.yaml`) and default to `Warn` for external workspaces, adding zero overhead or noise to repos without those contract formats.'
  - 'INV-CONTRACT-TYPED-EXTENSIBLE-SPI: Format parsing is isolated behind a typed `ContractFormat` trait (`crates/acdd-index/src/contracts/`) emitting closed `ContractEntity`, `ContractLocator`, and `ContractBindingFact` values, while framework and repository contract-to-code bindings are declared in extensible Contract Pack manifests (built-in packs plus repo-local `.acdd/contracts/*.toml|yaml`, mirroring `FrameworkPack`) so adding a new framework or custom spec format requires zero changes in shared linker or lint code.'
  - 'INV-SINGLE-OWNER-CONTRACT-GRAPH: Contract nodes and `ImplementsContract`/`ReadsContract`/`WritesContract` edges live inside `code-map.sqlite` and flow through the existing `code_map_impact`, `code_map_inspect`, `acdd_read`, and `acdd lint` engines without parallel graph stores.'
acceptance_criteria:
  - 'AC-01: GIVEN a workspace containing OpenAPI 3.x/Swagger 2.0 specs and JSON Schema files alongside backend/frontend code, WHEN `acdd build` runs, THEN endpoints (`openapi:<METHOD>:<path>`), schema definitions, and fields are persisted with `ContractLocator` spans and linked to implementing handlers and calling clients; `acdd_read(selector="openapi:POST:/v1/orders")` returns the bounded contract slice instead of the whole file.'
  - 'AC-02: GIVEN SQL DDL/migrations (`.sql`) and ORM schema definitions (Prisma `.prisma`, Drizzle/SQLAlchemy/Django models), WHEN `acdd build` runs, THEN tables, columns, primary/foreign keys, and indexes are persisted (`sql:table:<name>.<col>`) and linked to ORM models, queries, and tests; changing a column reports downstream impact across backend, frontend, and tests via `code_map_impact`.'
  - 'AC-03: GIVEN GraphQL (`.graphql`/`.gql`), Protobuf (`.proto`), and AsyncAPI (`asyncapi.{yaml,yml,json}`) contracts alongside code, WHEN `acdd build` runs, THEN GraphQL types/operations, Protobuf services/RPCs/messages, and AsyncAPI channels/payloads link semantically to generated/hand-written resolvers, handlers, publishers, and subscribers.'
  - 'AC-04: GIVEN environment and deployment contract files (`.env.example`, typed config schemas, and optional `docker-compose.yml` / CI workflow inputs), WHEN `acdd build` runs, THEN declared variables, ports, and targets link to `env::var` / `os.environ` / `process.env` reads and script references in code.'
  - 'AC-05: GIVEN contract-to-code mismatches (an OpenAPI/GraphQL/Proto operation with no implementing handler, a backend route missing from the contract, a SQL column or schema field never read/written by code, or an `env` read absent from `.env.example`), WHEN `acdd lint` runs on a workspace containing those contracts, THEN built-in contract-drift rules (`contract.unimplemented_endpoint`, `contract.undocumented_route`, `contract.unused_schema_field`, `contract.dead_column`, `contract.missing_env_declaration`) report each mismatch with exact `ContractLocator` coordinates and zero false positives on matched fixtures.'
  - 'AC-06: GIVEN a workspace with none of these contract files, WHEN `acdd build` and `acdd lint` run, THEN zero contract extractors fire, zero contract findings are emitted, and cold-build overhead is negligible.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
---

# LS-010: Structured specification indexing, cross-language contract linking, and contract-drift lint rules

Modern repositories store their real cross-service and cross-layer contracts outside source code: OpenAPI specs, SQL migrations and ORM schemas, GraphQL/Protobuf/AsyncAPI definitions, JSON Schemas, and `.env.example` / deployment manifests. Today ACDD indexes source code and Markdown documentation, but contract files are parsed only syntactically without semantic linking to the code that implements or consumes them.

This milestone adds deterministic, zero-LLM structured specification indexing into `code-map.sqlite` with typed `ContractLocator` provenance, enabling:
1. **Cross-language `code_map_impact`** from any contract field, column, endpoint, RPC, or env var through backend handlers, ORM models, frontend clients, and contract tests.
2. **Token-efficient contract navigation** (`acdd_read(selector="openapi:POST:/v1/orders")`, `code_map_inspect("sql:table:orders")`) so agents inspect exact contract slices + linked symbols instead of reading 3,000-line YAML/SQL files.
3. **Deterministic contract-to-code drift detection** via built-in `acdd lint` rules that catch unimplemented endpoints, undocumented routes, dead SQL columns / schema fields, and undeclared environment variables.

## Tasks in this milestone

### task: contract-locator-and-graph-schema

```yaml
task_ref: contract-locator-and-graph-schema
target: "Introduce typed ContractFormat extractor SPI, ContractEntity, ContractLocator provenance (file path, line/byte span, content digest, canonical contract URI), declarative Contract Pack manifest loader (built-in + repo-local .acdd/contracts/ binding rules mapping contract entities to LanguageProfile facts), persisted contract node/edge kinds (ImplementsContract, ReadsContract, WritesContract) in acdd-core/acdd-index, selector-based acdd_read and code_map_inspect for contract URIs, and auto-activation detection"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/contracts/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/reader/
  - src/mcp/
  - tests/
  - docs/architecture/
status: planned
```

- **Wave**: `0` | **Budget**: `~450` net prod LOC. Reuses existing `code-map.sqlite` node/edge tables and `acdd_read` selector dispatch (`INV-SINGLE-OWNER-CONTRACT-GRAPH`).

### task: openapi-and-json-schema-contracts

```yaml
task_ref: openapi-and-json-schema-contracts
target: "Add deterministic OpenAPI 3.x / Swagger 2.0 and JSON Schema (*.schema.json) contract extractors reusing existing YAML/JSON parsers to emit endpoint, status-code, and DTO field nodes with ContractLocator spans and link them to backend route registrations and frontend HTTP client calls"
contract_revision: 1
depends_on:
  - contract-locator-and-graph-schema
tags: [default]
scope:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - tests/
  - docs/reference/
status: planned
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC. Parallel with SQL/ORM, GraphQL/Proto/AsyncAPI, and Env/Deploy extractors.

### task: sql-and-orm-schema-contracts

```yaml
task_ref: sql-and-orm-schema-contracts
target: "Add deterministic SQL DDL/migration (.sql CREATE/ALTER TABLE) and Prisma (.prisma) contract extractors plus Drizzle/SQLAlchemy/Django model alignment to emit table, column, PK/FK, and index nodes linked to ORM models, SQL queries, and tests"
contract_revision: 1
depends_on:
  - contract-locator-and-graph-schema
tags: [default]
scope:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - tests/
  - docs/reference/
status: planned
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC. Tracks sequential migration alterations (`ALTER TABLE ADD/DROP/RENAME COLUMN`) in deterministic lexical/timestamp order.

### task: graphql-protobuf-and-asyncapi-contracts

```yaml
task_ref: graphql-protobuf-and-asyncapi-contracts
target: "Add deterministic GraphQL (.graphql/.gql) and AsyncAPI (asyncapi.{yaml,yml,json}) extractors and upgrade existing Protobuf (.proto) extraction with semantic service/RPC/message/channel linking to resolvers, gRPC handlers, message publishers, and subscribers"
contract_revision: 1
depends_on:
  - contract-locator-and-graph-schema
tags: [default]
scope:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - tests/
  - docs/reference/
status: planned
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC.

### task: env-and-deploy-config-contracts

```yaml
task_ref: env-and-deploy-config-contracts
target: "Add deterministic environment and deployment contract extractors (.env.example, typed config schemas, and optional docker-compose.yml / CI workflow inputs & service ports) linked to env::var / os.environ / process.env reads and script/binary invocations in code"
contract_revision: 1
depends_on:
  - contract-locator-and-graph-schema
tags: [default]
scope:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - tests/
  - docs/reference/
status: planned
```

- **Wave**: `1` | **Budget**: `~300` net prod LOC.

### task: cross-language-contract-impact-and-drift-lint

```yaml
task_ref: cross-language-contract-impact-and-drift-lint
target: "Wire contract nodes into code_map_impact for cross-language blast-radius traversal and ship built-in contract-drift lint rules (contract.unimplemented_endpoint, contract.undocumented_route, contract.unused_schema_field, contract.dead_column, contract.missing_env_declaration) in acdd-lint and acdd-index with Warn defaults, pass/fail lint eval fixtures, and reference docs"
contract_revision: 1
depends_on:
  - openapi-and-json-schema-contracts
  - sql-and-orm-schema-contracts
  - graphql-protobuf-and-asyncapi-contracts
  - env-and-deploy-config-contracts
tags: [default]
scope:
  - crates/acdd-lint/src/
  - crates/acdd-index/src/db/
  - .acdd/lint/
  - tests/
  - docs/reference/
  - ROADMAP.md
  - CHANGELOG.md
  - website/
status: planned
```

- **Wave**: `2` | **Budget**: `~400` net prod LOC.
