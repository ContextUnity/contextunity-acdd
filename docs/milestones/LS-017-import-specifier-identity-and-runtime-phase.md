---
id: LS-017-import-specifier-identity-and-runtime-phase
title: "Raw import specifier identity and a single runtime-import phase owner"
spec: contract
status: planned
depends_on:
  - LS-015-polyglot-value-flow-coverage-span-and-web-linking
guidance:
  hitl: pro
owners:
  - crates/acdd-lint/src/architecture.rs
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/programming/typescript/mod.rs
  - crates/acdd-index/src/languages/programming/go.rs
  - crates/acdd-index/src/languages/support/c_family.rs
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/linker/resolution/imports.rs
  - crates/acdd-index/src/db/traversal/cycles.rs
  - crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs
  - crates/acdd-index/src/db/lint/arch/mod.rs
  - crates/acdd-index/src/db/lint/arch/edges.rs
  - crates/acdd-index/src/db/lint/arch/cycles.rs
  - crates/acdd-index/src/db/lint/catalog/rules.rs
  - crates/acdd-index/src/db/lint/catalog/embedded_examples.rs
  - tests/linker/
  - tests/framework_manifests/manifest_coordinates.rs
  - tests/framework_manifests/dependency_discovery.rs
  - tests/languages/proto.rs
  - tests/languages/profiles/popular.rs
  - tests/core/arch_lint/primitives_and_hygiene.rs
  - tests/core/arch_lint/complexity_and_rules.rs
  - docs/reference/languages.md
  - docs/reference/configuration.md
  - ROADMAP.md
  - docs/milestones/LS-017-import-specifier-identity-and-runtime-phase.md
invariants:
  - 'INV-IMPORT-SPECIFIER-IDENTITY: The unquoted, angle-bracket-stripped raw import specifier (`Reference.module` trimmed of enclosing quotes and `<>`) is the single identity for `is_stdlib`, manifest dependency prefix matching, and `arch.unresolved_import` diagnostics; dot-joined `ImportPath.namespace` is strictly an internal workspace lookup key. No rule reconstructs separators via `type_syntax().separator` or `package.replace("/", ".")`.'
  - 'INV-IMPORT-PREFIX-SINGLE-OWNER: Package-prefix matching across manifest origins and dependency declarations has one canonical owner in `dependency_registry`, and `normalize_external_symbol_segments` splits on `:`, `.`, `/`, and `\` so slash and PHP backslash specifiers match uniformly.'
  - 'INV-IMPORT-PHASE-PARITY: Built-in `cycles.scc` and declarative `kind: forbid_cycles` (under default confidences) read one `runtime_import_edges` owner in `db/traversal/cycles.rs` (preloaded before rayon evaluation in `db/lint/arch/mod.rs`) that excludes proven type-only imports (`if TYPE_CHECKING:`, `import type`) and function/method-local deferred imports, while keeping mixed runtime+type-only edges intact and disabling both filters when explicit `confidences:` is set.'
acceptance_criteria:
  - 'AC-1: GIVEN TS/JS imports of `node:fs/promises`, `fs/promises`, `node:path`, `node:stream/web`, `node:test/reporters`, and `node:sqlite`, AND Go imports of `net/http`, `encoding/json`, and `database/sql`, AND C/C++ includes of `<sys/types.h>` and `<arpa/inet.h>`, WHEN `arch.unresolved_import` and `is_stdlib` run, THEN all valid stdlib imports produce 0 findings; GIVEN `node:fs/nope`, `fs/nope`, bare `sqlite` (without manifest), `fs-extra/promises`, `@scope/pkg/subpath`, and Go `github.com/acme/missing/sub` without declared dependencies, THEN each produces 1 finding spelling the original `/` specifier; GIVEN workspace modules with colliding names (`fs`, `stream`), THEN workspace precedence holds. Proof: linker corpus, manifest coordinate matrix, and lint eval tests.'
  - 'AC-2: GIVEN `external_symbols` rules (`matches_prefix`) evaluated against slash-separated (`@scope/pkg/subpath`, `node:fs/promises`), PHP backslash (`Acme\\Http\\Client`), and C/C++ header (`sys/types.h`) external imports, WHEN arch rules run, THEN prefix matching works cleanly without regression. Proof: `tests/core/arch_lint/primitives_and_hygiene.rs` contract test.'
  - 'AC-3: GIVEN Python `overlay.py -> spec.py -> blocks.py -> overlay.py` where `overlay.py -> spec.py` is inside `if TYPE_CHECKING:`, a TypeScript cycle broken by `import type`, and a Python cycle broken by a function-local deferred import, WHEN both `cycles.scc` and declarative `kind: forbid_cycles` (`edge_kinds: [imports]`, default confidences) run, THEN both report 0 findings; GIVEN a runtime import cycle, a mixed runtime + `TYPE_CHECKING` edge between the same modules, a class-body import, or a `forbid_cycles` rule explicitly setting `confidences: [exact, inferred]` (which disables both type-only and deferred filters), THEN the cycle is reported. Proof: `tests/core/arch_lint/complexity_and_rules.rs` contract tests.'
  - 'AC-4: GIVEN the updated language and configuration references, WHEN `acdd docs check`, `acdd validate`, and `acdd lint --categories all` run, THEN all pass. Proof: documentation and lint gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LS-017: Raw import specifier identity and a single runtime-import phase owner

Two import-pipeline abstractions currently conflate distinct concepts, causing cross-language bugs:

1. **Import specifier conflated with normalized workspace namespace**:
   - `linker/resolution/imports.rs` writes dot-joined `item.symbol` (`node:fs.promises`, `net.http`, `fs-extra.promises`, `@scope.pkg.subpath`) into `resolution_coverage.evidence`, even though `classification_for_path` already receives raw `Reference.module`.
   - `db/lint/hygiene/unresolved_imports.rs` attempts to restore separators using `profile.type_syntax().separator` (which is `"."` for TS/JS and Go, not `"/"`). As a result, exact slash entries already present in `TS_STDLIB` (`fs/promises`, `stream/web`, `node:test/reporters`) and `GO_STDLIB` (`net/http`, `encoding/json`, `database/sql`) fail `profile.is_stdlib`, and finding text corrupts `/` into `.`.
   - Compensating dot/slash prefix loops are duplicated in `dependency_registry/provenance.rs` and `profile/dependency_classification.rs`; `c_family.rs` replaces `/` with `.` and retains `<>` angle brackets in `Reference.module` while `is_stdlib_header` checks `sys/`; and `normalize_external_symbol_segments` (`crates/acdd-lint/src/architecture.rs`) splits on `:`, `.`, `/` without `\` (breaking PHP `A\B\C` if stored raw).
2. **Import phase logic split between `cycles.scc` and `forbid_cycles`**:
   - `db/traversal/cycles.rs` filters out proven type-only (`EdgeConfidence::Inferred`) imports and function/method-local deferred imports via SQL over `edge_occurrences`.
   - Declarative `kind: forbid_cycles` (`db/lint/arch/cycles.rs`) evaluates in parallel without a SQLite `Connection` over preloaded `ArchEdge` records (`db/lint/arch/mod.rs`, `db/lint/arch/edges.rs`) using `edge_kind_and_confidence_match_rule` (`catalog/rules.rs`), which admits `EdgeConfidence::Inferred` by default and never filters function-local imports — causing false cycles on valid Python `if TYPE_CHECKING:` and TypeScript `import type` patterns (e.g. `overlay.py -> spec.py -> blocks.py -> overlay.py` in `grid-view-spec`).

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0011](../adr/0011-language-linkers-and-framework-manifests.md) | Standard-library membership stays in generated language vocabularies (`TS_STDLIB`, `GO_STDLIB`); no framework pack entries for stdlib subpaths. |
| [ADR 0016](../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | `runtime_import_edges` lives in `db/traversal/cycles.rs` so both `cycles.scc` (traversal) and `forbid_cycles` (`lint`) share one owner; `normalize_external_symbol_segments` stays in `acdd-lint`. |

This milestone changes no ADR text and requires no SQLite schema version bump.

## Design decision

1. **Unquoted, delimiter-clean raw specifier as identity**: Persist the raw `Reference.module` stripped of quotes and `<>` angle brackets (falling back to `r.expression`) in `MissingIndexedImport` coverage evidence, keep `ImportPath.namespace` purely for workspace module lookup, unify package-prefix lookup in `dependency_registry`, add `\` to `normalize_external_symbol_segments` for PHP namespaces, and remove `type_syntax().separator` restoration and `package.replace('/', ".")` workarounds.
2. **Single `runtime_import_edges` owner preloaded before rayon evaluation**: Extract the occurrence-level runtime import edge set in `db/traversal/cycles.rs` so `collect_cycle_components_filtered` and `db/lint/arch/mod.rs` (preloading runtime import edge pairs once before rayon runs `eval_forbid_cycles`) share identical runtime-import semantics whenever `spec.confidences.is_empty()`. When a rule sets explicit `confidences:`, both the type-only and deferred-import filters are bypassed so explicit rule config stays authoritative.

Rejected alternatives:

- Classify Node stdlib solely by first segment (`fs/*`): falsely accepts invented subpaths (`node:fs/nope`, `fs/nope`) and breaks `node:`-only builtins (`node:test`, `node:sqlite`, `node:sea`), while leaving Go `net/http` and scoped npm broken.
- Duplicate the `edge_occurrences` SQL filter inside `db/lint/arch/cycles.rs`: violates `INV-SINGLE-OWNER` and breaks parallel rayon evaluation (which holds no `Connection`).
- Add a new `ImportPhase` SQLite column now: unnecessary schema bump while only two consumers exist and `edge_occurrences` already carries exact per-occurrence confidence.

## Non-goals

- Distribution-to-import package name aliases (`djangorestframework` -> `rest_framework`, `grpcio-health-checking` -> `grpc_health`).
- Changing `forbid_dependencies` default behavior on type-only imports (only `forbid_cycles` aligns with `cycles.scc`).

## Tasks in this milestone

The two tasks have strictly disjoint file scopes and run in parallel in Wave 0.

### task: import-specifier-identity

```yaml
task_ref: import-specifier-identity
target: "Persist unquoted, angle-bracket-stripped raw import specifiers in MissingIndexedImport coverage evidence, unify manifest prefix lookup in one owner, add backslash splitting to normalize_external_symbol_segments for PHP, remove dot-restoration hacks in unresolved_imports.rs and c_family.rs, and verify Node, Go, C/C++, PHP, scoped npm, and external_symbols prefix matching"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-lint/src/architecture.rs
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/programming/typescript/mod.rs
  - crates/acdd-index/src/languages/programming/go.rs
  - crates/acdd-index/src/languages/support/c_family.rs
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/linker/resolution/imports.rs
  - crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs
  - crates/acdd-index/src/db/lint/catalog/embedded_examples.rs
  - tests/linker/
  - tests/framework_manifests/manifest_coordinates.rs
  - tests/framework_manifests/dependency_discovery.rs
  - tests/languages/proto.rs
  - tests/languages/profiles/popular.rs
  - tests/core/arch_lint/primitives_and_hygiene.rs
  - docs/reference/languages.md
invariants:
  - 'INV-IMPORT-SPECIFIER-IDENTITY: `is_stdlib`, `import_provenance`, and `arch.unresolved_import` receive unquoted, angle-bracket-stripped raw specifiers as written in source.'
  - 'INV-IMPORT-PREFIX-SINGLE-OWNER: Package-prefix matching has one implementation shared by `provenance.rs` and `dependency_classification.rs`, and `normalize_external_symbol_segments` splits on `:`, `.`, `/`, and `\`.'
acceptance_criteria:
  - 'AC-1: GIVEN Node stdlib subpaths (`node:fs/promises`, `fs/promises`, `node:stream/web`, `node:test/reporters`, `node:sqlite`), Go stdlib (`net/http`, `encoding/json`, `database/sql`), and C/C++ headers (`<sys/types.h>`, `<arpa/inet.h>`), THEN all pass with 0 findings; GIVEN `node:fs/nope`, `fs/nope`, bare `sqlite`, `fs-extra/promises`, `@scope/pkg/subpath`, and Go `github.com/acme/missing/sub`, THEN each fails with the original `/` specifier; GIVEN workspace module collisions (`fs`, `stream`), THEN workspace precedence holds.'
  - 'AC-2: GIVEN `external_symbols` rules matching slash (`@scope/pkg/subpath`, `node:fs/promises`), PHP backslash (`Acme\\Http\\Client`), and C/C++ (`sys/types.h`) packages, THEN prefix matching passes.'
  - 'AC-4: GIVEN updated `docs/reference/languages.md`, WHEN `acdd docs check` runs, THEN it passes.'
status: planned
subtasks:
  - subtask_ref: raw-specifier-evidence
    title: "Emit unquoted, angle-bracket-stripped Reference.module in imports.rs MissingIndexedImport evidence and delete separator reconstruction in unresolved_imports.rs"
  - subtask_ref: single-prefix-matcher-and-c-php
    title: "Unify manifest prefix matching between provenance.rs and dependency_classification.rs, add backslash splitting in architecture.rs, and keep C/C++ header lookup slash-clean"
  - subtask_ref: specifier-identity-corpus
    title: "Add linker corpus, update raw-specifier assertions (manifest_coordinates, dependency_discovery, proto, popular), add arch_lint external_symbols slash/PHP/C test, Go/C feature tests, and lint eval examples"
```

- **Wave**: `0` | **Budget**: `~80` net production LOC (expected near-zero net after deleting duplicate prefix code and separator restoration).
- **Edge cases**: `node:`-only Node builtins (`node:test`, `node:test/reporters`, `node:sqlite`, `node:sea`) -> valid with `node:`, undeclared without `node:`; unknown subpath `node:fs/nope` -> reported; workspace module named `fs` or `stream` -> workspace precedence wins; C/C++ `<sys/types.h>` -> normalized identity `sys/types.h` (no `<`/`>`); PHP `use Acme\Http\Client;` -> matches `external_symbols` prefixes on `\` segments; relative TS imports (`./foo/bar`) stay workspace-resolved and never hit `MissingIndexedImport` unless missing; Deno/Bun specifiers unchanged.
- **Mutation to catch**: relaxing `is_stdlib` to accept any `node:*` or first-segment match; keeping `type_syntax().separator` restoration; leaking `<`/`>` in C/C++ header identity; dropping `\` splitting for PHP `external_symbols`.

### task: runtime-import-phase

```yaml
task_ref: runtime-import-phase
target: "Share one runtime_import_edges owner in db/traversal/cycles.rs between cycles.scc and declarative kind: forbid_cycles (preloaded before rayon evaluation in db/lint/arch/mod.rs) so proven type-only and function-local deferred imports are excluded by default while mixed edges and explicit confidences overrides stay enforced"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/db/traversal/cycles.rs
  - crates/acdd-index/src/db/lint/arch/mod.rs
  - crates/acdd-index/src/db/lint/arch/edges.rs
  - crates/acdd-index/src/db/lint/arch/cycles.rs
  - crates/acdd-index/src/db/lint/catalog/rules.rs
  - tests/core/arch_lint/complexity_and_rules.rs
  - docs/reference/configuration.md
invariants:
  - 'INV-IMPORT-PHASE-PARITY: `cycles.scc` and default `forbid_cycles` evaluate import cycles over the exact same preloaded `runtime_import_edges` predicate.'
acceptance_criteria:
  - 'AC-3: GIVEN Python `if TYPE_CHECKING:` (`overlay.py -> spec.py -> blocks.py -> overlay.py`), TypeScript `import type`, and Python function-local deferred import cycles, WHEN default `forbid_cycles` (`edge_kinds: [imports]`) runs, THEN it reports 0 findings; GIVEN a runtime cycle, a mixed runtime + `TYPE_CHECKING` edge, a class-body import, or explicit `confidences: [exact, inferred]` (which disables both type-only and deferred filters), THEN the cycle is reported.'
  - 'AC-4: GIVEN updated `docs/reference/configuration.md`, WHEN `acdd docs check` runs, THEN it passes.'
status: planned
subtasks:
  - subtask_ref: shared-runtime-import-owner
    title: "Extract shared runtime_import_edges loader in db/traversal/cycles.rs, preload it in db/lint/arch/mod.rs, and consume it in db/lint/arch/cycles.rs"
  - subtask_ref: import-phase-parity-tests-and-docs
    title: "Add arch_lint contract tests (TYPE_CHECKING, import type, deferred local, class-body, mixed edge, explicit confidences) and update configuration.md"
```

- **Wave**: `0` | **Budget**: `~60` net production LOC.
- **Edge cases**: mixed edge (both runtime import and `TYPE_CHECKING` import between the same two modules) -> runtime cycle still reported; class-body import -> runtime; `forbid_cycles` on `calls` edges -> unaffected (inferred call edges still count); explicit `confidences: [exact, inferred]` -> disables BOTH type-only and deferred-import filters; `forbid_dependencies` -> unchanged.
- **Mutation to catch**: dropping `EdgeConfidence::Inferred` globally in `is_default_edge_confidence`; skipping `calls` edges; hiding mixed runtime + type-only cycles; failing to preload runtime import pairs before parallel rayon execution.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, plus `cargo test --features lang-go,lang-c,lang-cpp,lang-php,lang-ruby` on Go/C/C++/PHP/Ruby linker, profile (`tests/languages/profiles/popular.rs`), and unresolved-import tests and full `tests/linker/`, `tests/framework_manifests/manifest_coordinates.rs`, `tests/framework_manifests/dependency_discovery.rs`, `tests/languages/proto.rs`, and `tests/core/arch_lint/`.

## Risks

| Risk | Control |
|---|---|
| Raw `/` or `\` specifiers in `coverage.evidence` alter `external_symbols` rule matching (`matches_prefix`). | Strip `<>`/quotes, add `\` to `normalize_external_symbol_segments`, and test slash, PHP backslash, and C header `external_symbols` prefixes in `tests/core/arch_lint/primitives_and_hygiene.rs`. |
| Default `forbid_cycles` filtering hides a mixed runtime + `TYPE_CHECKING` edge if aggregated edge confidence were `inferred`. | Preload runtime import edge pairs from `edge_occurrences` via `db/traversal/cycles.rs` before rayon evaluation and assert the mixed-edge case in tests. |
