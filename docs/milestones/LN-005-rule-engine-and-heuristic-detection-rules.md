---
id: LN-005-rule-engine-and-heuristic-detection-rules
title: "Lint rule engine and heuristic detection rules"
doc_type: contract
status: planned
depends_on:
  - LS-005-field-leak-fidelity-and-design-depth-remediation
guidance:
  hitl: pro
owners:
  - Cargo.toml
  - crates/acdd-core/Cargo.toml
  - Cargo.lock
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - crates/acdd-spec/src/discovery.rs
  - crates/acdd-spec/src/roadmap/discovery.rs
  - crates/acdd-spec/src/roadmap/graph.rs
  - .acdd/lint/
  - tests/
  - docs/
  - docs/architecture/
  - docs/reference/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
  - skills/acdd/
  - src/format/lint.rs
  - src/state_bridge/docs_domain/invariants.rs
  - docs/milestones/LN-005-rule-engine-and-heuristic-detection-rules.md
  - ROADMAP.md
  - CHANGELOG.md
  - website/
invariants:
  - 'INV-HEURISTIC-RULES-LANGUAGE-AGNOSTIC: The heuristic rules run in shared lint code on facts that each language profile supplies (which calls are string tests, which conversions render an error as text, which literals are grammar node kinds, keywords, language ids, or syntax tokens); the rules themselves contain no language syntax, and a language without those profile facts reports nothing rather than guessing.'
  - 'INV-HEURISTIC-RULES-PROVEN: Every heuristic rule ships in the built-in rule pack with a `fix:` hint, catalog entry, and pass/fail `examples:` in at least two languages proven by `acdd lint eval`, and stays a warning until a remediation milestone enables it as an error for a declared zone.'
  - 'INV-ONE-LINT-SETTINGS-LAYER: Every rule setting has exactly one place: a built-in rule is configured only in the `settings:` mapping keyed by its rule id, and a repository rule (from `.acdd/lint/` or an `acdd-rule` block) is configured only in its own rule entry; the common settings (`enabled`, `severity`, `invariant`) and declared options have the same types, defaults, bounds, and validation for every rule; no rule family keeps its own threshold block, alias key, or short-id spelling; and every lint surface (live lint, `acdd lint eval`, catalog, `acdd validate`) reads the same resolved values.'
  - 'INV-RULE-SELECTORS-COVER-FACTS: A YAML rule can select every persisted node kind, edge kind, test role, entrypoint category, and visibility, and every catalog entry reports the file and line where its rule is declared.'
  - 'INV-ONE-RULE-PER-INTENT: Alternatives of one structural intent with the same path scope (short and qualified call forms, `std` and crate paths) are expressed in one rule through pattern combinators, not as parallel rule ids; rules whose path scopes differ stay separate.'
acceptance_criteria:
  - 'AC-01: GIVEN Rust, Python, and TypeScript fixtures with a callable that decides a classification through several string-literal prefix, suffix, or substring tests (for example a test-path or archive-path classifier), a branch that tests rendered error text for a substring, and two callables in different modules that test overlapping literal sets, WHEN `acdd lint --categories all` runs, THEN it reports a text-classifier finding, an error-text-match finding, and a duplicate-classifier finding naming both callables, and a callable with a single literal test, a test-code callable, or a classifier that reads configuration reports nothing.'
  - 'AC-02: GIVEN the language-hardcode rule configured in the shared lint settings layer with a set of declared zones that contain string literals equal to a loaded grammar node kind, a language keyword or language id, or a profile-declared syntax token (for example a path separator or an attribute opener), WHEN `acdd lint` runs, THEN each such literal is reported with the matching language and kind of knowledge, the same literals in zones the rule is not configured for (such as a language profile zone) are not reported, the rule reports nothing when no zone is configured, and configuring an undeclared zone fails validation listing the declared zones.'
  - 'AC-03: GIVEN this repository after `LS-005`, WHEN the rules run with the shared indexer modules configured as language-hardcode zones, THEN the receipt lists the findings per rule and zone as the measured baseline that `AR-008` and `LS-006` remediate, without adding `allow.yaml` entries.'
  - 'AC-04: GIVEN rules that select by node kind, visibility, test role, entrypoint category, a `details` key, and each of the 34 edge kinds (including table, route, template, injection, and documentation edges), WHEN `acdd lint` and `acdd lint eval` run, THEN each selector matches exactly the intended facts, an unknown kind or key fails validation with the valid values listed, `acdd lint --list-rules` shows each repository rule with its real declaring file and line, and the dead `routes_to`, `dispatches`, and `listens_to` edge kinds are removed from entrypoint and `dead_tails` queries.'
  - 'AC-05: GIVEN `ast_pattern` rules using any-of, not, inside, and has combinators and a symbol-scoped `from` selector, WHEN they run on Rust, Python, and TypeScript fixtures, THEN they match the same cases the current `-SHORT`/`-QUALIFIED`/`-FS`/`-STD` rule pairs match, every pair whose path scope, severity, and invariant are identical is merged into one rule with its examples and reports exactly the findings its former rules reported on this repository and on their examples, rules whose path scopes differ (such as `ARCH-TEMPDIR-SINGLE-OWNER` and the `ARCH-NO-HARDCODED-LANG-*` family) stay separate, and the match limit and timeout still fail closed in strict mode.'
  - 'AC-06: GIVEN the shared lint settings layer (one `settings:` mapping in `.acdd/lint/*.yaml` keyed by built-in rule id) and built-in rules that declare named options with type, default, and bounds plus common `enabled`, `severity`, and `invariant` settings, WHEN a repository configures a built-in rule in `settings:` or sets the same common settings in the entry of a repository rule (in `.acdd/lint/` or an `acdd-rule` block), THEN live lint, the live edit pulse, `acdd lint eval`, and the catalog (CLI/MCP JSON and human output) use the resolved effective values and show where each override is declared; a `settings:` key that is not a built-in rule id (including a repository rule id) fails `acdd validate` and lint configuration loading with a hint listing the built-in ids and stating that repository rules are configured in their own entry; an unknown option, a wrong-typed or out-of-bounds value, or one built-in id configured in two lint files fails the same way with a hint listing the valid options or bounds; a wrong-typed common setting in a repository rule entry fails with the same message as in `settings:`; and the removed `complexity:`, `design_depth:`, `disabled_rules:`, and `unused_public_api:` keys fail closed with a migration hint naming their `settings:` replacement.'
  - 'AC-07: GIVEN built-in rules implemented in code (`syntax.intra_crate_type_homonym`, `shallow_module`, `pass_through`, `syntax.cognitive_complexity_exceeded`, and the rest of the built-in catalog), WHEN a repository declares multi-file `fail` / `pass` / `skip` examples for them by rule id and runs `acdd lint eval`, THEN each built-in rule runs on the in-memory fixture index through one registry of built-in evaluators, no evaluator is selected by a hardcoded rule-id branch in `eval` or the config loader, and an example for an unknown rule id fails validation.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
---

# LN-005: Lint rule engine and heuristic detection rules

The `AR-008` and `LS-006` surveys found heuristics by hand: four disagreeing test-path classifiers, ten branches on rendered error text, and dozens of language tokens and grammar node kinds in shared code. Nothing stops new ones from appearing, and other repositories using ACDD have the same class of problem. This milestone has three parts: one shared settings layer for every lint rule, language-agnostic heuristic lint rules (in the same way `LN-004` made oversized files measurable before the remediation milestones), and the rule-engine extensions that let YAML rules say what the index already knows.

### Lint settings layer

Owner decision 2026-12-12 (blackboard #1309, replacing the per-rule-id threshold overrides planned in round 1, #1306/#1307): built-in thresholds today live in two family blocks (`complexity:` in `zones.yaml`, `design_depth:` in `design_depth.yaml`) plus a top-level `disabled_rules:` list and an `unused_public_api:` flag, each with its own validation and short-id spellings. This milestone replaces them with one layer:

- Every built-in rule declares its settings once: common `enabled`, `severity`, and `invariant`, plus named options with type, default, and bounds (and cross-option constraints within one rule, such as an error ceiling not below its warning limit). Built-in declarations live in `acdd-core` so the configuration loader, and therefore `acdd validate`, can resolve them.
- Each setting has exactly one place (owner decision #1312). A repository configures built-in rules in one `settings:` mapping in `.acdd/lint/*.yaml`, keyed by exact built-in rule id; each built-in id is configured in one lint file only. A repository rule, whether in `.acdd/lint/` or an `acdd-rule` block, is configured only in its own entry, which carries the same common settings with the same types and validation. A `settings:` key that is not a built-in rule id fails `acdd validate` with a hint listing the built-in ids and stating that repository rules are configured in their own entry.
- One resolver validates uniformly and fails closed on an unknown rule id or option, a wrong type, or an out-of-bounds value, with a hint listing what is valid.
- The removed keys fail closed with a migration hint, and `CHANGELOG.md` carries the migration note. There are no aliases.
- The catalog (CLI/MCP JSON and human output) shows each rule's effective values and where each override is declared; `acdd lint eval` reads the same resolved values.

The heuristic rules below declare their thresholds and zones as options of this layer, so it lands first.

### Heuristic detection rules

| Rule | What it detects | Facts it needs |
|---|---|---|
| text classifier | a callable whose decisions rest on several string-literal prefix, suffix, substring, or equality tests | per-call string-test fact with the literal argument, supplied by each profile's list of string-test calls and operators |
| error text match | a string test applied to an error rendered as text | profile list of error-to-text conversions and error-binding forms, plus the string-test fact |
| duplicate classifier | callables in different modules whose tested literal sets overlap strongly | the string-test facts, compared across callables |
| language hardcode | literals in the zones the rule is configured for that equal a grammar node kind, keyword, language id, or profile-declared syntax token | grammar node-kind and keyword sets from the loaded profiles, profile syntax-token sets, and the rule's zone option in the settings layer |

Non-goals of the heuristic rules: no auto-fix, no detection of numeric magic thresholds (too noisy without a zone model; revisit after `AR-008` names threshold owners), and no remediation of the findings, which `AR-008` and `LS-006` own.

### Rule engine expressiveness

The YAML rule engine cannot say much of what the index knows. A survey of the catalog (92 rules) found:

- `ZoneSelector` selects paths, symbols, external symbols, decorators, and languages, but not node kind, visibility, test role, entrypoint, or `details` keys.
- `LintEdgeKind` covers 17 of the 34 persisted edge kinds; table, route, template, injection, and documentation edges cannot be selected.
- `ast_pattern` has `$VAR` and `$$$` captures but no any-of, not, inside, or has, and ignores symbol selectors, so 35 repository rules come in `-SHORT`/`-QUALIFIED`/`-FS`/`-STD` pairs.
- Every repository rule reports its source as `acdd.yaml:1`.
- Built-in thresholds are constants in code or family-specific config blocks.
- Entrypoint and `dead_tails` SQL reference edge kinds (`routes_to`, `dispatches`, `listens_to`) that no extractor emits.

Non-goals of the engine work: no new rule kinds beyond the selector and combinator extensions, no regex matching inside AST patterns, and no type-aware matching (that needs per-language type facts and belongs after `LS-006`).

## Tasks in this milestone

### task: rule-settings-layer

```yaml
task_ref: rule-settings-layer
target: "Introduce one shared lint settings layer: built-in rule settings declarations (closed id set, category, common enabled/severity/invariant defaults, named options with type, default, and bounds) owned by acdd-core, one settings mapping in .acdd/lint/*.yaml keyed by built-in rule id resolved and validated by one resolver at configuration load, repository rule entries (.acdd/lint and acdd-rule blocks) carrying the same common settings type with the same validation, every built-in evaluator, analyze, the live edit pulse, eval, and the catalog reading resolved values, the catalog showing effective values and override sources in CLI/MCP and human output, documentation rule-reference recognition derived from the built-in declarations, and the complexity, design_depth, disabled_rules, and unused_public_api keys removed with fail-closed migration hints, this repository's lint configuration migrated, and a CHANGELOG migration note"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/lint/
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/analyze/
  - crates/acdd-index/src/db/symbols/search/mod.rs
  - crates/acdd-index/src/docs.rs
  - crates/acdd-spec/src/discovery.rs
  - crates/acdd-spec/src/roadmap/discovery.rs
  - crates/acdd-spec/src/roadmap/graph.rs
  - src/format/lint.rs
  - src/state_bridge/docs_domain/invariants.rs
  - .acdd/lint/
  - tests/
  - docs/reference/
  - docs/architecture/
  - docs/
  - skills/acdd/
  - website/
  - CHANGELOG.md
status: planned
```

- **Wave**: `0` | **Budget**: `~450` net prod LOC (built-in declarations for the existing catalog, the settings resolver and migration hints, the shared common-settings type on repository rule entries, consumers switched from the family blocks, catalog effective values; offset by deleting the family config types and their validation). Owner decisions #1309 and #1312: `settings:` addresses built-in rules only; repository rules keep every setting in their own entry, so no setting has two places. The documentation rule-reference check in `crates/acdd-index/src/docs.rs` recognizes dotted rule ids from the namespaces of the built-in declarations instead of its own prefix list, so references to rules added later (such as `arch.language_hardcode`) are checked (blackboard #1311 G3). The design-depth invariant default becomes the declared default of the common `invariant` setting, read by both catalog and evaluator (blackboard #1147, #1149). Rules that were opt-in by setting a value (`syntax.file_prod_lines_exceeded`, `dead_tails.unused_public_api`) stay opt-in (declared disabled by default); default thresholds and severities do not change.
- **Rearchitect amendment (blackboard #1325, after two review rounds)**. W0 owns these seams and closes them in the next build round (budget unchanged at `~450`):
  - *One common-settings representation.* `CommonSettings` is the one type for `enabled`, `severity`, and `invariant` on every rule. Built-in `settings:` entries and repository rule entries (`.acdd/lint/` and `acdd-rule` blocks) hold it, decode it through one decoder, and check it through one validator. Each source applies its own defaults when resolving: the built-in declaration's defaults, or `enabled: true` and the default severity for a repository rule. The YAML shape of a repository rule entry stays flat, and unknown fields stay rejected. No struct declares its own `enabled`/`severity`/`invariant` fields next to `CommonSettings`.
  - *Edit pulse applies resolved severity.* The clone and reuse-hint advisories in the live edit pulse take their priority from the resolved severity through the same priority policy as syntax and repository-rule findings. With no override they keep their default advisory ordering.
  - *Roadmap and dependency reads never load another checkout's lint configuration.* The one `acdd-spec` checkout adapter reader shared by roadmap, spec dependency, and state dependency resolution reads only specs, state routing, and linked workspaces. It does not load lint configuration. Strict lint loading stays on the current workspace's runtime configuration load and on `acdd validate`. The extra sibling branch in roadmap discovery goes away instead of becoming a second path.
  - *No placeholder provenance.* The catalog reports an override source only when it is known: the lint file for a built-in `settings:` override, and the block path and line for an `acdd-rule` block rule. A `.acdd/lint/` repository rule gets no source (not `acdd.yaml:1`) until `rule-sources-and-emitted-ids` records its declaring file and line. The configuration and MCP reference pages say so.
  - *Documentation.* No reference row names a removed key (for example `design_depth.field_leak_enabled` / `field_leak_guarded_types` in the `mcp-tools.md` built-in table). The configuration reference states the interim eval limitation below.
- **Round-4 remediation amendment (owner decision #1333, closing #1328 and #1329 F1–F3)**. Owners widen strictly to `src/state_bridge/docs_domain/invariants.rs` and `crates/acdd-spec/src/roadmap/graph.rs`, and W0 scope admits those two files plus `crates/acdd-index/src/db/symbols/search/mod.rs`. Budget stays honest at `~450` net prod LOC (deleting the two shims and duplicate helper is roughly net-zero/negative against the `+409` round-3 candidate):
  - *Single core enforced-invariant accessor (#1329 F1).* `acdd-core` owns the single repository-rule enforced-invariant accessor on `ArchRuleSpec`: disabled rules yield none; enabled rules yield their trimmed non-empty explicit invariant or, if absent, their invariant-prefixed rule id. Both the indexed lint enforced-set path (`crates/acdd-index/src/db/lint/`) and the no-DB docs-context fallback (`src/state_bridge/docs_domain/invariants.rs`) delegate to this core owner; the duplicate local helper in `db/lint` and the independent loop in `invariants.rs` are deleted so disabled `.acdd/lint` rules are excluded uniformly on every docs and lint surface.
  - *No `Deref` compatibility shim (#1329 F2).* Delete the `Deref<Target = CommonSettings>` implementation on `ArchRuleSpec` (`INV-NO-DEAD-CODE-SHIMS`) so unresolved raw override fields cannot be read beside resolved accessors. Every reader in `db/lint/`, `src/state_bridge/docs_domain/invariants.rs`, and `crates/acdd-index/src/db/symbols/search/mod.rs` uses explicit `ArchRuleSpec` accessors or `common` directly.
  - *No roadmap loader forwarding shim (#1329 F3).* Delete the pass-through `load_checkout_adapter_for_roadmap` wrapper in `crates/acdd-spec/src/roadmap/discovery.rs` (`INV-NO-DEAD-CODE-SHIMS`). Both `crates/acdd-spec/src/roadmap/discovery.rs` and `crates/acdd-spec/src/roadmap/graph.rs` call `load_ws_adapter` directly, and `graph.rs` collapses its redundant non-current/external checkout branches into one call.
  - *Unrecorded lint-configuration source at the shared rule-source boundary (#1328).* Represent `.acdd/lint/` rules and zones without a fabricated `acdd.yaml:1` location at the shared rule-source boundary in `db/lint/` until `rule-sources-and-emitted-ids` records real file and line positions. Carry that absent location uniformly across catalog entries, architecture and docs lint findings (omit `rule_source` when unrecorded), duplicate-id diagnostics, unmatched-selector validation warnings, and `docs.unused_arch_zone` diagnostics (location-free lint-configuration wording instead of `acdd.yaml`), while keeping recorded `acdd-rule` Markdown locations intact.
- **W0 edge cases (added)**:
  - `enabled: null` or a wrong-typed `severity` in a `settings:` entry, a `.acdd/lint` rule, and an `acdd-rule` block -> one validator rejects it with the same message.
  - `duplicates.exact` set to `severity: error` -> the pulse priority equals that of an error-severity repository rule, both with a verified snapshot and with no DB.
  - A sibling or primary checkout whose `.acdd/lint` still uses a removed key -> `acdd roadmap` resolves the active run's dependency to its real status, with no lint error or warning.
  - A disabled `.acdd/lint` rule -> listed as disabled with no fabricated source.
  - A disabled `.acdd/lint` rule declaring an invariant -> excluded from docs-context enforced invariants on both the indexed DB path and the no-DB fallback path.
  - A `.acdd/lint` rule that emits a lint finding, collides with an `acdd-rule` block id, triggers an unmatched-selector validation warning, or leaves a declared zone unused -> omits `acdd.yaml:1` across JSON and Markdown outputs and uses location-free lint-configuration wording, while recorded `acdd-rule` block diagnostics still report their real `path:line`.
- **Assigned to later tasks, with the interim behavior stated**:
  - Embedded built-in eval fixtures are written for the declared default options. Overriding an option (for example a shallow-module, wide-directory, pass-through, or field-leak threshold, or a cognitive limit at or above the fixed fail score) can make those embedded examples fail in `acdd lint eval`. W0 documents this. `builtin-rule-eval-fixtures` makes the fixtures follow the settings or marks them explicitly inapplicable, and builds them only at the eval seam.
  - `acdd lint eval` without a DB runs no embedded examples. This predates W0 and belongs to `builtin-rule-eval-fixtures`.
  - Exact sources for `.acdd/lint` rules, one list of disabled rules with their sources (instead of `disabled_rules` plus `disabled_sources`), and typed rule-id handles all belong to `rule-sources-and-emitted-ids`.
  - The leftovers recorded in blackboard #1321 A3, #1324 D1–D3, and #1330 E1–E3 belong to `AR-010` (owner decision #1333).

### task: string-test-facts-and-classifier-rules

```yaml
task_ref: string-test-facts-and-classifier-rules
target: "Have each supported language profile declare its string-literal forms independently of its string-test calls, operators, and optional match or switch arm forms, expose one canonical AST string-literal decoder reused by Rust string unquoting and later rules, collect bounded per-callable string-test facts with zero-allocation compiled matching without growing ast/visitor.rs, persist them natively through the typed-facts binary codec and boundary projections, load them once per lint run via LintIndexData with owning-module identity and one shared generated-path predicate, and ship the text-classifier and duplicate-classifier rules in one db/lint heuristics module with settings declarations, catalog entries, fix hints, and failing and non-finding examples in at least two languages proven by acdd lint eval and all-category live lint across Rust, Python, and TypeScript"
contract_revision: 1
depends_on:
  - rule-settings-layer
tags: [default]
scope:
  - crates/acdd-core/src/lint/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/semantic/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/db/lint/
  - .acdd/lint/
  - tests/
  - docs/reference/
  - docs/
  - docs/architecture/
  - crates/acdd-core/AGENTS.md
  - crates/acdd-index/AGENTS.md
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `1` | **Budget**: `~750` net prod LOC (re-sized from `~450` in rearchitect after round-1 review #1340/#1341). Rule ids: `syntax.text_classifier`, `duplicates.classifier_overlap`.
- **Budget re-sizing decision (blackboard #1340, #1341)**: Round-1 arch audit (#1341 A5) verified zero feature scope creep (`+613` net prod LOC with only `~55–65` LOC avoidable bloat) and showed that completing all four layers cleanly without shortcuts — profile `StringLiteralSpec`/`StringTestSpec` + compiled IDs (`~160`), reusable canonical AST literal decoder + zero-alloc extraction inside `CallableMetricsTracker` (`~175`), native `NodeSemanticEntry` + `typed_facts/binary.rs` codecs + boundary projections (`~105`), and `acdd-core` settings + `LintIndexData` single-load + shared generated-path predicate + `heuristics` evaluators + multi-language fail/pass/skip fixtures (`~300`) — honestly requires `~720–750` net prod LOC. Splitting W1 into two tasks mid-run is blocked by `PRE_TASK_ARTIFACT_STALE` (adding a new task after `blueprint_synthesis` recorded its `tasks:` fan-out artifact requires reopening the completed root blueprint gates after W0 delivered); keeping W1 as one vertical slice preserves end-to-end producer-and-consumer proof in one delivery, keeps the existing candidate worktree directly reusable in place, keeps `W2` (`error-text-match-rule`) and `W3` (`language-hardcode-rule`) DAG seams untouched, and stays within the repository's `~600–1,000` prod LOC band for multi-layer AST/codec tasks (`MEM-001` `rule: seam-only-blueprints-and-realistic-budgets`).
- **Rearchitect remediation contract (closing #1337 (1), #1340 F1–F6, #1341 A1–A5)**:
  - *Native typed persistence and single-load lint cache (`ARCH-L2-NO-RAW-NODE-DETAILS-INDEX`, `INV-PERF-TYPED-SIDECAR-FACTS`, #1340 F1, #1341 A1).* Hold bounded per-callable string-test facts (`count` plus bounded test entries) natively on the node's typed semantic sidecar (`NodeSemanticEntry` on `Node.native_semantic`), with zero `json!()` or `serde_json::Value` construction on the extraction hot path and zero edits to `db/schema.rs`, `db/writer/`, or out-of-scope `Node` constructors. Encode and decode natively in `typed_facts/binary.rs` across both untabled and string-tabled paths (bumping the binary local-facts magic and index semantics version so stale caches and indexes invalidate cleanly), and project at storage/JSON boundaries (`NavigationDetails` and `NodeDetailsDto`) under one canonical `NodeDetailKey`. Project in-memory eval fixture nodes in `db/lint/eval.rs` through `NavigationDetails` so live indexing and `acdd lint eval` share the exact same persisted projection. Cache one workspace-wide typed load of production string-test facts per lint run on `LintIndexData` (shared across `Syntax` and `Duplicates`, deserialized directly into `StringTests` without intermediate `serde_json::Value` DOM construction and without duplicate per-rule SQL `LIKE` scans).
  - *Split literal vs string-test profile declarations and one canonical AST literal decoder (`INV-SINGLE-OWNER`, #1340 F2, #1341 A2).* Separate profile string-literal declarations (literal kinds, raw/byte kinds or prefix rules, content/escape/interpolation kinds — usable independently of whether a profile declares string-test calls/operators so `language-hardcode-rule` can reuse them for any profile) from string-test declarations (call forms, comparison operators, and optional match/switch arm string-pattern forms). Expose one crate-visible canonical AST literal decoder driven only by compiled profile literal declarations that decodes regular, raw, byte (UTF-8 validated, rejecting non-UTF-8 byte strings), escaped (standard plus hex/Unicode escapes), and empty literals, returning `None` for non-literals, interpolated templates, and invalid UTF-8 byte strings. Keep classifier admission policy (non-empty, maximum length) inside string-test collection rather than the decoder. Route Rust's `unquote_rust_string` through this same canonical decoder and delete the parallel inline Rust unquoter.
  - *Hot-path extraction and no `ast/visitor.rs` growth (`INV-SPLIT-ALONG-DOMAIN-SEAMS`, #1340 F5, #1341 A3).* Compile validated string-literal and string-test grammar kind and field names into numeric kind/field IDs / bitflags on `CompiledSyntaxGrammar` (no string-kind comparisons or linear slice scans per AST node). Scan comparison, call, and declared arm children in an allocation-free cursor pass (no per-node heap `Vec`/`HashMap`). Encapsulate string-test collection and publication inside `CallableMetricsTracker` so `crates/acdd-index/src/ast/visitor.rs` net line change is `<= 0`.
  - *Single generated-path exclusion owner (`INV-SINGLE-OWNER`, #1340 F4, #1341 A4).* Hoist `is_generated_path` out of `db/lint/design_depth/mod.rs` into `db/lint/types.rs` and share it across design-depth and heuristic rules; generated nodes and generated paths neither emit findings nor participate in overlap pairs.
  - *Classifier-overlap correctness, module identity, scoped pairing, and bounded saturation (#1340 F3, #1341 A4).* Require distinct literal set cardinality at least `min_literal_tests` for `duplicates.classifier_overlap` candidates (never raw test count alone, eliminating `1 of 1 literals shared` false positives from repeated tests of one literal). Identify each callable's owning module from the indexed containment graph (falling back to file path only when no module ancestor exists) so same-file submodules compare as distinct modules while callables in the same module never pair. Preserve probe-vs-workspace semantics under single-file or `--changed` scoped lint (pair in-scope classifiers against all workspace production classifiers so cross-module overlaps with unchanged modules are reported). Bound pair generation deterministically without silently discarding all exact or high-overlap pairs when a shared literal appears in many callables or altering the true intersection ratio. Report each overlapping pair once in deterministic order naming both callables.
  - *Catalog, heuristics layout, and multi-language proof (`INV-HEURISTIC-RULES-PROVEN`, #1337 (1), #1340 F6, #1341).* Extract shared embedded fixture helpers out of `catalog/rules.rs` into `catalog/fixtures.rs` so `catalog/rules.rs` shrinks; derive `ArchRuleKind::Builtin` category in `spec_category` from `RuleDecl::find` instead of prefix matching. Keep heuristic evaluators and constants in one cohesive `db/lint/heuristics/` module without trivial micro-files. Ship both failing and non-finding (`pass`/`skip`) embedded examples in at least two languages per rule (multi-file for cross-module overlap) proven by `acdd lint eval`, and cover AC-01 positives, negatives, and edges across Rust, Python, and TypeScript via all-category live lint in `tests/query_context`. Update `tests/incremental/` for the bumped local-facts magic, `tests/mcp/mode_aware_read.rs`, `docs/architecture/indexing.md`, `docs/reference/languages.md`, `docs/reference/configuration.md`, `docs/reference/mcp-tools.md`, `skills/acdd/`, and `website/`.
- **W1 edge cases**:
  - Python raw string `r"\n"` -> stays two literal characters (`\` and `n`), never unescaped to a newline.
  - Python or Rust byte string with invalid UTF-8 (such as `b"\xff"`) -> decoder returns `None` (never retained as printable escape text); valid UTF-8 Rust `byte_string_literal` / `raw_byte_string_literal` and Python `b"..."` -> decoded to UTF-8 text.
  - Valid hex and Unicode escapes in Rust, Python, and TypeScript literals -> decoded to their character values rather than kept verbatim.
  - Empty string literal (`""`) -> canonical decoder returns `Some("")`; string-test collection excludes empty and over-limit literals while leaving the decoder usable for empty literals.
  - Interpolated template / format string -> decoder returns `None` (not a constant literal).
  - Match/switch arm with a string-literal pattern -> recorded as an equality test when the profile declares the arm form; ignored when undeclared.
  - Operator vs method equality form -> both recorded when declared; undeclared forms and non-literal arguments (parameters or config lookups) -> no fact, no finding.
  - Rust `unquote_rust_string` callers -> preserve exact decoded behavior through the canonical decoder with no duplicate Rust delimiter parser.
  - Callable with more tests than the per-node storage cap -> stored list stays bounded while `count` preserves the exact total reported in findings.
  - Binary `typed_facts` untabled and string-tabled round-trip -> lossless preservation of `count`, `form`, and decoded `literal`; pre-upgrade cached index/local-facts blob -> invalidated cleanly via the bumped binary magic and semantics version.
  - Callable testing the same literal `min_literal_tests` or more times (distinct set cardinality `< min_literal_tests`) -> reported by `syntax.text_classifier` (true count), excluded from `duplicates.classifier_overlap` (no `(1 of 1 literals shared)` false positive).
  - Callable with a single literal test, a test-code callable, or a classifier reading configuration/parameters -> no finding from either rule.
  - Callable in a generated file path (such as `app/generated_pb2.py`) or marked `generated` -> excluded from both rules and never participates in overlap pairs.
  - Two callables in distinct inline Rust submodules (`mod a` and `mod b`) inside one `src/lib.rs` -> treated as distinct modules and reported when overlap meets the threshold; two callables in the same module -> not reported.
  - Scoped lint targeting one file or `--changed` -> still reports cross-module overlap against an unchanged module in the workspace.
  - More than 32 callables in distinct modules sharing an identical multi-literal set (popular literal bucket saturation) -> bounded pair generation still reports exact/high-overlap findings rather than dropping the entire bucket to zero overlaps.
  - `acdd lint --categories all` running both `Syntax` and `Duplicates` -> loads string-test facts once via `LintIndexData` (zero duplicate scans) and reports `duplicates.classifier_overlap` under `Duplicates` in catalog and live output.
  - Embedded `acdd lint eval` fixtures -> each rule has both failing and non-finding (`pass`/`skip`) examples in at least two languages.
  - Settings overrides (`enabled: false`, `min_literal_tests`, `min_overlap_percent`) -> apply identically across live lint, `acdd lint eval`, and catalog effective values; language without declarations -> no facts, no findings, no errors.

### task: error-text-match-rule

```yaml
task_ref: error-text-match-rule
target: "Have each supported language profile declare its error-to-text conversions and error-binding forms, mark string-test facts whose receiver is error text rendered from an error binding, and ship the error-text-match rule in the built-in rule pack with catalog entry, fix hint, and pass/fail examples in at least two languages proven by acdd lint eval"
contract_revision: 1
depends_on:
  - string-test-facts-and-classifier-rules
tags: [default]
scope:
  - crates/acdd-core/src/lint/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/typed_facts/
  - crates/acdd-index/src/db/lint/
  - tests/
  - docs/reference/
  - docs/
  - website/
status: planned
```

- **Wave**: `2` | **Budget**: `~280` net prod LOC. Split from the string-test task to keep both budgets honest (blackboard #1308). Extends the typed string-test fact on `NodeSemanticEntry`, its `typed_facts` binary codec, and the `heuristics` module and single-load cache from `string-test-facts-and-classifier-rules`. Rule id: `syntax.error_text_match`.

### task: language-hardcode-rule

```yaml
task_ref: language-hardcode-rule
target: "Add a language-hardcode rule, configured through a declared-zone option in the settings layer, that reports string literals in those zones equal to a loaded grammar node kind, keyword, language id, or profile-declared syntax token, with catalog entry, fix hint, and pass/fail examples; configure the shared indexer modules as its zones in this repository and record the per-rule baseline of all four heuristic rules in the receipt"
contract_revision: 1
depends_on:
  - error-text-match-rule
tags: [default]
scope:
  - crates/acdd-core/src/lint/
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/db/lint/
  - .acdd/lint/
  - tests/
  - docs/reference/
  - docs/
  - docs/architecture/
  - website/
status: planned
```

- **Wave**: `3` | **Budget**: `~350` net prod LOC. The zone set is a rule option, not a zone schema change, so zone declarations and their consumers are unchanged. String literals are found and decoded through the profile string-literal declarations and canonical AST literal decoder that `string-test-facts-and-classifier-rules` introduces (usable independently of string-test declarations). Rule id: `arch.language_hardcode`.

### task: selector-facts-and-edge-kinds

```yaml
task_ref: selector-facts-and-edge-kinds
target: "Give edge kinds, edge confidences, node kinds, test roles, and entrypoint categories one closed fact vocabulary owned by acdd-core contracts and used directly by the index producers, models, and lint selectors (the index names are the core types, defined there or re-exported from there; the LintEdgeKind and LintEdgeConfidence mirrors and any parity test are deleted), extend rule selectors with node kind, visibility, test role, and entrypoint category predicates validated by the selector validation owner, expose all persisted edge kinds to rules, and name edge kinds in lint queries through the edge-kind type"
contract_revision: 1
depends_on:
  - language-hardcode-rule
tags: [default]
scope:
  - crates/acdd-core/src/contracts/
  - crates/acdd-core/src/lib.rs
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/lint/
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/writer/entrypoints.rs
  - crates/acdd-index/src/db/reader/search.rs
  - crates/acdd-index/src/db/symbols/
  - .acdd/lint/
  - tests/
  - docs/reference/
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `4` | **Budget**: `~430` net prod LOC (blackboard #1307 F1; re-measured after moving details keys to their own task, #1311 G2; +50 for owner decision D-4, blackboard #1318: the wire-name vocabulary moves out of `crates/acdd-index/src/models/tags.rs` into one `acdd-core` contracts owner, which nets near zero, and deleting the core mirror and its parity check offsets most of the re-pathed index imports). Owner decision D-4 (2026-12-12, blackboard #1318) replaces the earlier "core mirror plus index parity test" plan: there is one vocabulary owner and no mirror, so no parity test is needed. Index-only tags that rules never select (coverage status, reference kind, language id) stay in the index. If re-pathing the index consumers pushes the honest estimate past `~450`, split the edge/node-kind move into its own task before the selector predicates and say so on the blackboard. Lint queries name edge kinds through the edge-kind type instead of string literals (the `contains` literal in the homonym query, blackboard #1231). The host `test_case` literal in `src/state_bridge/code_domain/context.rs` is outside this milestone's owners; `AR-008` adopts the core test-role vocabulary there.

### task: details-key-selector

```yaml
task_ref: details-key-selector
target: "Give persisted details keys one closed vocabulary in the acdd-core fact vocabulary owner that selector-facts-and-edge-kinds introduces, make the index NodeDetailKey names come from that owner (defined there or re-exported, with no second list and no parity test), and add a details-key selector predicate that the selector validation owner checks, so acdd validate, .acdd/lint loading, and acdd-rule block parsing fail closed on an unknown key listing the valid keys"
contract_revision: 1
depends_on:
  - selector-facts-and-edge-kinds
tags: [default]
scope:
  - crates/acdd-core/src/contracts/
  - crates/acdd-core/src/lint/
  - crates/acdd-index/src/models/
  - crates/acdd-index/src/db/lint/
  - .acdd/lint/
  - tests/
  - docs/reference/
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `5` | **Budget**: `~200` net prod LOC (split from `selector-facts-and-edge-kinds`, blackboard #1311 G2; +20 for re-pathing the key names under owner decision D-4, blackboard #1318). The details-key names move to the `acdd-core` fact vocabulary owner; the index keeps its typed decoding of each key's value in `crates/acdd-index/src/models/details.rs`, and existing `NodeDetailKey` call sites keep compiling against the shared names instead of a mirrored list. `AR-010` removes only leftovers of this move.

### task: rule-sources-and-emitted-ids

```yaml
task_ref: rule-sources-and-emitted-ids
target: "Record each repository rule's declaring file and exact start line (and zone key start lines) for .acdd/lint/*.yaml and acdd-rule blocks in block and flow layouts through one position owner in crates/acdd-core/src/lint/positions.rs reading the unsafe-libyaml event stream (same parser serde_yaml uses, confined unsafe with RAII cleanup; serde_yaml keeps deserialising; SingleRule keeps fence_line + 1; enclosing-key fallback only when an entry has no own event; docs.rs keeps only Markdown fence discovery), make emitted duplicates.* and docs.* rule ids come from the built-in declarations the catalog lists, and remove the dead routes_to, dispatches, and listens_to edge kinds from entrypoint and dead_tails queries"
contract_revision: 1
depends_on:
  - details-key-selector
tags: [default]
scope:
  - Cargo.toml
  - crates/acdd-core/Cargo.toml
  - Cargo.lock
  - crates/acdd-core/src/config/
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/lint/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/db/writer/entrypoints.rs
  - crates/acdd-index/src/docs.rs
  - tests/
  - docs/reference/
  - website/
status: planned
```

- **Wave**: `6` | **Budget**: `540` net prod LOC (kept per blackboard #1472; originally `~300` + 50 per #1307 F2 / #1311 G4). Today config rules report `acdd.yaml:1` and block rules report the enclosing section heading; both report the rule entry's start line after this task. The position owner lives in `crates/acdd-core/src/lint/positions.rs` rather than in the index so that `AR-010` moves it with the lint contracts into `acdd-lint` (blackboard #1318).
- **Owner decision 2026-12-13 (blackboard #1476, approving option 1A from #1475; supersedes the hand-written scanner contract of #1455/#1467)**:
  - *Protected-path authorization (exactly two lines, zero `Cargo.lock` diff)*: `Cargo.toml` (`[workspace.dependencies]` adds `unsafe-libyaml = "0.2"`) and `crates/acdd-core/Cargo.toml` (`[dependencies]` adds `unsafe-libyaml = { workspace = true }`). `unsafe-libyaml 0.2.11` is already present in `Cargo.lock` via `serde_yaml`; no `Cargo.lock` change is permitted.
  - *Mechanism*: Replace the hand-written line scanner in `crates/acdd-core/src/lint/positions.rs` with positions read from the `unsafe-libyaml` event stream (same parser `serde_yaml` uses; `serde_yaml` keeps deserialising). Confine all `unsafe` to `crates/acdd-core/src/lint/positions.rs` with RAII cleanup (`Drop` releasing parser and event handles).
  - *Position contract*: Exact 1-based start line (`base_line + event.start_mark.line`) for every rule entry and zone key across both block and flow layouts (including single/multi-line flow, next-line flow, root flow, quoted and escaped keys, and aliases; dash-alone block items report the rule mapping's start line from `YAML_MAPPING_START_EVENT.start_mark.line`). `SingleRule` (single root mapping in `acdd-rule`, with or without `id`) keeps `base_line` (`fence_line + 1`). Enclosing-key (`rules:`/`zones:`) or `base_line` fallback applies only when an entry has no own event in the stream (e.g. merge key `<<: *base`). `None` / `RuleSource::LINT_CONFIG` applies only to programmatic configs without recorded sources.
- **Folded from rule-settings-layer reviews (blackboard #1321 A2, #1324 D4, #1325)**:
  - A `.acdd/lint` rule's declaring file and line also appear as the source of its explicit disable. The catalog lists disabled rules once, as `{id, source}` entries, replacing the parallel `disabled_rules` and `disabled_sources` fields. CLI, MCP, and human output change together.
  - Emitted built-in rule ids are named through typed handles to the built-in declarations (a declaration constant or a closed id type), never through string literals or ids built by formatting. This covers index `RULE_*` literals and ids such as the pulse's `duplicates.<match type>`. A misspelled id is then a compile error, and the settings lookups by string id and option name that panic on unknown input disappear.
  - The declaration's rule kind becomes a closed enum instead of a string compared against `ArchRuleKind`.

### task: ast-pattern-combinators-and-rule-merge

```yaml
task_ref: ast-pattern-combinators-and-rule-merge
target: "Add any-of, not, inside, and has combinators and symbol-scoped selection to ast_pattern rules, and merge the paired repository rules whose path scope, severity, and invariant are identical (the -SHORT/-QUALIFIED/-FS/-STD/-INNER/-EXPECT pairs in .acdd/lint/ and docs acdd-rule blocks, and ARCH-SCOPED-TEMPDIR-SINGLE-OWNER with its -QUALIFIED sibling) into single rules with their examples proven by acdd lint eval, keeping rules with differing path scopes separate"
contract_revision: 1
depends_on:
  - rule-sources-and-emitted-ids
tags: [default]
scope:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/lint/
  - crates/acdd-index/src/ast/search.rs
  - crates/acdd-index/src/db/lint/
  - .acdd/lint/
  - docs/
  - tests/
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `7` | **Budget**: `~300` net prod LOC (merging the paired rules shrinks `.acdd/lint/rules.yaml`). Owner decision #1309 Q2 and blackboard #1307 F3: only rules with identical path scope, severity, and invariant merge; `ARCH-TEMPDIR-SINGLE-OWNER` (one exclusion) stays separate from the `ARCH-SCOPED-TEMPDIR-SINGLE-OWNER` pair (nine production-owner exclusions, merged into one rule with one exclusion list, blackboard #1241); the `ARCH-NO-HARDCODED-LANG-*` family stays separate at error until `LS-006`.

### task: builtin-rule-eval-fixtures

```yaml
task_ref: builtin-rule-eval-fixtures
target: "Give every built-in lint rule declared in the settings layer exactly one evaluator in one registry of built-in evaluators, so acdd lint eval runs repository-declared multi-file examples for it on the in-memory fixture index with the resolved settings; replace the cognitive-complexity and design-depth rule-id special cases in eval and the built-in evaluator dispatch with that registry, and add eval examples for the rules LS-005 refined (intra_crate_type_homonym, shallow_module)"
contract_revision: 1
depends_on:
  - ast-pattern-combinators-and-rule-merge
tags: [default]
scope:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-core/src/lint/
  - crates/acdd-core/src/config/
  - crates/acdd-index/src/db/lint/
  - crates/acdd-index/src/models/details.rs
  - src/format/lint.rs
  - .acdd/lint/
  - docs/
  - tests/
  - skills/acdd/
  - website/
status: planned
```

- **Wave**: `8` | **Budget**: `~400` net prod LOC (evaluator registry keyed by the built-in declarations, eval dispatch, example validation; +50 for settings-aware embedded fixtures, blackboard #1325).
- **Folded from rule-settings-layer reviews (blackboard #1321 A1, #1324 D5, #1317 (3), #1325)**:
  - *One place applies common settings.* Registry dispatch applies each built-in rule's resolved `enabled`, `severity`, and `invariant` once. Evaluators emit only rule-specific escalation, such as the file-length ratchet error. The post-pass that re-applies settings after evaluation (`apply_builtin_settings`, which compares against the declared default severity) is deleted. Disabled rules are not evaluated at all; today their findings are computed and then dropped. Findings carry their declared default invariant, matching the catalog. This includes `dead_tails` and `duplicates` findings, and the hardcoded invariant in the weakened-assertion evaluator becomes its declared default.
  - *Embedded fixtures follow the settings.* Embedded examples are built from the resolved settings, or are reported explicitly as not applicable to the configured settings. Either way, an accepted option value never turns an embedded example into a false eval failure. Fixtures are built only at the eval seam. Rule loading, the catalog, enforced-invariant lookup, and other metadata consumers build no fixtures. Edge case: accepted boundary values such as cognitive limit `999` with ceiling `1000`, `guarded_types: [Invoice]`, `max_entries` `17`, or `min_external_fns` `9` -> eval still gives meaningful pass/fail results.
  - *Same embedded examples with or without a DB.* Without a DB, `acdd lint eval` runs the same enabled embedded examples that `--list-rules` lists. Only indexed `acdd-rule` block rules need the DB. Owner decision 2026-12-11 (`LS-005` wave 4, blackboard #1231, #1233): `LS-005` proves its refined `intra_crate_type_homonym` and `shallow_module` rules with real-index test matrices because `acdd lint eval` cannot run built-in rules other than cognitive complexity; this task adds that capability and the eval examples for both rules (also #1227, #1230). A fixture path that fails normalization fails validation instead of being scored under its raw spelling (blackboard #1241).
