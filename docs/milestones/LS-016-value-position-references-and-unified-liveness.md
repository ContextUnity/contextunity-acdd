---
id: LS-016-value-position-references-and-unified-liveness
title: "Declarative value-position references and a single typed liveness graph"
spec: contract
status: planned
depends_on:
  - LS-015-polyglot-value-flow-coverage-span-and-web-linking
  - LN-010-shape-based-error-and-assertion-integrity
guidance:
  hitl: pro
owners:
  - crates/acdd-index/src/models/types/reference.rs
  - crates/acdd-index/src/typed_facts/binary.rs
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/profile/language_profile.rs
  - crates/acdd-index/src/languages/types/
  - crates/acdd-index/src/languages/programming/
  - crates/acdd-index/src/linker/resolution/
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/analyze/score/collect.rs
  - crates/acdd-index/src/db/lint/mod.rs
  - crates/acdd-index/src/db/lint/registry.rs
  - crates/acdd-index/src/db/lint/types/mod.rs
  - crates/acdd-index/src/db/lint/hygiene/
  - crates/acdd-index/src/db/lint/catalog/embedded_examples.rs
  - crates/acdd-index/src/db/lint/edit_pulse/rules.rs
  - crates/acdd-index/src/db/lint/docs_lint.rs
  - tests/languages/
  - tests/linker/value_flow.rs
  - tests/query_context/
  - docs/reference/languages.md
  - docs/reference/mcp-tools.md
  - ROADMAP.md
  - docs/milestones/LS-016-value-position-references-and-unified-liveness.md
invariants:
  - 'INV-VALUE-POSITION-SINGLE-FACT: A callable named in a value position (container literal, assignment, class field, return/export expression, branch/fallback expression, or call argument) is extracted by one declarative AST walker from `ValuePositionSyntax` and resolved by the linker via `ReceiverHint::ValuePosition` (binary tag 16). Traversal never resolves symbol names from `ValueFlowFacts` or per-language side channels.'
  - 'INV-VALUE-POSITION-PROVEN-TARGET: A value-position candidate emits an edge only when its expression resolves to one indexed declaration through existing identifier resolution. Member keys, literals, shadowed locals, and non-declaration data identifiers emit neither an edge nor an `unresolved` coverage row.'
  - 'INV-LIVENESS-SINGLE-GRAPH: `dead_tails`, `unused_public_api`, `syntax.test_without_production_path`, `syntax.special_case`, `docs.invariant_without_test_reach`, and `score/collect.rs` consume one cached `Liveness` graph (stored in `LintIndexData`, built once per lint pass) over all declarations with edge strength `Proven | Possible`, edge-kind provenance, and typed `RootReason` values.'
  - 'INV-DATA-OWNER-FAIL-OPEN: A non-callable top-level container or data declaration is treated as dead only when `LanguageProfile::tracks_data_container_reads(&self) -> bool` (default `false`) is `true`; otherwise it stays live so unreachable-container pruning never creates false positives. A container literal inside a callable is owned by that enclosing callable (not a separate fail-open data root), so `dead() { return { fn }; }` keeps both `dead` and `fn` unreachable.'
acceptance_criteria:
  - 'AC-1: GIVEN TS/JS modules naming functions in object literals (shorthand, property value, nested, spread, `Object.freeze`), array literals, `new Map`/`Set` literal arguments, assignments (`export const alias = fn`, `window.Foo = { fn }`), class fields (`handler = fn`), `return { fn }`, `export default { fn }`, and branches (`cond ? fnA : fnB`, `opt ?? fn`), AND Python modules naming functions in nested/local `dict`/`list`/`tuple`/`set` literals, `{**inner}`/`[*handlers]` unpackings, and `boolean_operator`/`conditional_expression` (`clock or _utc_now`, `fn1 if cond else fn2`), AND Rust modules naming functions in `struct_expression`, `array_expression`, and `tuple_expression` dispatch tables, WHEN the index is built, THEN each callable has a real `references` edge (or `possible_calls` for call arguments) from its owning declaration visible to `code_map_impact`, `code_map_explain`, `prove_removal`, and `dead_tails`, AND non-declaration data identifiers, member keys, and shadowed locals emit 0 edges and 0 `unresolved` coverage rows. Proof: language corpus tests.'
  - 'AC-2: GIVEN the unified `Liveness` graph cached on `LintIndexData`, WHEN a callable is referenced only by an unreachable function (for example `function dead() { return { fn }; }`), THEN `dead_tails.unreachable` reports both `dead` and `fn`; WHEN a callable is referenced by a reachable owner or a fail-open top-level data owner (`INV-DATA-OWNER-FAIL-OPEN`), THEN `fn` is live; WHEN `unused_public_api`, `syntax.test_without_production_path`, `syntax.special_case`, `docs.invariant_without_test_reach`, and `score/collect.rs` run, THEN all read the single `Liveness` graph (built once per lint pass across forked lanes) with their exact existing contracts (`Export` filtered in `unused_public_api`; single-seed per-test closure filtered to `Calls | References` with `Possible` -> unknown in `production_paths` and `syntax.special_case`). Proof: liveness and consumer parity tests.'
  - 'AC-3: GIVEN the remaining language profiles (Go, Java, Kotlin, C#, PHP, Ruby, C, C++), WHEN their `ValuePositionSyntax` tables are populated, THEN callables placed in their container/assignment/branch/argument positions emit proven `references` / `possible_calls` edges with 0 `unresolved` coverage noise and 0 language-specific walker code. Proof: multi-language corpus tests.'
  - 'AC-4: GIVEN cold build and delta build on the same final sources (adding then removing a value-position reference), WHEN both run, THEN they produce identical edges and liveness results. Proof: existing cold/delta equality seam.'
  - 'AC-5: GIVEN the delivered behavior, WHEN `acdd docs check`, `acdd validate`, and `acdd lint --categories all` run on this repository, THEN all pass with 0 findings and `docs/reference/languages.md` documents the unified value-position model. Proof: verification gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LS-016: Declarative value-position references and a single typed liveness graph

Audit across four production repositories (`contextunity-erp`, `grid-view-spec`, `traverse-pim`, `contextunity`) showed that "a callable is named as a value" currently has four incompatible encodings and three diverging reachability engines:

1. **Fragmented value-position extraction**:
   - Python `value_references.rs` emits `ReferenceKind::Reads` only for flat top-level `dict`/`list`/`tuple` assignments outside functions, missing nested containers, `set`, unpackings, function-local containers, `boolean_operator` (`clock or _utc_now`), and `conditional_expression`.
   - Rust `callable_args.rs` and TS `callable_arguments` emit `calls` + `ReceiverHint::CallableArg`, missing Rust `array_expression`/`tuple_expression` and TS object/array/spread/branch positions.
   - TS `value_flow` records `ValueExpr::Alias` / `Object` / `Call` for assignments and class fields, which ONLY `dead_tails/graph.rs` (`wire_value_expr_callbacks` / `wire_path_facts`) reads as a second, file-local shadow linker invisible to `code_map_impact`, `code_map_explain`, `prove_removal`, and `unused_public_api`.
   - Go, Java, Kotlin, C#, PHP, Ruby, C, and C++ have no value-position extraction at all.
2. **Fragmented liveness & unconditional reference rooting**:
   - `dead_tails/graph.rs` tracks only `Function | Method` as candidates and inserts EVERY production `EdgeKind::References` target into `non_test_ref_targets` -> `roots`, AND every non-callable production edge target into `non_callable_prod_targets` -> `roots` (so a reference inside a dead function or an unreachable container falsely roots its target).
   - `roots: HashSet<i64>` drops the reason a node is rooted, forcing `unused_public_api` to rebuild its own evidence graph and reload the graph a second time in the same lint pass (because `LintIndexData` does not cache a shared `Liveness` across forked lanes in `db/lint/registry.rs`), while `production_paths.rs` (`ReachGraph`, consumed by both `syntax.test_without_production_path` and `syntax.special_case`) and `dead_tails::test_reachable_hashes` compute test reachability independently and disagree.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0011](../adr/0011-language-linkers-and-framework-manifests.md) | Language syntax belongs in `SyntaxGrammarSpec` and language profiles; framework packs carry no entry for language syntax. |
| [ADR 0016](../adr/0016-subsystem-boundaries-lint-contract-crate-and-compile-time-features.md) | `db/traversal/` compiles without the `lint` feature; the unified `Liveness` graph lives in `db/traversal/`, and `db/lint/` + `db/analyze/score/` consumers read it. |
| [LN-010](archive/LN-010-shape-based-error-and-assertion-integrity.md) | Runs before `LS-016` so grammar files and `db/lint/hygiene/` have linear edits. |
| [LN-009](LN-009-framework-convention-facts-for-lint-rules.md) | Builds `CallableRole`, `ClassAncestry`, and framework-pack `RootReason::FrameworkInvoked` / `RootReason::PublicSurface` directly on top of LS-016's `Liveness` graph. |

This milestone changes no ADR text and requires no SQLite schema version bump (renaming `ReceiverHint::CallableArg` -> `ValuePosition` preserves binary discriminant `16` in `typed_facts/binary.rs`).

## Design decision

1. **Declarative `ValuePositionSyntax` in `SyntaxGrammarSpec`**: Each language profile declares its container node kinds, pair value field, shorthand/spread kinds, transparent expression wrappers (`ternary`, `??`, `or`, `if-else`, `as`, `Object.freeze`, parens), and binding/field/return value slots. One generic walker in `ast/` extracts value-position candidates with zero language-kind hardcoding.
2. **Replace `CallableArg` with `ReceiverHint::ValuePosition` (binary tag `16`) and explicitly account for every retired `wire_path_facts` branch**:
   - In `linker/resolution/value_flow_phase/mod.rs`, `kind == "calls"` + `ValuePosition` emits `EdgeKind::PossibleCalls`, while `kind == "references"` + `ValuePosition` emits `EdgeKind::References`. Unresolved candidates emit no coverage row.
   - Branch-by-branch disposition of `dead_tails/graph.rs`:
     - `ValueExpr::Alias` and `ValueExpr::Object` member wiring in `wire_value_expr_callbacks` -> **deleted** (replaced by indexed `references` edges from `ValuePositionSyntax`).
     - `ValueExpr::Call` callee/receiver fallback in `wire_value_expr_callbacks` -> **deleted** (call targets and call-argument callbacks are emitted by call extraction + `ValuePositionSyntax`; verify zero regression in corpus tests before deleting).
     - `References` / `Reads` name-based wiring in `wire_path_facts` (lines 586–591) -> **deleted** (replaced by indexed `references` edges; Python's dynamic `importlib` loader path stays intact).
     - `ENTRYPOINT_BASE` seeding in `wire_path_facts` (lines 567–576) -> **retained** as `RootReason::Entrypoint` in `Liveness` (never deleted).
     - Delete `CallableArg`, non-dynamic `ReferenceKind::Reads`, and `extract_struct_expression_calls` value walk.
3. **Single cached `Liveness` graph in `db/traversal/`**:
   - Nodes span all declarations (findings still filter to callables). Edges carry strength `Proven | Possible` and edge-kind category (`Calls | References | Contains | Other`) so consumers can query either full liveness or a single-seed per-test closure restricted to `Calls | References` (exact parity for `production_paths.rs` and `syntax.special_case`).
   - Roots carry typed `RootReason` (`Entrypoint`, `Export`, `PublicSurface`, `ContractMember`, `FrameworkInvoked`, `DynamicLoad`, `PlannedSeam`, `UnresolvedReceiver`).
   - Add `fn tracks_data_container_reads(&self) -> bool { false }` to `LanguageProfile` (`crates/acdd-index/src/languages/profile/language_profile.rs`) to govern `INV-DATA-OWNER-FAIL-OPEN`. Container literals inside a callable attach their `references` edges to the enclosing callable (no standalone fail-open data node), so `dead() { return { fn }; }` leaves both `dead` and `fn` unreachable.
   - Cache the shared `Arc<Liveness>` on `LintIndexData` (`db/lint/types/mod.rs`, shared across `index.fork()` lanes in `db/lint/registry.rs`) so `dead_tails`, `unused_public_api`, `production_paths`, `syntax.special_case`, `docs_lint`, and `score/collect.rs` build the graph once per lint pass.

Rejected alternatives:

- Write separate ad-hoc container walkers in TypeScript, Python, and Rust while leaving `wire_path_facts` in `dead_tails`: stacks a fifth encoding and leaves 8 other languages broken.
- Drop `non_test_ref_targets` without unifying non-callable nodes in `Liveness`: targets still become roots through `non_callable_prod_targets` and `compute_prod_live` cannot traverse through data nodes.
- Keep `dead_tails`, `unused_public_api`, and `production_paths` on three separate graph loaders: duplicates memory/CPU and causes recurring drift.

## Non-goals

- Dynamic computed access (`Api[name]()`) and reflective registration (`Object.assign`).
- Framework conventions, `CallableRole`, and `ClassAncestry` ([LN-009](LN-009-framework-convention-facts-for-lint-rules.md)).
- Import specifier identity and `forbid_cycles` parity ([LS-017](archive/LS-017-import-specifier-identity-and-runtime-phase.md)).
- Shape-based error handlers and test assertions ([LN-010](archive/LN-010-shape-based-error-and-assertion-integrity.md)).
- Structural subtyping for Python `typing.Protocol` / TypeScript `interface` ([LS-018](LS-018-structural-interface-and-protocol-satisfaction.md)).

## Tasks in this milestone

Tasks run in sequence: Task 1 establishes the single extraction/linking fact, Task 2 builds the unified `Liveness` graph, Task 3 migrates all reach consumers and caches one `Liveness` per lint pass, and Task 4 populates `ValuePositionSyntax` for the remaining languages.

### task: value-position-fact

```yaml
task_ref: value-position-fact
target: "Add declarative ValuePositionSyntax to SyntaxGrammarSpec and one generic AST walker, replace ReceiverHint::CallableArg with ValuePosition (preserving binary tag 16) in value_flow_phase, wire TS/JS, Python, and Rust profiles, and delete the shadow value-callback linker in dead_tails while retaining ENTRYPOINT_BASE seeding"
contract_revision: 3
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/models/types/reference.rs
  - crates/acdd-index/src/typed_facts/binary.rs
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/types/
  - crates/acdd-index/src/languages/programming/typescript/
  - crates/acdd-index/src/languages/programming/python/
  - crates/acdd-index/src/languages/programming/rust/
  - crates/acdd-index/src/linker/resolution/
  - crates/acdd-index/src/db/traversal/dead_tails/
  - tests/languages/
  - tests/linker/value_flow.rs
  - tests/query_context/
  - docs/reference/languages.md
invariants:
  - 'INV-VALUE-POSITION-SINGLE-FACT: One generic AST walker and `ReceiverHint::ValuePosition` replace `CallableArg`, non-dynamic `Reads`, `extract_struct_expression_calls` value walk, `wire_value_expr_callbacks`, and value-name wiring in `wire_path_facts` (while `ENTRYPOINT_BASE` root seeding stays intact).'
  - 'INV-VALUE-POSITION-PROVEN-TARGET: Non-declaration data identifiers, member keys, literals, and shadowed locals emit 0 edges and 0 `unresolved` coverage rows.'
acceptance_criteria:
  - 'AC-1: GIVEN the TS/JS, Python, and Rust corpus covering object/array/dict/list/tuple/set literals, nested and spread/unpacking forms, `Object.freeze`, `new Map`/`Set`, assignments, class fields, returns/exports, `cond ? a : b`, `opt ?? fn`, `clock or _utc_now`, `fn1 if cond else fn2`, and Rust struct/array/tuple dispatch tables, WHEN indexed, THEN each callable has a real `references` edge from its owner (and `possible_calls` for call arguments), AND member keys, shadowed locals, and plain data variables emit 0 edges and 0 `unresolved` coverage rows.'
  - 'AC-4: GIVEN cold and delta builds after adding and removing a value-position reference, THEN both produce identical edges.'
status: planned
subtasks:
  - subtask_ref: declarative-value-position-spec
    title: "Add ValuePositionSyntax to SyntaxGrammarSpec and implement the single generic AST walker in ast/"
  - subtask_ref: value-position-linker-hint
    title: "Rename CallableArg to ValuePosition (tag 16) and handle References + PossibleCalls with zero unresolved coverage noise in phase_value_flow"
  - subtask_ref: ts-python-rust-tables-and-cleanup
    title: "Populate ValuePositionSyntax for TS/JS, Python, and Rust and delete wire_value_expr_callbacks and non-dynamic Reads/References value wiring (keeping ENTRYPOINT_BASE seeding)"
  - subtask_ref: value-position-corpus
    title: "Add TS/JS (.ts/.tsx/.js/.mjs/.jsx), Python, and Rust positive/negative/shadowed corpus tests and cold/delta parity checks"
```

- **Wave**: `0` | **Budget**: `~260` net production LOC (net after deleting shadow wiring). Escalate on `acdd_blackboard` before exceeding `~360`.
- **Reference pattern**: `CallSyntax` / `SyntaxGrammarSpec` declarative tables (ADR 0017) and `ReceiverHint::CallableArg` zero-noise handling in `value_flow_phase/mod.rs`.
- **Edge cases**: TS `{ fn: "label" }` / `{ fn: other }` -> no edge to `fn`; TS local variable shadowing module function in `{ fn }` -> no edge; Python `a or b` where both are local variables -> 0 unresolved coverage; Python dynamic file loader (`importlib.util.spec_from_file_location`) stays intact; Rust `const`/`static` array/tuple of fn pointers -> edge from enclosing owner; spread `{ ...inner }` where `inner` is a local object -> connects reachability through `inner` or same-scope object binding without inventing edges across unresolved modules; `ENTRYPOINT_BASE` nodes stay rooted.
- **Mutation to catch**: matching member/dict keys instead of values; emitting `unresolved` coverage for plain data identifiers; accidentally deleting `ENTRYPOINT_BASE` seeding from `wire_path_facts`; keeping `wire_value_expr_callbacks` alive instead of real edges.

### task: single-liveness-graph

```yaml
task_ref: single-liveness-graph
target: "Consolidate dead_tails traversal into a single Liveness graph over all declarations with Proven|Possible edge strength, edge-kind provenance, single-seed filtered reachability queries, typed RootReason values, and LanguageProfile::tracks_data_container_reads (INV-DATA-OWNER-FAIL-OPEN)"
contract_revision: 1
depends_on:
  - value-position-fact
tags:
  - default
scope:
  - crates/acdd-index/src/languages/profile/language_profile.rs
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/analyze/score/collect.rs
  - tests/query_context/
invariants:
  - 'INV-LIVENESS-SINGLE-GRAPH: Prod, test, and single-seed filtered reachability share one `Liveness` graph over all declarations with typed `RootReason` values, edge-kind provenance, and `Proven | Possible` edge strength.'
  - 'INV-DATA-OWNER-FAIL-OPEN: A top-level non-callable container or data declaration remains live unless `LanguageProfile::tracks_data_container_reads()` returns `true` (default `false`); container literals inside a callable inherit the enclosing callable owner.'
acceptance_criteria:
  - 'AC-2: GIVEN a callable referenced only inside an unreachable function `dead() { return { fn }; }`, WHEN `dead_tails` runs, THEN both `dead` and `fn` are reported unreachable; GIVEN a callable referenced by a reachable function or a fail-open top-level data owner, THEN `fn` is live; GIVEN single-seed per-test traversal restricted to `Calls | References`, THEN it matches `ReachGraph` semantics; GIVEN every existing `dead_tails` contract test and `score/collect.rs`, THEN all pass.'
status: planned
subtasks:
  - subtask_ref: typed-liveness-model
    title: "Add LanguageProfile::tracks_data_container_reads (default false) and introduce Liveness graph with all-declaration vertices, Proven|Possible + edge-kind edges, single-seed filtered query, and typed RootReason"
  - subtask_ref: owner-flow-and-fail-open
    title: "Replace unconditional non_test_ref_targets / non_callable_prod_targets rooting with owner reachability and INV-DATA-OWNER-FAIL-OPEN, updating score/collect.rs if signature changes"
  - subtask_ref: liveness-seam-tests
    title: "Add unit/integration tests for unreachable-owner references, fail-open top-level containers, single-seed edge-filtered reachability, RootReason classification, and prod/test parity"
```

- **Wave**: `1` | **Budget**: `~190` net production LOC. Escalate before `~290`.
- **Edge cases**: module-level exports and decorators stay rooted (`RootReason::Export` / `Entrypoint`); `UnresolvedReceiver` becomes an explicit `RootReason` (behavior preserved while making it observable); nested closures and container literals inside a callable attach to that enclosing callable (NOT fail-open top-level roots); top-level non-callable `object` / `constant` with `tracks_data_container_reads() == false` stays live (`INV-DATA-OWNER-FAIL-OPEN`).
- **Mutation to catch**: unconditionally adding every prod `References` target to `roots`; failing to traverse through non-callable declarations in `compute_prod_live`; flagging a callable held by a live registry object when `tracks_data_container_reads()` is `false`; treating a container literal inside `dead()` as a fail-open root.

### task: reach-consumers

```yaml
task_ref: reach-consumers
target: "Cache one shared Liveness graph on LintIndexData across forked lint lanes, migrate dead_tails, unused_public_api, syntax.test_without_production_path, syntax.special_case, docs.invariant_without_test_reach, and score/collect.rs to read it once per lint pass, and fold dynamic_loader_spellings into production_paths unknown_call_sites (#3229)"
contract_revision: 3
depends_on:
  - single-liveness-graph
tags:
  - default
scope:
  - crates/acdd-index/src/db/traversal/
  - crates/acdd-index/src/db/analyze/score/collect.rs
  - crates/acdd-index/src/db/lint/mod.rs
  - crates/acdd-index/src/db/lint/registry.rs
  - crates/acdd-index/src/db/lint/types/mod.rs
  - crates/acdd-index/src/db/lint/hygiene/
  - crates/acdd-index/src/db/lint/catalog/embedded_examples.rs
  - crates/acdd-index/src/db/lint/edit_pulse/rules.rs
  - crates/acdd-index/src/db/lint/docs_lint.rs
  - tests/query_context/
  - docs/reference/mcp-tools.md
invariants:
  - 'INV-LIVENESS-SINGLE-GRAPH: `dead_tails`, `unused_public_api`, `production_paths` (`test_without_production_path` + `syntax.special_case`), `docs_lint`, and `score/collect.rs` share one cached `Liveness` graph on `LintIndexData` built once per lint pass.'
acceptance_criteria:
  - 'AC-2: GIVEN `unused_public_api`, `syntax.test_without_production_path`, `syntax.special_case`, `docs.invariant_without_test_reach`, and `score/collect.rs` fixtures (including staged/diverged checks, single-seed `Calls | References` filtering, `Possible` -> unknown, and `Export` filtering), WHEN lint runs, THEN `Liveness` is built once across forked lanes and all consumer seam tests and this repository 0-finding baseline pass.'
status: planned
subtasks:
  - subtask_ref: lint-index-liveness-cache
    title: "Cache Arc<Liveness> in LintIndexData (shared across index.fork() lanes in registry.rs) and route dead_tails and score/collect.rs through it"
  - subtask_ref: unused-public-api-on-liveness
    title: "Consume cached Liveness (filtering Export root reason) in unused_public_api without reloading the graph"
  - subtask_ref: production-paths-special-case-and-docs
    title: "Consume Liveness single-seed Calls|References reach (mapping Possible to unknown and keeping staged/unresolved-site checks) in production_paths.rs (test_without_production_path + syntax.special_case) and docs_lint.rs"
  - subtask_ref: reach-consumer-parity-tests
    title: "Verify single-load caching and all existing unused_public_api, production_paths, syntax.special_case, score, and docs_lint seam tests pass"
```

- **Wave**: `2` | **Budget**: `<= 60` net production LOC (expected net deletion). Escalate before `~160`.
- **Edge cases**: `production_paths.rs` and `syntax.special_case` must query single-seed closures per test over `Calls | References` only (never leaking `Contains` / `Implements` / other edges into per-test reach) and keep `staged_diverged`, `unresolved_call_sites`, `CallSitesTruncated`/`CallSitesUnrecorded`, and `Possible` -> `unknown` fail-open semantics; `unused_public_api` must not treat `RootReason::Export` as a production caller; `LintIndexData::fork()` must share the `OnceLock<Arc<Liveness>>` across rayon lanes so only one build occurs per lint pass.
- **Mutation to catch**: dropping `Export` filtering in `unused_public_api`; treating `Possible` edges as proven production reach in `test_without_production_path` or `syntax.special_case`; cloning a fresh unpopulated `OnceLock` in `index.fork()` so `Liveness` rebuilds per lane.

### task: value-position-remaining-languages

```yaml
task_ref: value-position-remaining-languages
target: "Populate declarative ValuePositionSyntax tables for Go, Java, Kotlin, C#, PHP, Ruby, C, and C++ so container, assignment, branch, and argument callable values work uniformly across all programming languages, and document the model in docs/reference/languages.md"
contract_revision: 2
depends_on:
  - value-position-fact
tags:
  - default
scope:
  - crates/acdd-index/src/languages/programming/
  - tests/languages/
  - docs/reference/languages.md
invariants:
  - 'INV-VALUE-POSITION-SINGLE-FACT: Remaining language profiles declare `ValuePositionSyntax` data only, with zero bespoke per-language walker code.'
acceptance_criteria:
  - 'AC-3: GIVEN fixtures in Go, Java, Kotlin, C#, PHP, Ruby, C, and C++ placing functions in map/slice/array/struct/table literals, assignments, ternary/conditional branches, or call arguments, WHEN indexed, THEN each callable gets a proven edge with 0 `unresolved` coverage rows.'
  - 'AC-5: GIVEN updated `docs/reference/languages.md`, WHEN `acdd docs check` and `acdd validate` run, THEN they pass.'
status: planned
subtasks:
  - subtask_ref: remaining-language-tables
    title: "Declare ValuePositionSyntax tables in Go, Java, Kotlin, C#, PHP, Ruby, C, and C++ profiles"
  - subtask_ref: polyglot-value-position-corpus-and-docs
    title: "Add polyglot corpus tests (respecting compile-time lang-* feature flags) and document ValuePositionSyntax in docs/reference/languages.md"
```

- **Wave**: `3` | **Budget**: `~140` net production LOC (pure declarative tables).
- **Edge cases**: compile-time feature gates (`--no-default-features --features lang-go` etc.); C/C++ function pointers in struct initializers and arrays (`handler_t ops[] = { handle_a }`); Go composite literals (`map[string]func(){"a": fn}`); Java/Kotlin/C# method references where grammar emits simple identifiers or member paths.
- **Mutation to catch**: adding language-specific branches to `ast/` instead of profile tables; emitting `unresolved` rows for non-callable literal values.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, plus `cargo test --workspace --all-targets` and feature-cell checks (`lang-go`, `no-lint`). Compare `dead_tails.unreachable` finding lists (not only totals) on pinned commits of `grid-view-spec` and `traverse-pim` before and after.

## Risks

| Risk | Control |
|---|---|
| Stopping unconditional rooting of `References` from dead functions surfaces previously hidden real dead code. | Compare exact finding lists (not only totals) on this repo and reference repos; verify every newly surfaced item is genuinely unreachable. |
| Pruning non-callable containers causes false positives in languages without tracked member reads. | Enforce `INV-DATA-OWNER-FAIL-OPEN`: top-level containers stay live unless `LanguageProfile::tracks_data_container_reads()` is `true` (default `false`). |
| `ValuePositionSyntax` emits too many candidates on large literals and slows builds. | Respect existing per-callable fact budgets and benchmark cold build time on this repo before and after. |
