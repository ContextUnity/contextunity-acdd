---
id: LS-018-structural-interface-and-protocol-satisfaction
title: "Structural interface and Protocol satisfaction with bounded polymorphic dispatch"
spec: contract
status: planned
depends_on:
  - LS-016-value-position-references-and-unified-liveness
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-index/src/ast/mod.rs
  - crates/acdd-index/src/ast/declarations.rs
  - crates/acdd-index/src/ast/mutation.rs
  - crates/acdd-index/src/models/tags.rs
  - crates/acdd-index/src/languages/types/mod.rs
  - crates/acdd-index/src/languages/profile/member_index.rs
  - crates/acdd-index/src/languages/profile/references.rs
  - crates/acdd-index/src/languages/programming/python/mod.rs
  - crates/acdd-index/src/languages/programming/python/mutations.rs
  - crates/acdd-index/src/languages/programming/rust/mutations.rs
  - crates/acdd-index/src/languages/programming/typescript/grammar.rs
  - crates/acdd-index/src/languages/programming/typescript/metadata.rs
  - crates/acdd-index/src/languages/programming/typescript/mutations.rs
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/db/writer/pipeline_session.rs
  - tests/languages/
  - tests/query_context/
  - tests/incremental/
  - docs/reference/languages.md
  - ROADMAP.md
  - docs/milestones/LS-018-structural-interface-and-protocol-satisfaction.md
invariants:
  - 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: One language-agnostic inverted-index structural matcher in `crates/acdd-index/src/linker/` computes concrete structural implementors for structural contracts (Python `typing.Protocol`, TypeScript `interface`); no language duplicates set-intersection matching, and non-structural abstract bases (`abc.ABC`, `metaclass=abc.ABCMeta`) never participate in structural matching.'
  - 'INV-PROTOCOL-BASE-RESOLVED: Python `Protocol` and `ABC` classification resolves imported base targets (`Base::External("typing.Protocol" | "typing_extensions.Protocol" | "abc.ABC")` plus `metaclass=abc.ABCMeta` handled separately) and shares that single classifier across `PythonMembers`, `value_flow_phase/candidates.rs`, `relation_edges.rs`, and `linker/python/typing_applied.rs` — zero `bases.contains("Protocol")` / `contains("ABC")` substring checks remain.'
  - 'INV-STRUCTURAL-OVERFLOW-NON-REGRESSIVE: `LanguageMemberIndex::implementors` returns separate `nominal` and `structural` slices (`ImplementorSet`) after transitive nominal closure (TS + Python), production-vs-test filtering (`!caller.is_test` excludes `is_test` candidates), and `method.id` deduplication before counting against `MAX_CANDIDATE_BRANCH_JOINS` (`8`). Nominal overflow keeps `unresolved (AnalysisGap)`; structural overflow emits valid nominal `PossibleCalls` and skips structural fan-out without downgrading coverage to `unresolved`.'
  - 'INV-STRUCTURAL-CALLSITE-GATED: Structural satisfaction emits `EdgeKind::PossibleCalls` (`EdgeConfidence::Possible`) only at actual contract call sites (never blanket `Implements` roots), so methods of a structurally satisfied protocol/interface stay dead when the contract method is never called.'
  - 'INV-POLYMORPHIC-DELTA-PARITY: Adding, modifying, or removing a nominal or structural implementor (or a contract method) produces identical `PossibleCalls` edges under `acdd delta` and cold `acdd build`.'
acceptance_criteria:
  - 'AC-1: GIVEN a Python `Protocol` (`class ChannelProtocol(Protocol): def open_snapshot(self): ...`, including `import typing as t; class P(t.Protocol):`, `typing_extensions.Protocol`, `Protocol[T]`, `class SubProto(ChannelProtocol, Protocol):`, and Protocols declaring `@property` / annotated attributes) AND a concrete class `HoroshopChannel` implementing all required members WITHOUT inheriting from `ChannelProtocol` AND a caller `Commerce` invoking `channel.open_snapshot()` on `channel: ChannelProtocol`, WHEN indexed, THEN `Commerce` emits `Inferred` `calls` to `ChannelProtocol.open_snapshot` AND `Possible` `possible_calls` to `HoroshopChannel.open_snapshot`, making `HoroshopChannel.open_snapshot` live in `dead_tails` and visible to `code_map_impact` / `code_map_explain` / `prove_removal`; GIVEN `from asyncio import Protocol`, THEN it is NOT classified as a typing Protocol; GIVEN an explicit concrete subclass `class SubChannel(ChannelProtocol):` (and `class Leaf(SubChannel):`), THEN `SubChannel` is a nominal implementor of `ChannelProtocol` and `Leaf -> SubChannel` emits `Overrides` (not `Implements`); GIVEN an uncalled protocol method or a partial implementor missing a required member, THEN 0 `possible_calls` edges are emitted. Proof: Python linker and `dead_tails` seam tests.'
  - 'AC-2: GIVEN an empty marker `Protocol`, a non-structural `class Base(ABC):` / `metaclass=ABCMeta`, 9 subclasses inheriting one shared `Shared.close` method (dedupes to 1 target `method.id`), 1 production `RealChannel` + 8 test `FakeChannel` classes (production caller ignores `is_test` fakes), and a 1-method `Protocol` with >`MAX_CANDIDATE_BRANCH_JOINS` structural matches (including existing `overflow.py` + `app.py` `Handler`/`ManyHandler` parity), WHEN indexed, THEN marker Protocols and `ABC` produce 0 structural matches, inherited-method dedupe and prod-vs-test filtering prevent spurious overflow, genuine nominal overflow stays `unresolved (AnalysisGap)`, and structural overflow never degrades coverage to `unresolved` or drops nominal `PossibleCalls`. Proof: `tests/languages/python/semantics.rs` parity and new matrix.'
  - 'AC-3: GIVEN a Python union-typed receiver (`HoroshopChannel | ChannelProtocol`) calling a contract method in `resolve_candidate_join`, WHEN indexed, THEN coverage status stays determined by declared union members, expanded unique targets obey `MAX_CANDIDATE_BRANCH_JOINS` + `member_visible_at`, and concrete implementors receive bounded `PossibleCalls` edges (with nominal overflow inside a union documented and tested). Proof: Python union dispatch seam tests.'
  - 'AC-4: GIVEN a TypeScript `interface Channel { openSnapshot(): Snapshot; label?: string; opts: { nested: string; deep(): void }; }` (including transitive nominal `X implements Sub`, `Sub extends Base`, `Y extends X`) AND a concrete class `class HoroshopChannel { openSnapshot() {} opts = ... }` WITHOUT `implements Channel`, WHEN a caller invokes `channel.openSnapshot()` on `channel: Channel`, THEN `PossibleCalls` links to `HoroshopChannel.openSnapshot` (ignoring optional `?` members, nested object-type fields inside `opts`, empty/all-optional marker interfaces, contracts with unmodeled call/construct/index signatures, and `private` class methods) and `dead_tails` reports 0 false `unreachable`; GIVEN a class missing a required member or an uncalled interface method, THEN 0 `possible_calls` edges are emitted. Proof: TypeScript linker and `dead_tails` seam tests.'
  - 'AC-5: GIVEN cold `acdd build` and incremental `acdd delta` when adding a file with a new nominal or structural implementor, removing a required method from an implementor, or editing only the caller (Python and TypeScript), WHEN both run, THEN they produce identical `PossibleCalls` edges (`INV-POLYMORPHIC-DELTA-PARITY`); GIVEN updated `docs/reference/languages.md`, WHEN `acdd docs check`, `acdd validate`, and `acdd lint --categories all` run, THEN all pass. Proof: `tests/incremental/` cold/delta parity tests and documentation gates.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
repositories: []
linked_to: []
---

# LS-018: Structural interface and Protocol satisfaction with bounded polymorphic dispatch

Polymorphic contract dispatch in `crates/acdd-index/src/linker/` already emits bounded `EdgeKind::PossibleCalls` (`EdgeConfidence::Possible`) via `emit_resolved_with_polymorphism` (`resolution/value_flow_phase/inferred.rs:53-104`) and `Context::polymorphic_implementors` (`semantic_context/context.rs:517-545`), but audit of the live linker and delta pipeline exposed six interconnected root defects:

1. **Substring Python `Protocol`/`ABC` checks (`linker/python/receivers.rs:656-660`, `linker/python/typing_applied.rs:83`)**: `bases.contains("Protocol") || bases.contains("ABC")` misclassifies concrete subclasses whose base name contains `"Protocol"` or `"ABC"` (e.g., `class HoroshopChannel(ChannelProtocol):`), misclassifies `from asyncio import Protocol`, and would break `import typing as t` under naive token checks. Fixing it by resolved `Base::External` also corrects `Leaf(Concrete(ChannelProtocol))` from false `Implements` to `Overrides` (which surfaces genuinely dead leaf overrides) and recovers previously skipped nominal subclasses.
2. **Non-transitive TS nominal implementors, missing `method.id` dedupe, and test-fake pollution**: `TypeScriptMembers` (`typescript/members.rs:315-345`) does not close nominal `implements`/`extends` transitively (`X implements Sub`, `Sub extends Base`, `Y extends X`). `Context::polymorphic_implementors` (`context.rs:525-544`) counts classes before deduplicating by `method.id` (9 subclasses inheriting 1 `Shared.close` trigger false `unresolved` overflow) and admits `is_test` fakes for production callers (8 test `FakeChannel` classes displace 1 real `HoroshopChannel`).
3. **Broken cold/delta parity for Python and TypeScript polymorphic dispatch (`pipeline/delta_frontiers/mod.rs`, `db/writer/pipeline_session.rs:426`)**: Even for existing explicit nominal implementations, `acdd delta` already diverges from cold `acdd build` when an implementor file is added, a class loses a method, or only a caller is edited, because delta frontiers only re-link callers for macro-projection languages (Rust) and hydration fetches imported files + name-matched nodes without complete candidate class methods.
4. **Nominal-only `implementors` & flat overflow slice**: `PythonMembers` and `TypeScriptMembers` only populate nominal implementors, leaving PEP 544 `typing.Protocol` and TypeScript `interface` structural implementors (`HoroshopChannel.open_snapshot()` called through `ChannelProtocol` in `traverse-pim`) with zero `PossibleCalls` edges; meanwhile a flat `&[&Node]` slice causes structural matches > `8` to downgrade coverage to `unresolved (AnalysisGap)` and drop valid nominal implementors.
5. **TypeScript interface member fidelity**: `property_signature` (`ast/mutation.rs:29`, `typescript/mutations.rs`) and `method_signature` (`languages/types/mod.rs`, `ast/declarations.rs`) do not record `IS_OPTIONAL`, and nested object-type fields inside an interface (`opts: { nested: string; deep(): void }`) are currently recorded as direct members of the enclosing interface (`Base.nested`, `Base.deep`).
6. **Python union polymorphic dispatch (`resolution/value_flow_phase/members.rs:161-238`)**: `resolve_candidate_join` stops at the contract method when a `Protocol` or `ABC` appears in a Python union receiver (`HoroshopChannel | ChannelProtocol`) without bounded polymorphic expansion.

## Governing decisions

| Decision | Constraint for this milestone |
|---|---|
| [ADR 0009](../adr/0009-incremental-delta-and-transitive-relinking.md) | `acdd delta` must match cold `acdd build` identically (`INV-POLYMORPHIC-DELTA-PARITY`). |
| [ADR 0010](../adr/0010-static-value-flow-and-receiver-resolution.md) | Candidate fan-out stays strictly bounded by `MAX_CANDIDATE_BRANCH_JOINS` (`8`) with deterministic ordering. |
| [ADR 0011](../adr/0011-language-linkers-and-framework-manifests.md) | Structural satisfaction is language-level typing in `linker/` (zero framework pack entries, zero hardcoded language checks in generic traversal). |
| [LS-016](archive/LS-016-value-position-references-and-unified-liveness.md) | Runs before `LS-018` so `linker/` and `docs/reference/languages.md` have linear edits and structural `PossibleCalls` tests run directly on unified `Liveness`. |

This milestone changes no ADR text and requires no SQLite schema version bump. Adding `NodeDetailKey::IS_OPTIONAL` in `acdd-core` affects freshly extracted facts; require `acdd build` (or bump `ENGINE_SCHEMA_VERSION` if full delta auto-invalidation of pre-existing TS interfaces is needed — verified in Task 4).

## Design decision

1. **Resolved Python `Protocol` / `ABC` classifier**: Classify Python contracts in `PythonMembers` from resolved `Base::External` (`typing.Protocol`, `typing_extensions.Protocol`, `abc.ABC`) plus `metaclass=abc.ABCMeta` handled separately (never raw string `.contains`), following PEP 544 (`class Sub(ChannelProtocol, Protocol):` is a Protocol; `class HoroshopChannel(ChannelProtocol):` is concrete). Share this classifier across `PythonMembers`, `value_flow_phase/candidates.rs:405`, `relation_edges.rs:29`, and `linker/python/typing_applied.rs:83`.
2. **Transitive nominal closure, `method.id` dedupe, test-fake filtering & `ImplementorSet`**:
   - Close TS nominal `implementors` transitively over `implements` and `extends` before structural matching.
   - Upgrade `LanguageMemberIndex::implementors` to `ImplementorSet<'a> { nominal, structural }`.
   - In `Context::polymorphic_implementors`, exclude `is_test` candidate classes when `!caller.is_test`, resolve each implementor's member, and dedupe by `method.id` (across nominal and between nominal/structural) BEFORE checking `MAX_CANDIDATE_BRANCH_JOINS` (`8`).
   - In `emit_resolved_with_polymorphism`: nominal unique targets > `8` -> keep `unresolved (AnalysisGap)` + inferred contract edge; otherwise emit `PossibleCalls` for nominal targets, and emit `PossibleCalls` for structural targets iff `nominal_unique + structural_unique <= 8` (on structural overflow, skip structural fan-out without downgrading coverage or dropping nominal targets).
   - In `resolve_candidate_join` (Python unions): compute coverage status from declared union members, check `member_visible_at` on expanded targets, and bound unique expanded targets by `MAX_CANDIDATE_BRANCH_JOINS` (propagating nominal overflow cleanly).
3. **Polymorphic delta frontier & full candidate hydration (`pipeline/delta_frontiers/mod.rs`, `db/writer/pipeline_session.rs`)**:
   - When a file changes class members (old ∪ new member names) or contract declarations, seed `affected` with owners of calls to same-named contract methods (Python & TS) and hydrate complete file facts for all candidate classes of those contracts so `acdd delta` computes the exact same implementor sets and cap decisions as cold `acdd build`.
4. **One language-agnostic inverted-index matcher (`linker/model/structural.rs`) + explicit `Callable | Data` compatibility**:
   - Build inverted index `member_name -> Vec<candidate_idx>` in $O(\sum |M(C)|)$, intersecting from the rarest required member, excluding empty/marker contracts, incomplete contracts (external/unindexed base chain or TS unmodeled call/construct/index signatures), and already-nominal implementors.
   - Explicit member compatibility matrix:

     | Contract requirement | Concrete candidate member | Satisfies? |
     |---|---|---|
     | `Data` (`@property`, annotated class attr, TS `property_signature`) | Any proven member (`Local` method/property/field, class binding, `self.attr` mutation) | Yes |
     | `Callable` (Protocol method, TS `method_signature`) | Callable member (`function` / `method`, non-`private` in TS, `is_static == false`) | Yes |
     | `Callable` | Non-callable data field / non-callable attr | No |
     | Either | `Open` / `External` / unindexed base claim | No (never proves satisfaction) |

   - Python Protocol required members: own + inherited Protocol methods (including default methods) and annotated class attributes / `@property`, EXCLUDING `__init__`, undeclared `object` dunders, and `self._attr = ...` mutations inside default method bodies.
   - TypeScript interface required members: direct `interface_body` children only (ignoring nested `object_type` members inside `opts: { ... }` while preserving `declare class`, overload `method_signature`, and top-level `type Alias = { ... }` members), excluding `IS_OPTIONAL` (`?`) members and static/private concrete members.

Rejected alternatives:

- Emit `EdgeKind::Implements` edges for structural matches: blindly roots uncalled protocol methods in `dead_tails`.
- Mix structural implementors into a flat `&[&Node]` slice: breaks existing `semantics.rs` (`app.py` + `overflow.py`) and degrades coverage to `unresolved`.
- Route `chained_member_fallback` (`inferred.rs:346`) through polymorphism: passes multi-segment `"dep.go"` which cannot match dotless member keys (`self.channel.handle()` already resolves through normal member dispatch).
- Include Go `interface` or TS `abstract_class_declaration` indexing in this milestone: separate language-linker capabilities (`Non-goals`).

## Non-goals

- Go `interface` structural dispatch (requires a Go `LanguageMemberIndex` and value-flow receiver linker first; `linker/model/structural.rs` is ready once Go gets one).
- TypeScript `abstract_class_declaration` indexing (`IS_ABSTRACT` extraction), TypeScript parameter-property field extraction (`constructor(private dep: Base)`), TypeScript union `Base | X` receiver resolution, and TypeScript `type Alias = { ... }` object-type aliases.
- Python runtime `ABC.register(Cls)` virtual subclass registration and parameter-type variance checking.
- Emitting `EdgeKind::Implements` edges for structural matches.

## Tasks in this milestone

Tasks run in sequence across 4 bounded steps: Task 1 hardens classification, nominal closure, dedupe, and overflow; Task 2 fixes polymorphic cold/delta parity; Task 3 builds the shared structural matcher and Python `Protocol` wiring; Task 4 adds TS `IS_OPTIONAL`/direct-member fidelity, TS structural interfaces, and docs.

### task: protocol-classification-and-nominal-hardening

```yaml
task_ref: protocol-classification-and-nominal-hardening
target: "Replace substring Protocol/ABC checks with one resolved classifier across PythonMembers, candidates.rs, relation_edges.rs, and typing_applied.rs, make TS nominal implementors transitive, upgrade LanguageMemberIndex::implementors to ImplementorSet(nominal, structural) with method.id deduplication and prod-vs-test filtering, and expand bounded polymorphism in Python union resolve_candidate_join"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/ast/mod.rs
  - crates/acdd-index/src/models/tags.rs
  - crates/acdd-index/src/languages/profile/member_index.rs
  - crates/acdd-index/src/languages/profile/references.rs
  - crates/acdd-index/src/languages/programming/python/mod.rs
  - crates/acdd-index/src/linker/python/
  - crates/acdd-index/src/linker/typescript/members.rs
  - crates/acdd-index/src/linker/semantic_context/
  - crates/acdd-index/src/linker/resolution/value_flow_phase/inferred.rs
  - crates/acdd-index/src/linker/resolution/value_flow_phase/members.rs
  - crates/acdd-index/src/linker/resolution/value_flow_phase/candidates.rs
  - crates/acdd-index/src/linker/resolution/value_flow_phase/relation_edges.rs
  - tests/languages/
invariants:
  - 'INV-PROTOCOL-BASE-RESOLVED: Zero `bases.contains("Protocol")` or `contains("ABC")` checks remain; `typing.Protocol`, `typing_extensions.Protocol`, `abc.ABC`, and `metaclass=abc.ABCMeta` classify via resolved base facts across all four consumers.'
  - 'INV-STRUCTURAL-OVERFLOW-NON-REGRESSIVE: `ImplementorSet` separates nominal and structural slices, filters `is_test` candidates for production callers, and dedupes by `method.id` before counting against `MAX_CANDIDATE_BRANCH_JOINS`.'
acceptance_criteria:
  - 'AC-1: GIVEN `import typing as t; class P(t.Protocol):`, `class Sub(ChannelProtocol):`, `class Leaf(Sub):`, and `from asyncio import Protocol`, THEN `t.Protocol` is a Protocol, `asyncio.Protocol` is not, `Sub` is a nominal implementor, and `Leaf -> Sub` emits `Overrides` (not `Implements`).'
  - 'AC-2: GIVEN 9 subclasses inheriting 1 `Shared.close`, 1 prod `RealChannel` + 8 test `FakeChannel`, and existing `semantics.rs` `app.py` + `overflow.py`, THEN dedupe and prod-vs-test filtering prevent false overflow while genuine >8 nominal distinct methods stay `unresolved (AnalysisGap)`.'
  - 'AC-3: GIVEN Python union receiver `HoroshopChannel | ChannelProtocol` calling a contract method, THEN `resolve_candidate_join` computes coverage on declared union members, applies `member_visible_at` and cap 8 to unique expanded targets, and emits bounded `PossibleCalls`.'
  - 'AC-4: GIVEN TS `X implements Sub`, `Sub extends Base`, `Y extends X`, THEN calls through `Base` emit nominal `PossibleCalls` to `X` and `Y`.'
status: planned
subtasks:
  - subtask_ref: resolved-python-protocol-classifier
    title: "Classify Python Protocol/ABC via resolved Base::External and metaclass=ABCMeta across PythonMembers, candidates.rs, relation_edges.rs, and typing_applied.rs"
  - subtask_ref: transitive-ts-nominal-and-implementor-set
    title: "Close TS nominal implementors transitively, introduce ImplementorSet(nominal, structural), and add method.id dedupe + prod-vs-test filtering in polymorphic_implementors"
  - subtask_ref: union-dispatch-and-hardening-tests
    title: "Apply bounded polymorphic expansion in Python resolve_candidate_join and add regression fixtures (incl. Leaf(Sub(ChannelProtocol)), 9 inherited Shared.close, 8 test fakes, and TS transitive nominal)"
```

- **Wave**: `0` | **Budget**: `~220` net production LOC. Escalate before `~320`.
- **Edge cases**: `import typing as t; class P(t.Protocol):` -> Protocol; `from asyncio import Protocol` -> NOT typing Protocol; `class A(metaclass=abc.ABCMeta):` -> ABC (nominal only); `class Leaf(Concrete(ChannelProtocol)):` -> `Leaf.go` gets `Overrides` (not `Implements`, so uncalled `Leaf.go` is no longer blindly rooted); newly recovered nominal subclasses exceeding 8 distinct `method.id`s -> legitimately trigger nominal `unresolved (AnalysisGap)` (verified in dedicated fixture); test caller calling a contract -> MAY see `is_test` fakes, while production caller excludes `is_test` candidates.
- **Mutation to catch**: leaving `typing_applied.rs:83` on `.contains("Protocol")`; counting classes instead of unique `method.id`s; allowing 8 test fakes to displace 1 production implementor; breaking `semantics.rs` `app.py` + `overflow.py`.

### task: polymorphic-delta-frontier

```yaml
task_ref: polymorphic-delta-frontier
target: "Extend incremental delta frontiers and candidate hydration so adding, modifying, or removing a Python or TypeScript nominal/structural implementor or contract method produces identical PossibleCalls edges under acdd delta and cold acdd build"
contract_revision: 1
depends_on:
  - protocol-classification-and-nominal-hardening
tags:
  - default
scope:
  - crates/acdd-index/src/languages/profile/references.rs
  - crates/acdd-index/src/linker/python/base_resolution.rs
  - crates/acdd-index/src/linker/python/package_exports.rs
  - crates/acdd-index/src/linker/python/profile_linker.rs
  - crates/acdd-index/src/linker/python/protocols.rs
  - crates/acdd-index/src/linker/typescript/profile_linker.rs
  - crates/acdd-index/src/linker/typescript/required_facts.rs
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/db/writer/pipeline_session.rs
  - tests/incremental/
invariants:
  - 'INV-POLYMORPHIC-DELTA-PARITY: For Python and TypeScript contracts, `acdd delta` separates nominal (`inherits`/`implements`) from language-owned structural (`Protocol`/`interface`) delta frontiers so delta edges equal cold build edges while preserving `O(affected)` scaling on non-contract edits.'
acceptance_criteria:
  - 'AC-5: GIVEN Python and TypeScript workspaces where (a) a new file adds an implementor, (b) an implementor loses a method, or (c) only a caller file is edited, WHEN `acdd delta` runs vs cold `acdd build`, THEN both produce identical `PossibleCalls` and coverage rows.'
status: planned
subtasks:
  - subtask_ref: polymorphic-affected-seed-and-hydration
    title: "Split nominal vs language-owned structural delta seeding and bounded two-phase candidate hydration preserving O(affected) scaling"
  - subtask_ref: polymorphic-delta-parity-tests
    title: "Add Python and TypeScript cold-vs-delta parity and non-contract scaling tests in tests/incremental/ mirroring dyn_trait_dispatch_add_change_and_remove_impls_match_cold_builds"
```

- **Wave**: `1` | **Budget**: `~375` net production LOC. Escalate before `~420`.
- **Reference pattern**: `dyn_trait_dispatch_add_change_and_remove_impls_match_cold_builds` (`tests/incremental/scope.rs:676`).
- **Edge cases**: caller does not import the implementor file -> still re-linked when implementor gains/loses a matching method; editing only the caller file -> candidate implementor files are hydrated with their full methods so existing `PossibleCalls` edges are preserved (never dropped to 0); deleting an implementor file -> stale `PossibleCalls` removed while remaining implementors stay intact.
- **Mutation to catch**: hydrating only bare class nodes without their methods (breaking matcher and cap 8); forgetting old member names when a method is deleted from an implementor; dropping all sibling edges when one implementor loses a method.

### task: structural-matcher-and-python-protocol

```yaml
task_ref: structural-matcher-and-python-protocol
target: "Implement one inverted-index structural matcher in linker/model/structural.rs with explicit Callable|Data compatibility and wire Python typing.Protocol structural satisfaction in PythonMembers::finish with dead_tails, impact, and delta parity tests"
contract_revision: 1
depends_on:
  - polymorphic-delta-frontier
tags:
  - default
scope:
  - crates/acdd-index/src/linker/model/
  - crates/acdd-index/src/linker/python/
  - tests/languages/
  - tests/query_context/
  - tests/incremental/
invariants:
  - 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: Inverted-index structural set intersection and `Callable | Data` compatibility live once in `linker/model/structural.rs`.'
  - 'INV-STRUCTURAL-CALLSITE-GATED: Structural matches emit `PossibleCalls` only at contract call sites, never blanket `Implements` roots.'
acceptance_criteria:
  - 'AC-1: GIVEN `ChannelProtocol(Protocol)` (incl. `t.Protocol`, `Protocol[T]`, inherited `SubProto(ChannelProtocol, Protocol)`, `@property`, annotated class attrs, and default methods) and concrete `HoroshopChannel` without inheritance, WHEN `Commerce` calls `channel.open_snapshot()`, THEN `PossibleCalls` links `Commerce -> HoroshopChannel.open_snapshot` and `dead_tails` reports 0 false `unreachable`; GIVEN a partial implementor, an uncalled protocol method, or a Protocol with an unindexed external base, THEN 0 structural `possible_calls` are emitted.'
  - 'AC-2: GIVEN marker Protocols, `ABC`, >8 structural matches, and existing `app.py` + `overflow.py`, THEN structural overflow never degrades coverage to `unresolved` or drops nominal `PossibleCalls`.'
  - 'AC-5: GIVEN adding/removing a structural Python implementor under `acdd delta`, THEN delta matches cold build.'
status: planned
subtasks:
  - subtask_ref: shared-structural-matcher
    title: "Implement inverted-index structural matcher and Callable|Data compatibility table in linker/model/structural.rs"
  - subtask_ref: python-protocol-structural-wiring
    title: "Extract required Protocol members (excluding default-method self.* mutations, __init__, and incomplete base chains) and populate PythonMembers structural implementors"
  - subtask_ref: python-structural-corpus-and-liveness
    title: "Add Python structural Protocol, @property/self.attr compatibility, overflow, dead_tails/impact, and cold/delta parity tests"
```

- **Wave**: `2` | **Budget**: `~200` net production LOC. Escalate before `~290`.
- **Edge cases**: Protocol default method body assigning `self._cache = {}` -> `_cache` is NOT a required Protocol member; Protocol declaring `def __init__(self, ...)` -> excluded from required members; Protocol declaring `@property def code(self)` (`Data`) -> satisfied by `self.code = ...` in `__init__`, `code: str`, or `@property def code(self)`; Protocol declaring `def open_snapshot(self)` (`Callable`) -> NOT satisfied by a plain data attribute `open_snapshot: int`; Protocol inheriting an unindexed external base -> excluded as incomplete contract; `Open`/`External` base on concrete class -> never proves missing members.
- **Mutation to catch**: requiring `self._cache` from default method bodies; matching `Callable` requirement against a non-callable data attribute; failing to satisfy `@property` with `self.code = ...`; matching incomplete contracts with unresolved bases.

### task: typescript-structural-interfaces-and-docs

```yaml
task_ref: typescript-structural-interfaces-and-docs
target: "Record NodeDetailKey::IS_OPTIONAL on TypeScript optional interface method/property signatures, restrict interface member extraction to direct interface_body children, wire TypeScript interface structural satisfaction through linker/model/structural.rs, verify cold/delta parity, and document structural satisfaction in docs/reference/languages.md"
contract_revision: 1
depends_on:
  - structural-matcher-and-python-protocol
tags:
  - default
scope:
  - crates/acdd-core/src/contracts/facts.rs
  - crates/acdd-index/src/ast/declarations.rs
  - crates/acdd-index/src/ast/mutation.rs
  - crates/acdd-index/src/languages/types/mod.rs
  - crates/acdd-index/src/languages/programming/python/mutations.rs
  - crates/acdd-index/src/languages/programming/rust/mutations.rs
  - crates/acdd-index/src/languages/programming/typescript/grammar.rs
  - crates/acdd-index/src/languages/programming/typescript/metadata.rs
  - crates/acdd-index/src/languages/programming/typescript/mutations.rs
  - crates/acdd-index/src/linker/typescript/members.rs
  - tests/languages/
  - tests/query_context/
  - tests/incremental/
  - docs/reference/languages.md
  - ROADMAP.md
invariants:
  - 'INV-STRUCTURAL-MATCHER-SINGLE-OWNER: `TypeScriptMembers::build` delegates structural matching to `linker/model/structural.rs` with zero duplicated set-intersection logic.'
  - 'INV-STRUCTURAL-CALLSITE-GATED: Uncalled TypeScript interface methods, partial implementors, and private/static concrete methods emit 0 structural `PossibleCalls` edges.'
acceptance_criteria:
  - 'AC-4: GIVEN a TypeScript `interface Channel { openSnapshot(): Snapshot; label?: string; opts: { nested: string; deep(): void }; }` (including `interface Sub extends Base`) and concrete `class HoroshopChannel { openSnapshot() {} opts = ... }` without `implements`, WHEN called via `channel: Channel`, THEN `PossibleCalls` links to `HoroshopChannel.openSnapshot` and `dead_tails` reports 0 false `unreachable`; GIVEN nested object-type fields, optional `?` members, empty/all-optional interfaces, interfaces with call/construct/index signatures (`(x): void`), or `private openSnapshot()` on a class, THEN each behaves per contract.'
  - 'AC-5: GIVEN cold and delta builds adding/removing a structural TS implementor or required member, THEN both produce identical edges; GIVEN updated `docs/reference/languages.md`, THEN `acdd docs check`, `acdd validate`, and `acdd lint --categories all` pass.'
status: planned
subtasks:
  - subtask_ref: ts-optional-and-direct-interface-members
    title: "Add NodeDetailKey::IS_OPTIONAL in acdd-core, wire optionality through SymbolMetadata/declarations.rs and ast/mutation.rs/typescript/mutations.rs, and restrict interface members to direct interface_body children"
  - subtask_ref: ts-structural-interface-wiring
    title: "Wire TypeScript interface structural satisfaction in TypeScriptMembers::build via linker/model/structural.rs (excluding private/static concrete members and interfaces with unmodeled call/construct/index signatures)"
  - subtask_ref: ts-structural-tests-and-docs
    title: "Add TS structural interface, optional member, nested opts object, private-method negative, call-signature negative, dead_tails, and cold/delta parity tests, and document in docs/reference/languages.md"
```

- **Wave**: `3` | **Budget**: `~190` net production LOC. Escalate before `~280`.
- **Edge cases**: `interface Base { run(): void; opts: { nested: string; deep(): void }; }` -> only `run` and `opts` are direct members of `Base` (`nested`/`deep` are NOT required on implementing classes); `opts?: { nested: string }` -> optional, not required; `interface Callable { (x: number): void; label: string; }` -> has unmodeled call signature -> excluded as incomplete contract; `interface AllOptional { a?: number; }` -> 0 required members -> 0 structural matches; `class Impl { private run() {} }` or `static run() {}` -> does NOT satisfy `interface { run(): void }`; pre-existing index before `IS_OPTIONAL` -> note full `acdd build` rebuild in release/docs (no schema version bump required unless `ENGINE_SCHEMA_VERSION` is bumped).
- **Mutation to catch**: collecting nested object-type properties as direct interface members; failing to emit `IS_OPTIONAL` on `property_signature` through `ast/mutation.rs`; matching `private` or `static` TS methods against interface contracts; matching interfaces containing call signatures on `label` alone.

## Verification

`acdd build && acdd validate && acdd docs check && acdd lint --categories all && acdd lint eval`, plus `cargo test --workspace --all-targets` (specifically `tests/languages/python/semantics.rs`, TypeScript linker tests, `tests/incremental/` cold/delta parity, `dead_tails`, and `commitment_integrity`).

## Risks

| Risk | Control |
|---|---|
| Fixing Python substring `Protocol` check changes `Leaf(Concrete(ChannelProtocol))` from `Implements` to `Overrides` and may surface real dead overrides or genuine >8 nominal overflow. | Explicitly tested in Task 1 fixtures and documented in AC-1/AC-2; re-baseline `LN-009` AC-6 if `LS-018` lands before `LN-009`. |
| Ubiquitous 1-method structural contracts (`close()`, `run()`) or test fakes cause fan-out overflow. | `INV-STRUCTURAL-OVERFLOW-NON-REGRESSIVE`: exclude `is_test` fakes for prod callers, dedupe by `method.id`, and cap structural fan-out at `MAX_CANDIDATE_BRANCH_JOINS` without downgrading coverage to `unresolved`. |
| Delta builds diverge from cold builds when an unimported implementor file changes. | Dedicated Task 2 (`polymorphic-delta-frontier`) fixes both nominal and structural delta frontiers with cold-vs-delta parity tests in `tests/incremental/`. |
| Large workspaces incur $O(P \times C)$ linker slowdown. | Inverted index `member_name -> Vec<candidate_idx>` intersecting from the rarest required member keeps work proportional to the smallest posting list. |
