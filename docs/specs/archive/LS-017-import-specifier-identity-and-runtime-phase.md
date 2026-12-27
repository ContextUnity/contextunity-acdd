---
id: LS-017-import-specifier-identity-and-runtime-phase
title: Raw import specifier identity and a single runtime-import phase owner
spec: contract
status: completed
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
closure:
  status: completed
  closed_at: 2026-12-25T08:05:32.052Z
  target_base: dev
  target_base_commit: d517096d1394de6dc972bfc7bd3cf2e538514a2d
  task_receipts:
    import-specifier-identity:
      run_id: LS-017-import-specif-20261225022943-3271063-1
      node_cursor: root:import-specifier-identity.deliver
      gate_id: deliver
      worker_id: ls017-t1-deliver-2
      claim_revision: 2
      contract_revision: 1
      candidate_tree: bd07db3d48019849c82d0b368f74fac74dab72f7
      committed_oid: 33760696b0776ccd1dfa4ccd869cc29d8321616d
      accepted_at: 2026-12-25T07:14:23.354Z
      need_proofs:
        import-specifier-identity.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''tests/framework_manifests/dependency_discovery.rs'' relates to ''tests/framework_manifests/manifest_coordinates.rs'' (8 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/design_depth/universal.rs'' relates to ''crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs'' (7 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/framework_manifests/finite_operations/callable_imports.rs'' relates to ''tests/framework_manifests/manifest_coordinates.rs'' (7 shared commits/callees)'
            execution_digest_salt: index_generation=fc4c5147fbcb716246dda0456cbb6c2657672e49f42239f532eb7f4c66011c0e;live_files_digest=8e992914476b2d18e30d53d1e4630b7298673607ebf888728044621abf4f22ef
      rollup:
        verified_invariants:
          applicable:
          - 'INV-IMPORT-SPECIFIER-IDENTITY: `is_stdlib`, `import_provenance`, and `arch.unresolved_import` receive unquoted, angle-bracket-stripped raw specifiers as written in source.'
          - 'INV-IMPORT-PREFIX-SINGLE-OWNER: Package-prefix matching has one implementation shared by `provenance.rs` and `dependency_classification.rs`, and `normalize_external_symbol_segments` splits on `:`, `.`, `/`, and `\`.'
          verified: []
        review_summary: 'fix(lint): normalize workspace import coordinates via canonical prefix normalizer'
    runtime-import-phase:
      run_id: LS-017-import-specif-20261225022943-3271063-1
      node_cursor: root:runtime-import-phase.deliver
      gate_id: deliver
      worker_id: ls017-t2-deliver-1
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 712b4122afecf14582a220b3f7cdb1b4dd9b0224
      committed_oid: 67a2f522bd44ad4a199af99d29129c74dc327148
      accepted_at: 2026-12-25T03:49:58.123Z
      need_proofs:
        runtime-import-phase.build:
          check_results:
          - domain: lint
            check: lint
            passed: true
            summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
            diagnostics:
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/contracts.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/type_contract.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
            - '[xray.cochange] untouched sibling ''tests/core/arch_lint/registry_and_examples.rs'' relates to ''tests/core/arch_lint/complexity_and_rules.rs'' (10 shared commits/callees)'
            execution_digest_salt: index_generation=22f232821c5b3560b9a9bfbd326d104cd69a1466707a761337b6f6ca91c6d2ac;live_files_digest=d83eb1abd20faae69bbc82eda425b007a2a26428123f251334eddbca2804adbc
      rollup:
        verified_invariants:
          applicable:
          - 'INV-IMPORT-PHASE-PARITY: `cycles.scc` and default `forbid_cycles` evaluate import cycles over the exact same preloaded `runtime_import_edges` predicate.'
          verified: []
        review_summary: 'fix(lint): share runtime import edges so forbid_cycles ignores type-only and deferred imports'
  rollup:
    verified_invariants:
      applicable:
      - 'INV-IMPORT-SPECIFIER-IDENTITY: `is_stdlib`, `import_provenance`, and `arch.unresolved_import` receive unquoted, angle-bracket-stripped raw specifiers as written in source.'
      - 'INV-IMPORT-PREFIX-SINGLE-OWNER: Package-prefix matching has one implementation shared by `provenance.rs` and `dependency_classification.rs`, and `normalize_external_symbol_segments` splits on `:`, `.`, `/`, and `\`.'
      - 'INV-IMPORT-PHASE-PARITY: `cycles.scc` and default `forbid_cycles` evaluate import cycles over the exact same preloaded `runtime_import_edges` predicate.'
      verified: []
    decisions:
    - |-
      LS-017 Architectural Blueprint Decision:
      1. Wave-0 parallel split with strictly disjoint scopes: `import-specifier-identity` (max_net_loc=140) and `runtime-import-phase` (max_net_loc=110); zero protected_paths, zero SQLite schema bump, zero ADR edits (aligned with ADR 0001, ADR 0011, ADR 0016).
      2. `import-specifier-identity` (`INV-IMPORT-SPECIFIER-IDENTITY`, `INV-IMPORT-PREFIX-SINGLE-OWNER`):
         - `linker/resolution/imports.rs` derives an unquoted, angle-bracket-stripped raw specifier from `Reference.module` (fallback `r.expression`) for `classification_for_path` and `MissingIndexedImport` evidence, while keeping `ImportPath.namespace` strictly for workspace module lookup and `r.expression` untouched for coverage expression contracts (`tier2_parity`).
         - `db/lint/hygiene/unresolved_imports.rs` removes `type_syntax().separator` reconstruction and splits `head` across `.`, `/`, `:`, `\` (skipping empty leading segments for PHP `\Acme\...`).
         - `dependency_registry/provenance.rs` owns the single package-prefix matcher (splitting on `.`, `/`, `\`, `::` — not single `:` so `node:fs/nope` cannot match a `"node"` package), deletes the O(N) `package.replace('/', ".")` scan, and replaces the 2 duplicate loops in `profile/dependency_classification.rs` (3 loops -> 1 owner).
         - `c_family.rs::include_path` keeps `<...>` header identity slash-clean; `vocabularies.rs` guards `TsStdlib` against double `node:node:` stripping; `acdd-lint/src/architecture.rs::normalize_external_symbol_segments` adds `\` for PHP namespaces.
      3. `runtime-import-phase` (`INV-IMPORT-PHASE-PARITY`):
         - `db/traversal/cycles.rs` (always compiled, including `--no-default-features` without `lint` per ADR 0016) exposes `pub(in crate::db) fn runtime_import_edges(conn)` over `edge_occurrences` (`kind='imports'`, `src_n.kind NOT IN ('function','method')`, `confidence <> 'inferred'`, preserving test-edge compatibility for `include_tests: true` and mixed runtime+`TYPE_CHECKING` edges even when `edges` representative carries `inferred`).
         - Both `collect_cycle_components_filtered` (`cycles.scc`) and `db/lint/arch/mod.rs` (preloading once before rayon `par_iter()` onto `ArchGraph`, mirroring `InLoopIndex`) consume that single owner.
         - `db/lint/arch/cycles.rs` applies the runtime-import filter only to `EdgeKind::Imports` when `spec.confidences.is_empty()`; explicit `confidences:` disables both type-only and deferred-import filters; `is_default_edge_confidence` keeps `Inferred` intact for `calls` cycles and `forbid_dependency`.
      4. Doc & surface coordination: `import-specifier-identity` owns `docs/reference/languages.md`; `runtime-import-phase` owns `docs/reference/configuration.md` (documenting both `forbid_cycles` runtime-import semantics and the `\` separator in `external_symbols` to preserve disjoint Wave-0 scopes). Pre-handoff doc scan + `polish` run `./website/build.sh --check` to sync website copies.
    - |-
      Addendum to #3128 resolving review finding #3130:
      1. Amended `docs/milestones/LS-017-import-specifier-identity-and-runtime-phase.md` (`owners:` and `task: import-specifier-identity` `scope:`) and synced the active run to admit the 3 affected test files asserting dot-joined `MissingIndexedImport` `coverage_evidence.evidence`:
         - `tests/framework_manifests/dependency_discovery.rs:181-190` (`@vue.runtime-core` -> `@vue/runtime-core`, default features)
         - `tests/languages/proto.rs:214-232` (`google.protobuf.timestamp`, `google.protobuf.empty`, `custom.missing` -> `google/protobuf/timestamp.proto`, `google/protobuf/empty.proto`, `custom/missing.proto`, default features; dotted protobuf type refs stay dot-separated)
         - `tests/languages/profiles/popular.rs:181,194` (PHP `Missing.Library` -> `Missing\\Library`, Ruby `missing.library` -> `missing/library`, `--features lang-php,lang-ruby`; Java/C#/Kotlin/C/C++ assertions unchanged)
      2. Exhaustive audit of all 15 `LanguageProfile::is_stdlib` implementations confirmed ZERO production edits needed outside existing task scope: `proto.rs` already trims quotes into raw `.proto` paths in `extract_imports` and already accepts both `google/protobuf/*.proto` and `google.protobuf.*` in `is_stdlib`; `php.rs` preserves raw `\` and strips leading `\`; `ruby.rs` trims quotes into raw `/` and already splits on `/` in `is_stdlib`; remaining profiles use their native separators or delegate to JS/TS.
      3. Exhaustive sweep across `tests/` confirmed zero remaining dot-joined `MissingIndexedImport` assertions (`commonjs.rs:112` reads `external_aliases` via `item.symbol`, which stays unchanged; `baseline.rs`/`pre_refactor.json`, `platform_globals.rs`, `imports.rs`, `workspaces.rs`, `tier2_parity.rs`, `coverage_diagnostics.rs`, `registry_and_examples.rs`, `public_output.rs`, `template_origins.rs`, `manifest_freshness.rs` all verified unaffected). Wave-0 scopes remain 100% disjoint and `runtime-import-phase` is unchanged.
    deferred_findings:
    - 'Non-blocking test-coverage notes from arch_review (behaviour verified by probe on the candidate binary, so not rejected): (1) tests/framework_manifests/manifest_coordinates.rs raw_import_specifier_identity_and_precedence_matrix, row "workspace fs and stream modules win over stdlib", imports ./fs and ./stream. Relative imports cannot collide with the stdlib, so the row stays green if AC-1 workspace precedence breaks. Fix: import bare fs and stream from root-level fs.ts and stream/index.ts, and assert that the imports edge targets the workspace module; zero findings alone is also what the stdlib path returns. (2) tests/core/arch_lint/primitives_and_hygiene.rs external_symbols_prefix_matching_matrix checks only the matcher function; the blueprint named a persisted external_symbols rule seam, including lang-php. (3) raw_import_specifier has no row for empty or unmatched delimiters (<>, "", <foo), which the blueprint edge_cases listed.'
    - 'Non-blocking, impl_review passed. (1) tests/framework_manifests/manifest_coordinates.rs::raw_import_specifier_identity_and_precedence_matrix row "workspace fs and stream modules win over stdlib" imports ./fs and ./stream. Relative imports never reach stdlib classification, so the row does not exercise the bare fs/stream collision named by AC-1. Behavior verified live on the candidate: bare fs and stream resolve to root workspace modules (status resolved). Suggested: change those two specifiers in the existing row to bare fs and stream with root-level modules and assert resolution status, because 0 lint findings cannot distinguish workspace from stdlib. (2) Confirmed #3144: popular.rs:292 C line 6 fails identically on base cf429eb63 with the same features. It needs its own owner, and it hides the later cpp row.'
    - 'Non-blocking, from arch_review round 4 on tree bd07db3d. (1) A manifest nested below the workspace root still reports a PSR-4 namespace whose directory files declare no namespace: svc/composer.json with App\ => src/, svc/src/Legacy/Old.php without a namespace, `use App\Legacy;` gives 1 warning; the same layout at the workspace root gives 0. #3190 records nested mapped coordinates as already reported on base, so this is not attributed to the task; I did not run base myself. (2) unresolved_imports.rs splits a head segment with the same separator set in two places (definitions loop and head_of); one helper would serve both. Neither is a contract violation. The bare fs/stream row from #3154 (1) is now fixed.'
    - 'Non-blocking, from impl_review round 4 on tree bd07db3d. (1) Nested csproj: app/Acme.csproj (RootNamespace Acme), app/Models/U.cs with block-scoped `namespace Acme.Models`, `using Acme.Models;` in app/M.cs still reports arch.unresolved_import on the candidate. The mapped coordinate is workspace-rooted (app.Models), but import_provenance compares it with names relative to the manifest scope (Models.U), and the C# block-scoped namespace emits no namespace node, so no declared name helps. By code reading the base has the same mismatch, as #3190 states for nested manifests; I did not run an all-languages base binary. The root csproj case from #3190 is clean. Nested composer.json passes for namespaces the source declares (App\Models) and reports for undeclared ones (App\Legacy). (2) The nested composer.json behavior is proven by probe only; no matrix row covers it. (3) popular.rs:292 fails with all-languages on C# line 9 helper: Dynamic callbacks vs expected Shadowed binding. Its import row matches. Same symptom as #3144, which was confirmed on base for C, but I did not confirm the C# row on base. It hides later language rows.'
    - 'Non-blocking, from integration_review round 2 on tree bd07db3d. Under --features all-languages, two tests in the `languages` binary fail: tests/languages/profiles/popular.rs:292 (C# line 9 helper: Dynamic callbacks vs expected Shadowed binding) and tests/languages/profiles/call_site_facts.rs:522 (src/a.rs call_sites empty). Both fail with identical output on a rebuilt export of base d517096d1, so LS-017 did not cause them. This answers the open C# question in #3197. call_site_facts.rs:522 was not recorded on this board before. run_tests uses default features for tests, so it does not see either failure. The popular.rs failure also hides the later language rows in all-languages runs. Both need an owner outside LS-017.'
    review_summary: 'chore(LS-017): handoff raw import specifier identity and single runtime-import phase owner'
  metrics_summary:
    decisions_count: 2
    deferred_findings_count: 5
    failed_traces: 2
    passed_traces: 10
    task_receipts_count: 2
    tasks_cancelled: 0
    tasks_completed: 2
    tasks_total: 2
    total_claims: 27
    total_review_cycles: 2
    total_traces: 12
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
| [ADR 0011](../../adr/0011-language-linkers-and-framework-manifests.md) | Standard-library membership stays in generated language vocabularies (`TS_STDLIB`, `GO_STDLIB`); no framework pack entries for stdlib subpaths. |
| [ADR 0016](../../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | `runtime_import_edges` lives in `db/traversal/cycles.rs` so both `cycles.scc` (traversal) and `forbid_cycles` (`lint`) share one owner; `normalize_external_symbol_segments` stays in `acdd-lint`. |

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
target: Persist unquoted, angle-bracket-stripped raw import specifiers in MissingIndexedImport coverage evidence, unify manifest prefix lookup in one owner, add backslash splitting to normalize_external_symbol_segments for PHP, remove dot-restoration hacks in unresolved_imports.rs and c_family.rs, and verify Node, Go, C/C++, PHP, scoped npm, and external_symbols prefix matching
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
tags:
- default
invariants:
- 'INV-IMPORT-SPECIFIER-IDENTITY: `is_stdlib`, `import_provenance`, and `arch.unresolved_import` receive unquoted, angle-bracket-stripped raw specifiers as written in source.'
- 'INV-IMPORT-PREFIX-SINGLE-OWNER: Package-prefix matching has one implementation shared by `provenance.rs` and `dependency_classification.rs`, and `normalize_external_symbol_segments` splits on `:`, `.`, `/`, and `\`.'
acceptance_criteria:
- 'AC-1: GIVEN Node stdlib subpaths (`node:fs/promises`, `fs/promises`, `node:stream/web`, `node:test/reporters`, `node:sqlite`), Go stdlib (`net/http`, `encoding/json`, `database/sql`), and C/C++ headers (`<sys/types.h>`, `<arpa/inet.h>`), THEN all pass with 0 findings; GIVEN `node:fs/nope`, `fs/nope`, bare `sqlite`, `fs-extra/promises`, `@scope/pkg/subpath`, and Go `github.com/acme/missing/sub`, THEN each fails with the original `/` specifier; GIVEN workspace module collisions (`fs`, `stream`), THEN workspace precedence holds.'
- 'AC-2: GIVEN `external_symbols` rules matching slash (`@scope/pkg/subpath`, `node:fs/promises`), PHP backslash (`Acme\\Http\\Client`), and C/C++ (`sys/types.h`) packages, THEN prefix matching passes.'
- 'AC-4: GIVEN updated `docs/reference/languages.md`, WHEN `acdd docs check` runs, THEN it passes.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: raw-specifier-evidence
  title: Emit unquoted, angle-bracket-stripped Reference.module in imports.rs MissingIndexedImport evidence and delete separator reconstruction in unresolved_imports.rs
  status: completed
  evidence: 'Candidate 3dcd48ac: linker/resolution/imports.rs raw_import_specifier strips quotes/angle brackets and feeds MissingIndexedImport evidence and dependency classification; hygiene/unresolved_imports.rs separator reconstruction deleted. impl_review and arch_review passed.'
- subtask_ref: single-prefix-matcher-and-c-php
  title: Unify manifest prefix matching between provenance.rs and dependency_classification.rs, add backslash splitting in architecture.rs, and keep C/C++ header lookup slash-clean
  status: completed
  evidence: 'Candidate 3dcd48ac: provenance.rs find_package_prefix is the one matcher, used by module_origin and dependency_classification.rs; architecture.rs normalize_external_symbol_segments splits on backslash; c_family.rs include_path keeps slashes in system headers. impl_review and arch_review passed.'
- subtask_ref: specifier-identity-corpus
  title: Add linker corpus, manifest_coordinates updates, arch_lint external_symbols slash/PHP/C test, Go/C feature tests, and lint eval examples
  status: completed
  evidence: 'Candidate 3dcd48ac: raw_import_specifier_identity_and_precedence_matrix (Node, Go, C) placed in tests/framework_manifests/manifest_coordinates.rs, not tests/linker/; external_symbols_prefix_matching_matrix covers slash/PHP/C at matcher level; lint examples and proto/popular/dependency_discovery expectations updated. Non-blocking coverage gaps remain deferred in blackboard #3154 and #3157 (bare fs/stream collision row, persisted external_symbols rule seam, empty/unmatched delimiters).'
receipt:
  run_id: LS-017-import-specif-20261225022943-3271063-1
  node_cursor: root:import-specifier-identity.deliver
  gate_id: deliver
  worker_id: ls017-t1-deliver-2
  claim_revision: 2
  contract_revision: 1
  candidate_tree: bd07db3d48019849c82d0b368f74fac74dab72f7
  committed_oid: 33760696b0776ccd1dfa4ccd869cc29d8321616d
  accepted_at: 2026-12-25T07:14:23.354Z
  need_proofs:
    import-specifier-identity.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''tests/framework_manifests/dependency_discovery.rs'' relates to ''tests/framework_manifests/manifest_coordinates.rs'' (8 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/design_depth/universal.rs'' relates to ''crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs'' (7 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/framework_manifests/finite_operations/callable_imports.rs'' relates to ''tests/framework_manifests/manifest_coordinates.rs'' (7 shared commits/callees)'
        execution_digest_salt: index_generation=fc4c5147fbcb716246dda0456cbb6c2657672e49f42239f532eb7f4c66011c0e;live_files_digest=8e992914476b2d18e30d53d1e4630b7298673607ebf888728044621abf4f22ef
  rollup:
    verified_invariants:
      applicable:
      - 'INV-IMPORT-SPECIFIER-IDENTITY: `is_stdlib`, `import_provenance`, and `arch.unresolved_import` receive unquoted, angle-bracket-stripped raw specifiers as written in source.'
      - 'INV-IMPORT-PREFIX-SINGLE-OWNER: Package-prefix matching has one implementation shared by `provenance.rs` and `dependency_classification.rs`, and `normalize_external_symbol_segments` splits on `:`, `.`, `/`, and `\`.'
      verified: []
    review_summary: 'fix(lint): normalize workspace import coordinates via canonical prefix normalizer'
```

- **Wave**: `0` | **Budget**: `~80` net production LOC (expected near-zero net after deleting duplicate prefix code and separator restoration).
- **Edge cases**: `node:`-only Node builtins (`node:test`, `node:test/reporters`, `node:sqlite`, `node:sea`) -> valid with `node:`, undeclared without `node:`; unknown subpath `node:fs/nope` -> reported; workspace module named `fs` or `stream` -> workspace precedence wins; C/C++ `<sys/types.h>` -> normalized identity `sys/types.h` (no `<`/`>`); PHP `use Acme\Http\Client;` -> matches `external_symbols` prefixes on `\` segments; relative TS imports (`./foo/bar`) stay workspace-resolved and never hit `MissingIndexedImport` unless missing; Deno/Bun specifiers unchanged.
- **Mutation to catch**: relaxing `is_stdlib` to accept any `node:*` or first-segment match; keeping `type_syntax().separator` restoration; leaking `<`/`>` in C/C++ header identity; dropping `\` splitting for PHP `external_symbols`.

### task: runtime-import-phase

```yaml
task_ref: runtime-import-phase
target: 'Share one runtime_import_edges owner in db/traversal/cycles.rs between cycles.scc and declarative kind: forbid_cycles (preloaded before rayon evaluation in db/lint/arch/mod.rs) so proven type-only and function-local deferred imports are excluded by default while mixed edges and explicit confidences overrides stay enforced'
scope:
- crates/acdd-index/src/db/traversal/cycles.rs
- crates/acdd-index/src/db/lint/arch/mod.rs
- crates/acdd-index/src/db/lint/arch/edges.rs
- crates/acdd-index/src/db/lint/arch/cycles.rs
- crates/acdd-index/src/db/lint/catalog/rules.rs
- tests/core/arch_lint/complexity_and_rules.rs
- docs/reference/configuration.md
tags:
- default
invariants:
- 'INV-IMPORT-PHASE-PARITY: `cycles.scc` and default `forbid_cycles` evaluate import cycles over the exact same preloaded `runtime_import_edges` predicate.'
acceptance_criteria:
- 'AC-3: GIVEN Python `if TYPE_CHECKING:` (`overlay.py -> spec.py -> blocks.py -> overlay.py`), TypeScript `import type`, and Python function-local deferred import cycles, WHEN default `forbid_cycles` (`edge_kinds: [imports]`) runs, THEN it reports 0 findings; GIVEN a runtime cycle, a mixed runtime + `TYPE_CHECKING` edge, a class-body import, or explicit `confidences: [exact, inferred]` (which disables both type-only and deferred filters), THEN the cycle is reported.'
- 'AC-4: GIVEN updated `docs/reference/configuration.md`, WHEN `acdd docs check` runs, THEN it passes.'
contract_revision: 1
status: completed
subtasks:
- subtask_ref: shared-runtime-import-owner
  title: Extract shared runtime_import_edges loader in db/traversal/cycles.rs, preload it in db/lint/arch/mod.rs, and consume it in db/lint/arch/cycles.rs
  status: completed
  evidence: 'Candidate 712b4122afecf14582a220b3f7cdb1b4dd9b0224: runtime_import_edges in db/traversal/cycles.rs is consumed by cycles.scc and preloaded in db/lint/arch/mod.rs for forbid_cycles. Accepted by impl_review and arch_review. Recorded by ls017-t2-deliver-1.'
- subtask_ref: import-phase-parity-tests-and-docs
  title: Add arch_lint contract tests (TYPE_CHECKING, import type, deferred local, class-body, mixed edge, explicit confidences) and update configuration.md
  status: completed
  evidence: 'Candidate 712b4122afecf14582a220b3f7cdb1b4dd9b0224: runtime_import_phase_parity_between_cycles_scc_and_forbid_cycles_matrix passes; cargo test --test core -- arch_lint cycle: 47 passed, 0 failed; acdd docs check passes. Run by ls017-t2-deliver-1 because the build gate filter matched 0 core tests.'
receipt:
  run_id: LS-017-import-specif-20261225022943-3271063-1
  node_cursor: root:runtime-import-phase.deliver
  gate_id: deliver
  worker_id: ls017-t2-deliver-1
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 712b4122afecf14582a220b3f7cdb1b4dd9b0224
  committed_oid: 67a2f522bd44ad4a199af99d29129c74dc327148
  accepted_at: 2026-12-25T03:49:58.123Z
  need_proofs:
    runtime-import-phase.build:
      check_results:
      - domain: lint
        check: lint
        passed: true
        summary: lint.lint passed (0 warning(s), 110 rule(s) evaluated)
        diagnostics:
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/contracts.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''crates/acdd-index/src/db/lint/arch/type_contract.rs'' relates to ''crates/acdd-index/src/db/lint/arch/edges.rs'' (13 shared commits/callees)'
        - '[xray.cochange] untouched sibling ''tests/core/arch_lint/registry_and_examples.rs'' relates to ''tests/core/arch_lint/complexity_and_rules.rs'' (10 shared commits/callees)'
        execution_digest_salt: index_generation=22f232821c5b3560b9a9bfbd326d104cd69a1466707a761337b6f6ca91c6d2ac;live_files_digest=d83eb1abd20faae69bbc82eda425b007a2a26428123f251334eddbca2804adbc
  rollup:
    verified_invariants:
      applicable:
      - 'INV-IMPORT-PHASE-PARITY: `cycles.scc` and default `forbid_cycles` evaluate import cycles over the exact same preloaded `runtime_import_edges` predicate.'
      verified: []
    review_summary: 'fix(lint): share runtime import edges so forbid_cycles ignores type-only and deferred imports'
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
