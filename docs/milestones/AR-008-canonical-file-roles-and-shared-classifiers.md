---
id: AR-008-canonical-file-roles-and-shared-classifiers
title: "Canonical file roles, symbol identity, and shared classifiers"
doc_type: contract
status: planned
depends_on:
  - LS-005-field-leak-fidelity-and-design-depth-remediation
  - LN-005-rule-engine-and-heuristic-detection-rules
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - crates/acdd-state/tests/
  - src/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/reference/
  - docs/adr/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
  - crates/acdd-spec/AGENTS.md
  - crates/acdd-state/AGENTS.md
  - src/AGENTS.md
  - docs/milestones/AR-008-canonical-file-roles-and-shared-classifiers.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-FILE-ROLE-SINGLE-OWNER: One classifier in `acdd-core` decides whether a workspace path is test, bench, archive, generated, or documentation, using configured inputs (framework `test_context_paths`, `ignore`, documentation roots, generated-file patterns). The index persists the role at ingest, and every lint, analysis, reader, state, and host consumer reads the persisted role or calls that classifier; no other module matches path substrings to decide a role.'
  - 'INV-SINGLE-WALK-POLICY: Every filesystem walk in the workspace applies one skip policy that honours the configured `ignore` set and `.gitignore`; `ARCH`-level lint rules forbid `walkdir`, `ignore`, and recursive `read_dir` walkers outside the canonical walk owners.'
  - 'INV-SYMBOL-IDENTITY-SINGLE-OWNER: Node ids are built and parsed by one type, user-supplied symbol selectors are matched by one matcher with escaped, segment-bounded semantics on every surface (CLI, MCP, host bridges), and every extracted symbol carries an explicit visibility read through one accessor, so no consumer assigns a meaning to a missing flag.'
  - 'INV-TYPED-SIGNALS: Control flow never branches on rendered error messages, free-text evidence, or command text; it branches on `ErrorCode`, typed error variants, structured evidence fields, or declared capabilities.'
acceptance_criteria:
  - 'AC-01: GIVEN fixture paths that the current classifiers disagree on (`src/foo_test.rs`, `__tests__/a.ts`, `web/test/x.ts`, `a_test.go`, `benches/x.rs`, `src/protocol/test/encoder.rs` declared production, a framework `test_context_paths` entry, a real `src/archive/` module, `requirements.txt`, a hand-written `config.gen.ts`), WHEN the index is built and `acdd lint --categories all`, `acdd query analyze`, the submit net-LOC budget, and host review signals run, THEN every surface reports the same role for each path, configured inputs override built-in conventions, and the test-line spans used by lints come from one provider.'
  - 'AC-02: GIVEN a workspace with `build/`, `dist/`, `.venv/`, `.worktrees/` trees and a configured `ignore` entry, WHEN the scanner, docs walk, workflow reference validation, spec discovery, and host walkers run, THEN all of them skip the same paths, and the lint rules reject a new `walkdir`/`ignore`/recursive `read_dir` walker outside the canonical owners.'
  - 'AC-03: GIVEN node ids with column collision suffixes and anonymous names, symbol selectors containing `_`, `%`, and a shared tail (`foo.bar` vs `xfoo.bar`), and Go/Java symbols without an explicit visibility flag, WHEN tests-for-symbol, seam resolution, diff-symbol matching, `dead_tails`, boundary/entrypoint analysis, `edit_pulse`, and diagnostics run, THEN ids round-trip through one parser, selectors never match across a segment boundary or treat `_`/`%` as wildcards, and every surface agrees on which symbols are public.'
  - 'AC-04: GIVEN the error paths and evidence producers that consumers currently classify by text (plugin disabled vs not registered, spec discovery confinement, SQLite unique-constraint violations, graph/row budget overruns, long-line reads, lock timeouts, linker provenance evidence), WHEN their producer text is reworded in a test, THEN every consumer still classifies them correctly because it reads codes, typed variants, or structured fields, and the dead `not implemented yet` branch is removed.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
---

# AR-008: Canonical file roles, symbol identity, and shared classifiers

Several conventions are implemented more than once, and the copies disagree. A read-only survey of `dev` after `LS-005` wave 2 found:

| Concept | Implementations | Observable divergence |
|---|---|---|
| Is this path test code? | 4 hardcoded (`models/types.rs` `is_test`, `db/traversal/cycles.rs` `is_test_context_path`, `acdd-state` `submit/budget.rs` `is_test_path`, Rust target layout in `dependency_registry/registry.rs`) plus framework `test_context_paths`, which only `dead_tails` honours | `src/foo_test.rs` is test for the submit budget but production in the index; `web/test/x.ts` is production for `unused_public_api`, `dead_tails`, and `duplicates` while `nodes.is_test=1`; any `test/` directory marks production code as test |
| Lines inside test code | 3 (`load_test_line_spans`, `edit_pulse` `is_test_line`, `dead_tails` `path_test_nodes`) | different spans per lint |
| Archive path | 1 shared function plus 5 inline copies plus 2 in core config | a real `src/archive/` module is skipped by lint, cycles, and docs |
| Generated file / documentation file | path heuristics only (`is_generated_path`, `is_doc_path`) | `requirements.txt` counts as documentation; a hand-written `config.gen.ts` is excluded |
| Skip directories during walks | configured `DEFAULT_IGNORED_NAMES` plus 3 hardcoded lists; `walkdir` and `read_dir` walkers outside `scanner` | user `ignore` is not honoured by the docs walk and workflow reference validation |
| Is this symbol public? | 4 meanings (`is_public_by_language_default`, `NodeDetailFlags.is_public`, SQL `json_extract`, exports-set logic in two copies) | a Go or Java method without the flag is public for `must_implement` and `edit_pulse` but private for `dead_tails` and boundary analysis |
| Public-signature diff | 2 (host `signature_scope.rs`, index `edit_pulse/signatures.rs`) | different public and test filters |
| Symbol selector matching | SQL `LIKE '%'||dotted` vs dot-bounded host matchers, mixed in one seam flow | `foo.bar` matches `xfoo.bar`; `_` acts as a wildcard |
| Node id format | built in 5 places, parsed with `rsplit(':')` | colliding and anonymous ids render as a column number |
| Error classification | `contains(...)` on rendered messages in 10 places | rewording a message silently changes routing; one branch matches a string nobody produces |
| Lists of tools, rule ids, manifest file names, extensions | repeated outside `BUILTIN_MCP_TOOLS`, the rule catalog, `MANIFEST_PARSERS`, `LanguageProfile::extensions()`, `ACDD_CONFIG_FILE` | retired tools match a prefix; PHP/Ruby repos fail root detection |

The fix gives each concept one owner and makes the copies call it. The tool and rule-id lists in the last row belong to [AR-010](AR-010-lint-crate-and-subsystem-registry.md), which runs in the next release wave after `v0.9.1` remediation. Language-specific knowledge in shared code (type-name syntax, `::` paths, attributes, node kinds) belongs to [LS-006](LS-006-language-facts-layer-and-tier2-parity.md); this milestone keeps conventions that are not tied to one programming language, and any language-specific defaults it needs (for example generated-file suffixes) are declared as configuration that LS-006 later moves into language profiles.

Non-goals: no new languages, no new CLI/MCP tools, and no change to rule semantics other than the corrected classifications. Changed outputs (corrected test roles, selector matching, public-symbol sets) are recorded in `CHANGELOG.md`.

## Tasks in this milestone

### task: file-roles-and-test-spans

```yaml
task_ref: file-roles-and-test-spans
target: "Introduce one file-role classifier in acdd-core (test, bench, archive, generated, documentation; one case policy; configured framework test_context_paths, ignore, documentation roots, and generated-file patterns as inputs), persist the role at ingest, route every lint, analysis, reader, acdd-state budget, and host consumer to the persisted role or the classifier, replace the three test-line span computations with one provider, and delete the replaced classifiers and inline archive checks"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-state/src/
  - crates/acdd-state/tests/
  - CHANGELOG.md
  - src/state_bridge/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/reference/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
status: planned
```

- **Wave**: `0` | **Budget**: `~450` net prod LOC (expected near zero or negative after deleting the copies). The code map is a rebuildable cache: a persisted role column bumps the index semantics version instead of migrating. Host test-role consumers adopt the closed `acdd-core` test-role vocabulary that `LN-005` introduces: the `test_role == "test_case"` string comparison in `src/state_bridge/code_domain/context.rs` reads the typed role instead (LN-005 blackboard #1311 G5). Edge case from LN-005 blackboard #1352: the `acdd-state` budget filter (`usecases/submit/budget.rs` `is_test_path`) and `src/state_bridge/code_domain/review_signals.rs` classify any `*_tests.rs` as test code, so production modules with that suffix escape `max_net_loc`; both must use the shared role, and a production file with a test-like name counts as production (`.acdd/lint/rules.yaml` carries an interim `ARCH-NO-PROD-SUFFIX-TESTS-RS` guard from RETRO-008 until this task lands). The same budget gate also counts inline `#[cfg(test)]` modules inside production files as production lines (LN-005 blackboard #1458: 90 test lines counted in W6), so `max_net_loc` must use the shared test-span provider this task introduces.

### task: walk-policy-and-registries

```yaml
task_ref: walk-policy-and-registries
target: "Apply one skip policy (configured ignore plus .gitignore) to every filesystem walk, route host, acdd-spec, and acdd-state walkers to the canonical walk owners, extend the canonical-walk lint rules to walkdir and recursive read_dir walkers, and replace scattered lists with their registries: manifest file names from MANIFEST_PARSERS, source extensions from LanguageProfile::extensions(), and the acdd.yaml literal from ACDD_CONFIG_FILE"
contract_revision: 1
depends_on:
  - file-roles-and-test-spans
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/reference/
status: planned
```

- **Wave**: `1` | **Budget**: `~400` net prod LOC. History: owner decision D-6 (2026-12-12, blackboard #1318) moved the registry clauses "tool groupings from `BUILTIN_MCP_TOOLS`" and "rule ids from one catalog owner reachable from `acdd-core`" to [AR-010](AR-010-lint-crate-and-subsystem-registry.md) (`subsystem-registry` and `lint-subsystem-and-provider`), which owns the subsystem registry and the `acdd-lint` built-in rule declarations; this task keeps the walk policy, manifest file names, source extensions, and `ACDD_CONFIG_FILE`. Route the two remaining direct code-map openers through the `WorkspaceServices` owner (the MCP delta read in `src/mcp/tools/code_tools.rs` stops re-implementing the primary-worktree fallback, and `src/engine/guide.rs` takes its reader from its caller) and remove them from the `INV-WORKSPACE-SERVICES-SINGLE-OWNER` rule exclusions, give `open_or_rebuild_codemap` and `open_locked_codemap` one code-map resolution policy, and add a regression row for a worktree nested under the primary checkout in `worktree_code_db_candidate` (blackboard #1147, #1149). Collect the workspace dependency registry once per lint run and share it between the syntax and arch rule families instead of rebuilding it per family (LS-005 wave 6 arch review).

### task: symbol-identity-visibility-and-selectors

```yaml
task_ref: symbol-identity-visibility-and-selectors
target: "Give node ids one build/parse type and stop formatters from parsing ids, give symbol selectors one escaped, segment-bounded matcher that produces both the SQL predicate and the in-memory predicate, make every language extractor write an explicit visibility read through one accessor (folding the exports-set logic into it), and keep one public-signature diff owner exposed to the host"
contract_revision: 1
depends_on:
  - walk-policy-and-registries
tags: [default]
scope:
  - crates/acdd-index/src/
  - src/state_bridge/
  - src/format/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/reference/
  - crates/acdd-index/AGENTS.md
  - src/AGENTS.md
status: planned
```

- **Wave**: `2` | **Budget**: `~260` net prod LOC. Narrowed to the self-contained node-id, symbol-selector, explicit-visibility, and public-signature-diff core; host live-overlay/seam-reachability and cross-module Rust `macro_rules!` projection are split into parallel Wave 2b follow-up tasks (`host-live-overlay-and-seam-reachability` and `cross-module-rust-macro-projection`).

### task: host-live-overlay-and-seam-reachability

```yaml
task_ref: host-live-overlay-and-seam-reachability
target: "Add an index-owned verified-source live overlay (LiveSourceOverlay in crates/acdd-index/src/db/source.rs) and hybrid live-overlay plus DB seam reachability traversal owner (crates/acdd-index/src/db/traversal/seam.rs) sharing SEAM_EDGE_KINDS with CodeMapReader::seam_edges, and route host code_domain live worktree parsing and seam reachability through them while deleting load_live_facts and src/state_bridge/code_domain/seam/reachability.rs"
contract_revision: 1
depends_on:
  - symbol-identity-visibility-and-selectors
tags: [default]
scope:
  - crates/acdd-index/src/db/
  - src/state_bridge/code_domain/
  - tests/acdd/
  - src/AGENTS.md
status: planned
```

- **Wave**: `2b` | **Budget**: `~150` net prod LOC (honest estimate ~0..+80 net after deleting ~428 LOC of host reachability BFS and raw read/parse boilerplate). Preserves `ARCH-INDEX-DB-ISOLATION` (the `db/traversal/seam.rs` owner accepts the already-linked `&Graph` and `Option<&CodeMapReader>` without importing `crate::linker`) and `ARCH-HOST-SQLITE-CONFINED`. Disjoint in write scope from `cross-module-rust-macro-projection`.

### task: cross-module-rust-macro-projection

```yaml
task_ref: cross-module-rust-macro-projection
target: "Split crates/acdd-index/src/languages/rust/macros.rs along domain seams into macros/{mod.rs,derives.rs,templates.rs}, persist parsed MacroTemplate metadata on macro nodes plus pending cross-module invocation payloads and #[macro_use] flags during per-file extraction (preserving ARCH-L2-EXTRACTOR-NO-LINKER-RESOLUTION), and add a crate-wide pre-link projection pass wired into cold and delta pipelines so macro_rules! items projected across modules (#[macro_export], #[macro_use], pub(crate) use re-exports) are persisted, deterministically hashed, and linked with their callers"
contract_revision: 1
depends_on:
  - symbol-identity-visibility-and-selectors
tags: [default]
scope:
  - crates/acdd-index/src/languages/rust/
  - crates/acdd-index/src/models/details.rs
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/linker/rust/
  - tests/languages/
  - tests/core/
  - crates/acdd-index/AGENTS.md
status: planned
```

- **Wave**: `2b` | **Budget**: `~320` net prod LOC (honest estimate ~250..270 net prod LOC). Resolves the LN-005 blackboard #1419 edge case: crate-wide `macro_rules!` templates are projected in a pre-link pass alongside `compose_route_includes` (in both `pipeline/cold.rs` and `pipeline/delta_hydration.rs`), reusing the shared template-projection helper so projected items/methods/variants get canonical `NodeId`s, deterministic commitment hashes (`INV-PERF-DETERMINISTIC-MERKLE-SEALING`), and normal linker caller edges without adding a linker node-insertion seam. Disjoint in write scope from `host-live-overlay-and-seam-reachability`.

### task: typed-signals-and-structured-evidence

```yaml
task_ref: typed-signals-and-structured-evidence
target: "Replace every branch on rendered text with a typed signal: distinct error codes or typed variants for plugin disabled vs not registered, spec discovery confinement, SQLite constraint kinds, graph and row budget overruns, long-line reads, and lock timeouts; structured evidence fields for linker provenance instead of re-parsed evidence prose; an explicit query mode instead of SQL sniffing (one owner for CLI and MCP); a declared workflow capability instead of the spec_planning file-name check; one Markdown structure owner instead of hand-rolled fence and heading scanners; ambiguity failing closed instead of first-match swarm path fallback; and named, single-owner thresholds with the lint-firing ones (duplicate min_lines and similarity ratios) configurable in .acdd/lint/zones.yaml"
contract_revision: 1
depends_on:
  - host-live-overlay-and-seam-reachability
  - cross-module-rust-macro-projection
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/
  - crates/acdd-state/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/reference/
  - docs/architecture/
status: planned
```

- **Wave**: `3` | **Budget**: `~450` net prod LOC. A new crate dependency for the Markdown owner touches protected `Cargo.toml` files and needs owner approval at blueprint time; prefer reusing the existing Markdown owner across the crate DAG.
