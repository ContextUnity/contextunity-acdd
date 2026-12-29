---
name: contract-planning
description: Build, audit, or amend implementation contracts, tasks, and milestone plans. Use to evaluate architectural viability, reconcile ADRs, uncover hidden risks or ambiguities, and constructively propose cleaner designs.
---

# Contract Planning and Architectural Audit

Keep separation of layers crisp:
- **Spec (`WHAT / WHY`)**: goal, non-goals, invariants, behavioral `AC-*`, admitted `scope`, negative boundaries.
- **Blueprint (`ARCHITECTURAL SEAMS`)**: canonical owners, layer placement, `incoming_seams`/`outgoing_seams`, `max_net_loc`, behavioral `verification_seam`s. **Never write pseudocode, exact CLI flag strings, raw SQL, or line-by-line code recipes in blueprint prose.**
- **Build (`HOW`)**: live compiling code and tests verified by the compiler and `tasks.review`.

Before a review repair, limit edits strictly to the unresolved findings; do not invent uncontracted scope.

## 1. Load Repository Context

1. Read root `AGENTS.md`, relevant ADRs/architecture docs, and `.agents/skills/contract-planning/ADDON.md` if present.
2. Ground every spec or blueprint as a delta against durable system truth (`docs/architecture/`, `docs/reference/`, accepted ADRs) and admit affected doc updates into scope.
3. Check prerequisite and successor milestones before slicing tasks.

## 2. Simplicity & Canonical Ownership (Occam's Razor)

1. **Reuse before building**: Name the single canonical owner and the existing execution pass, traversal, index, or data structure each slice extends; check adjacent packages, modules, and formatters for semantic duplicates before adding local grouping/matching/walk helpers, inspect already-populated DTO/domain fields before re-deriving data downstream, and forbid parallel traversals, shadow parsers, shadow registries, or downstream re-derivation passes.
2. **Respect layer boundaries**: Keep leaf core, index, state, and host transport strictly separated with zero circular dependencies.
3. **Deep modules, narrow interfaces**: Decompose by the knowledge each module hides, not by execution order or layer; a task split into read, process, and render steps that share one format leaks that knowledge across all of them. Give each module the narrowest interface that hides the most, reject pass-through layers, weigh at least two designs and record each rejected option in `proofs.blueprint.rejected_alternatives` (`option`, strongest `steelman_strength`, grounded `killer_evidence`, `revisit_when`), and prefer designs that define edge cases out of existence over handling each one downstream.
4. **Contain scope creep**: When a feature uncovers a missing capability in an unrelated upstream subsystem (such as a new language extractor/linker projection), split it into its own milestone or escalate an `AUTHORITY_GAP` instead of inflating the current task.
5. **Typed seams & clean code**: Design every public seam with named types from the first task; never plan loose shapes for later cleanup.
   - **Framework first**: Use the platform or framework mechanism that already solves the problem (constraints, validators, permissions, admin, transactions) before planning custom code; never plan a registry, validation layer, or wrapper that duplicates it.
   - **Named types where they carry meaning**: Give multi-field inputs and results immutable value types and closed sets enums. Pass no untyped maps, positional tuples, or boolean flags between layers. Do not wrap a single primitive in a type that adds no behavior.
   - **Domain before plumbing**: Plan foundation code only for a consumer inside the same milestone; schedule cross-cutting infrastructure with the first feature that needs it.
   - **One responsibility per module and type**: Keep constraints, writes, and queries with their separate owners. Plan no catch-all `utils`/`helpers` module, and define each literal (code, name, limit) once.
   - **Specific errors**: Name one error type with a stable code per failure class, defined by one owner. Never raise a generic base error with an ad-hoc message at a call site.
   - **Domain blocks & self-maintaining architecture**: Organize each subsystem around a clear domain metaphor and unidirectional layer DAG (pure core -> narrow ports -> imperative shell/adapters), enforce its boundaries with mechanical lint rules (`forbid_dependency`, `single_owner`, `boundary_entry`, `type_contract`, `forbid_cycles`), burn down non-blocking migration ratchet warnings inside touched seams ("Replace, Don't Stack"), and schedule crate/subtree `AGENTS.md` updates with an explicit submodule ownership map **in Wave 0 / Task 1 of the spec** so every subsequent builder and `arch_review` inside the same spec receives the live ownership map via `paths.instructions`.
   - **No speculative abstraction**: Give every type, class, and interface a production caller inside the milestone (rule 4 in section 3).
   Reviewers reject a blueprint or build that misses any of these.

## 3. Behavioral `AC-*`, Boundaries & Budgets

1. **Observable `AC-*`**: State `Trigger / Precondition -> Action -> Outcome` (including fail-closed `ErrorCode`/rejections) without encoding internal implementation details.
2. **Bounds & safety**: Call out real operational risks (unbounded I/O, N+1 loops, concurrency conflicts, path/symlink confinement) at the contract level so builders solve them cleanly in code. For ingestion, indexing, resolver, and delta-frontier slices, state explicit cardinality and invalidation fan-out bounds (for example, bounded emission per input unit and no unbounded workspace-wide invalidation fan-out).
3. **Disjoint waves & negative boundaries**: Record explicit `negative_boundaries` (forbidden shortcuts, off-limits `protected_paths`), cap `max_net_loc <= ~400-500` prod LOC per task, plan domain-seam splits for touched production files and callables that exceed the configured file-size and cognitive-complexity lint limits instead of piling onto monoliths, separate unrelated `AC-*`/subsystems across tasks, and keep write `scope:` globs strictly disjoint within every concurrent DAG wave. Never slice same-wave `scope:` so narrowly that downstream tasks must re-derive upstream facts; sequence a minimal upstream fact-producer seam (`Wave 0` / `outgoing_seams`) first.
4. **Vertical slices**: Deliver each new public API and inherent method in the same task as its first real non-test production consumer (gate test-only helpers behind test features). Do not place a producer and its only consumer in different waves or concurrent tasks when dead-code, phantom-tested, or unused-public-API checks run per task; that forces early wiring inside another task's scope. When a wire type defines custom serialization, require a matching schema definition in the same slice.
5. **Behavior over mechanism**: Reject invariants that prescribe internal mechanisms (cache TTLs, specific SQL functions, codec constants, preload structures). Name the risk and the observable bound; leave the mechanism to `build`. Any response truncation, deduplication, or caching visible to callers must state which callers may receive the shortened form and how they recover full content.
6. **Performance targets**: Bind latency and throughput targets to `--release` benchmarks, not to wall-clock assertions in seam tests. Prove hot paths structurally (constant statement counts as input grows, fast-path execution, absence of locks or writes).
7. **Honest budgets**: Estimate `max_net_loc` (including inline tests and embedded examples) from every touched producer and consumer surface. Treat `max_net_loc` as a hard simplicity ceiling: split a task whose honest estimate exceeds the cap instead of planning on later budget overrides, and forbid rubber-stamping `approved_max_net_loc` overrides on parallel mechanisms.
8. **Mid-run amendments**: Re-plan a new `AC-*`, CLI/MCP surface, or tool-count change as its own task or a follow-up milestone with its own budget; never fold it into an in-progress task through scope extension.
9. **Quantified outcomes**: For refactoring, optimization, or consolidation tasks, record a measured baseline and a numeric target (counts, LOC, duplicate groups, lint totals) in the `AC-*`/slice; never accept vague qualitative goals like "cleaner" or "faster".

## 4. Map Consumers & Proportional Seams

1. **Consumer census**: For every new or changed contract (type, signature, enum variant, CLI flag, tool field, config key, schema column, file format, error code, rendered output), enumerate producers and consumers across the whole workspace, not only the planning scope: inbound impact at depth >= 2, symbol and structural search, and documentation search across every ingress surface (CLI, tool servers, adapters, formatters, workflow definitions, tests, docs, skills, examples). Record each consumer with how it changes or why it is unaffected, and put every affected consumer inside some task's `scope:`.
2. **Edge-case catalog**: For each task, list boundary conditions as `condition -> expected observable outcome`: empty, missing, malformed, legacy, and exact-limit or oversized inputs; text encoding boundaries; path confinement, symlinks, ignored or deleted files; missing, stale, locked, or concurrently changing state; partial failure and error propagation; parity across surfaces; pagination and continuation; cache keys and invalidation; test vs production code; platform differences. State outcomes, never code.
3. **Reference patterns**: Name the existing sibling feature each task extends or mirrors and follow its conventions (errors and hints, rendering and size budgets, pagination, fallback and fail-closed semantics, test harness). Record every intentional deviation with its reason.
4. Bind each `AC-*` and each catalog entry to its narrowest real production seam (`test-suite-rules`) and note the key failure/mutation case it must catch. Keep logic tests in-memory and reserve tempdirs/Git/subprocesses strictly for isolation seams.
5. **No silent drops & pairwise composition**: Whenever a schema, AST, or config supports nesting or composition, every consumer (planner, validator, serializer, executor) must either handle/recurse on it or fail closed at validation time—never silently flatten or ignore non-empty fields. Pairwise-check every new feature against existing orthogonal modes (nesting × concurrency, caching × errors, dry-run/preview × execution), and require a 1:1 parity check whenever separate preview and execution paths exist.
6. **Illegal states & invariants**: Before R1 `build`, every task slice must explicitly name (a) closed `enum`s replacing `Option`/`bool` flag soup, (b) atomic `plan/preflight -> commit` boundaries for multi-step projections/mutations, (c) the single owner for any traversal/work/depth budget, and (d) explicit reconciliation of `AC-*` against `negative_boundaries` (e.g., locked signatures or excluded item classes) so mismatches never surface during R2/R3 escalation.
7. **Systemic repair & refactor on sight**: Within the touched seam (never drifting into unrelated files), refactor bottlenecks on sight—collapse lossy flags, replace linear scans with indexed lookups, and delete fragile ad-hoc scanners. On a 2nd review rejection on the same task/seam or any structural `root_cause_class` (`lossy_state_model`, `non_atomic_mutation`, `split_owner`, `ad_hoc_parser`, `spec_boundary_mismatch`), route directly to `tasks.rearchitect` to delete and simplify the root representation instead of layering another point patch.

Workflows enforcing `proofs.blueprint` require non-empty `consumers`, `edge_cases`, and `reference_patterns` on every task slice at submit time.

## 5. Blueprint Audit Rules (For Both Architect & Reviewer)

Audit every spec and `blueprint_synthesis` slice along three axes — **strictly at the architectural seam level**:

1. **Completeness**: Every `AC-*` maps 1:1 to bounded tasks, `verification_seam`s, and co-evolved doc scope; every affected consumer from an independently re-run census sits in some task's scope; every task carries a specific edge-case catalog and named reference patterns.
2. **Correctness**: Chosen canonical owners actually own the claimed data/capability, failure modes fail closed, and operational bounds are stated cleanly (leave low-level flag syntax, internal helper names, and exact SQL to `build` + `tasks.review`).
3. **Coherence**: Keep milestone invariants aligned 1:1 with accepted ADRs, the repository's single-owner and layer-dependency invariants, `protected_paths`, crate `AGENTS.md` co-evolution scope for structural refactors, active migration lint ratchets, and disjoint same-wave scopes.
4. **Spec & steelman audit**: Review the spec itself and `rejected_alternatives`, recording `spec_audit` and `steelman_audit` in `proofs.blueprint_review`. Return invariants or `AC-*` that encode mechanisms, wall-clock assertions, or producer-only tasks (rules 4–6 in section 3) to the spec author, and reject strawman alternatives lacking grounded `killer_evidence`, missing `revisit_when`, or dismissing a simpler existing owner (formulate 1 blind competing option first for `adr_required` or new-subsystem blueprints).

Reviewers MUST NOT reject a clean architectural blueprint for omitting pseudocode or implementation recipes (helper signatures, flag ordering, exact queries, how a case is coded); verify those during `tasks.review`. Reviewers MUST reject a blueprint whose consumer census, edge-case catalog, or reference patterns are missing, generic, or contradicted by their own independent search: those define behavior, and gaps there resurface as post-build defects. Reviewers (blueprint and implementation) MUST audit the whole task: confirm the entire goal and every `AC-*` are met across the full admitted scope, re-measure quantified baselines/targets, and reject cosmetic or partial workarounds instead of judging only diff lines.
