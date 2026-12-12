---
id: LS-006-language-facts-layer-and-tier2-parity
title: "Language facts layer, syntax-free shared code, and tier-2 language parity"
doc_type: contract
status: planned
depends_on:
  - LS-005-field-leak-fidelity-and-design-depth-remediation
  - AR-008-canonical-file-roles-and-shared-classifiers
  - LN-005-rule-engine-and-heuristic-detection-rules
  - AR-010-lint-crate-and-subsystem-registry
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - src/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/reference/
  - docs/adr/
  - crates/acdd-index/AGENTS.md
  - src/AGENTS.md
  - docs/milestones/LS-006-language-facts-layer-and-tier2-parity.md
  - ROADMAP.md
  - CHANGELOG.md
  - website/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Code outside `crates/acdd-index/src/languages/<lang>/` and the per-language linkers (`linker/{rust,python,typescript,javascript,vue,html}/`) contains no programming-language syntax tokens, grammar node-kind literals, language-name comparisons, keyword or reserved-word tables, or method-name semantics; that knowledge comes from `LanguageProfile` / `ProfileLinker` facts and hooks, and the `LN-005` heuristic rules enforce it on the shared zones with zero findings.'
  - 'INV-FACTS-AT-EXTRACTION: Lints, the linker, the writer, and host bridges consume structured facts produced by the extractors (call sites, signatures and return types, type references, receivers, attribute roles, binding sites) and never re-parse signature, attribute, type, or source text to recover them.'
  - 'INV-RULES-SEE-EVERY-SUPPORTED-LANGUAGE: Every language listed as supported in `docs/reference/languages.md` either supplies the facts a built-in rule needs (params, return type, explicit visibility, test role, decorators or annotations, imports resolved against its manifests) or is listed in that rule''s catalog entry as unsupported; no rule silently treats missing facts as a default.'
acceptance_criteria:
  - 'AC-01: GIVEN Rust, Python, and TypeScript fixtures with multi-line calls, keyword arguments, nested generics and comparisons inside arguments, closures, lifetimes and char literals, and a Go/Kotlin signature with a trailing return type, WHEN the index is built and `pass_through`, `test_only_param`, and return-type consumers run, THEN argument counts, keyword names, and return types come from call-site and signature facts, no source file is re-read for them, and one unparsable call site no longer drops a whole callable from the check.'
  - 'AC-02: GIVEN type annotations and reference paths in Rust (`&mut Foo<T>`, `crate::a::B`, `::root`), Python (`list[Foo]`, `pkg.mod.Cls`), and TypeScript (`Promise<Foo>`, namespaced paths), WHEN the linker, `arch` rules, `field_leak`, `duplicates` provenance, `dead_tails`, `unused_public_api`, and host seam resolution compare type and path names, THEN they use profile-normalised type references and path segments, the five divergent type-name cleaners and the shared `::`-splitting sites are removed, and Python/TypeScript qualified names match as reliably as Rust ones.'
  - 'AC-03: GIVEN receivers not named `self`/`this`, test-only attributes and decorators, wire-schema derives and decorators, MCP tool attributes, skipped tests and assertion calls in each supported language, WHEN member access, test-scope detection, wire-schema checks, `weakened_assertions`, fingerprints, and AST search keyword handling run, THEN they read receiver facts, profile-computed attribute roles, and profile-declared keyword, skip-marker, assertion, and comment sets, and no shared module parses attribute or decorator text.'
  - 'AC-04: GIVEN the shared `ast/` scope, binding, fingerprint, route, and visitor tables and the per-language branches in the visitor, delta frontiers, writer, and `arch` rules, WHEN they are moved behind profile capabilities, THEN adding a grammar needs no edit in shared modules, `INV-SHARED-CODE-LANGUAGE-FREE` holds with zero `LN-005` findings on the shared zones, and indexing output for the existing fixture corpora is unchanged except for the corrected cases listed in the receipts.'
  - 'AC-05: GIVEN Go, Java, C#, Kotlin, PHP, and Ruby fixtures with public and private callables, parameters, return types, annotations or attributes, and test functions in each language''s conventional layout, WHEN the index is built, THEN params, return types, explicit visibility, decorators or annotations, and test roles are persisted for each, `pass_through`, `test_only_param`, and `dead_tails` report on them as they do for Rust, Python, and TypeScript, and a private unreachable callable is reported as `unreachable`.'
  - 'AC-06: GIVEN TypeScript classes and methods with decorators, WHEN `decorators:` selectors and decorator-based exemptions run, THEN they see the decorators, as they already do for Python and Rust.'
  - 'AC-07: GIVEN imports in each supported language that resolve to no workspace symbol and name no dependency declared in the nearest manifest, and calls whose target resolves nowhere, WHEN `acdd lint` runs, THEN an unresolved-import finding names the import and the manifest it was checked against, a standard-library import reports nothing, and a new callable whose callee set strongly overlaps an existing owner''s is reported as a parallel helper with both symbols named.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
  - agent-instructions
---

# LS-006: Language facts layer, syntax-free shared code, and tier-2 language parity

The language profiles already parse the AST, but shared code then re-parses text and guesses syntax. A read-only survey of `dev` after `LS-005` wave 2 found these families outside `languages/<lang>/` and the per-language linkers:

| Family | Examples | What breaks |
|---|---|---|
| Call arguments | `db/lint/design_depth/universal.rs` `scan_paren_args`, `find_call_open_paren`, `parse_call_args_on_line` | lifetimes and char literals open fake strings; `a < b` breaks bracket depth; multi-line calls return nothing; `kw=value` is a Python-only rule |
| Return types | `db/writer/ingest.rs` `signature_return_annotation` (`->`, `:` for TS/JS only, ` where `) | Go/Java/Kotlin/C# return types are never found, although `SymbolMetadata.return_type` exists |
| Type names and generics | `linker/model/types.rs` (`strip_trailing_generics`, `strip_rust_references` applied to every language, `receiver_type_name`), `db/lint/arch.rs` `clean_type_head`, `design_depth` `split('<')`, `duplicates/provenance.rs` (Rust std roots and prelude traits), `typed_facts/bundle.rs`, `value_flow_core.rs` `clean_type_name` | five cleaners with different results; Python/TS dotted names never match `arch` rules |
| Paths and separators | `::` splitting in `dead_tails`, `unused_public_api` (effectively Rust-only), `semantic_context`, `value_flow`, `resolution`, `framework`, `symbols/inspect.rs`, `acdd-core` `parse_deferred_seams`, host `seam.rs` (module root files hardcoded for Rust/Python/JS) | Rust and C++ `::` collide; Go/Java module roots are missing |
| Receivers | `ast/relations.rs` `member_access` (`self.`/`this.`/`cls.` prefixes), `implicit_fields`, `member_segments`; type-reference skip lists; `fingerprints.rs` identifier lists | receivers not named `self`/`this` are missed although `receiver_name` exists |
| Attributes and test markers | `models/details.rs` (`#[cfg(test)]` evaluator, `#[derive(`/`#[serde(`/`#[clap(`, `#[tool`), `weakened_assertions.rs` (skip markers, assertion lists, comment prefixes), `.tests.` qualname checks | Rust-only semantics for test scope and wire schemas; Java/Kotlin/C#/Ruby assertions unknown |
| Node kinds and language branches | `ast/syntax.rs`, `ast/fingerprints.rs` (76 kind literals), `ast/visitor.rs` (about 20 language-id branches), `ast/mod.rs`, `ast/parse.rs`, `pipeline/delta_frontiers.rs` (about 12 sites), `arch.rs` `is_public_by_language_default`, Rust-only `TypeExpr` variants matched in shared linker code | every new grammar needs edits in shared modules |
| Method-name semantics | `linker/value_flow/evaluate.rs` `collection_callback` (Rust and JS names in one list), `map_or`/`then` fallbacks | a Python or Kotlin method with the same name is mistyped |

Existing facts to extend instead of re-deriving: `SymbolMetadata` (`params`, `param_types`, `return_type`, `receiver_name`, `receiver_type`, `decorators`, `is_public`), `CallableSignature`, `CallSiteEvidence` (today only up to four string literals), `NodeDetailFlags`, and the `LanguageProfile` / `ProfileLinker` hooks (`test_role`, `entrypoint_role`, `classification_for_path`, `normalize_import`, `callback_receiver`, `script_receiver_syntax`, …). `LS-005` task `binding-aware-mutation-and-value-flow` already moves writable-place, projection, and binding-site facts into the profiles; this milestone covers the rest.

Once shared code reads profile facts, the same layer extends to the other supported languages. Only Rust, Python, and TypeScript supply the facts most built-in rules need. Go, Java, C#, Kotlin, PHP, and Ruby run on the generic grammar engine and lack params, return types, explicit visibility, test roles, and decorators. As a result `pass_through`, `field_leak`, and `test_only_param` report nothing for them, and because a missing `is_public` counts as public for those languages, `dead_tails` roots every declaration and is effectively blind. TypeScript decorators become reference edges but never reach `metadata.decorators`, so `decorators:` selectors miss them. The same facts unlock two rules that catch common agent mistakes in every language: imports that resolve to nothing and are not declared in the manifest (hallucinated packages and APIs), and parallel helpers whose callee set duplicates an existing owner.

Non-goals: no new languages, no declarative `.scm` extraction engine (see the [declarative queries study](../plans/declarative-tree-sitter-queries-study.md); this milestone makes the profile the single owner that such an engine could later back), no CLI/MCP surface change, and no value-flow or mutation extraction for the tier-2 languages (those stay Rust, Python, and TypeScript, listed as unsupported in the affected catalog entries). Corrected lint results are recorded in `CHANGELOG.md`.

## Tasks in this milestone

### task: call-site-and-signature-facts

```yaml
task_ref: call-site-and-signature-facts
target: "Extend call-site evidence with argument count, keyword names, and exact call position, read return types only from typed signature facts, move pass_through, test_only_param, and the writer onto those facts, and delete scan_paren_args, find_call_open_paren, parse_call_args_on_line, and the signature-text return-type scanner"
contract_revision: 1
depends_on: []
tags: [default]
scope:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/semantic/
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/db/writer/
  - crates/acdd-index/src/db/lint/design_depth/
  - .acdd/lint/
  - tests/languages/
  - tests/linker/
  - tests/query_context/
  - docs/architecture/indexing.md
  - docs/adr/
  - crates/acdd-index/AGENTS.md
status: planned
```

- **Wave**: `0` | **Budget**: `~450` net prod LOC. Record the language facts layer in an ADR in this task. The `details.params` fact keeps one slot per formal parameter named by its own pattern: a JavaScript default-valued destructuring parameter (`{ a } = defaults`) is named by its pattern, not its default value, and a Rust `ref mut x` slot keeps its full pattern; a per-language row in an existing profile matrix asserts `params` (blackboard #1159, #1163, #1164).

### task: type-and-path-facts

```yaml
task_ref: type-and-path-facts
target: "Have each profile emit normalised type references (base name, path segments, generic arguments, reference and mutability flags) and reference-path segments with its own separator, relative-root, module-root-file, and standard-trait rules, replace the five type-name cleaners and the shared separator-splitting sites in the linker, lints, acdd-core deferred seams, and host seam resolution with those facts, and move the Rust-only unused_public_api logic behind profile facts or make it generic through import facts"
contract_revision: 1
depends_on:
  - call-site-and-signature-facts
tags: [default]
scope:
  - crates/acdd-core/src/lint.rs
  - crates/acdd-index/src/
  - src/state_bridge/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/reference/
  - crates/acdd-index/AGENTS.md
status: planned
```

- **Wave**: `1` | **Budget**: `~500` net prod LOC. User-facing selector spelling (`a::b` accepted as `a.b`) stays a UI convention owned by the `AR-008` selector matcher. The `LS-005` binding-aware `Mutates` gaps that need these type facts are delivered by `typed-mutation-binding-gaps`. Profile path facts replace the Rust `path_without_generics` text rebuild, which allocates for every scoped identifier (blackboard #1193), and the `TypeTarget` collection and sequence helpers move beside their only consumer in type resolution (blackboard #1198). Rust restricted visibility (`pub(in path)`, `pub(super)`) resolves against the same module path the requester gets, for inline modules and out-of-line module files alike (`src/x.rs`, `src/x/mod.rs`, `src/x/y.rs`), so a legal write from `src/x/y.rs` to a `pub(in crate::x)` field is not dropped as `src.lib.x` versus `src.x.y` (LS-005 wave 6, blackboard #1272, #1274).

### task: receiver-attribute-and-marker-facts

```yaml
task_ref: receiver-attribute-and-marker-facts
target: "Replace receiver-prefix matching with receiver facts, have profiles compute attribute and decorator roles (test scope, wire schema, tool entrypoint) into node detail flags, and have profiles declare keyword, reserved-word, test-skip-marker, assertion-call, comment-prefix, generated-file, and collection-callback sets consumed by relations, fingerprints, AST search, weakened_assertions, the AR-008 file-role defaults, and value-flow evaluation; delete the attribute-text parsers and mixed-language lists in shared code"
contract_revision: 1
depends_on:
  - type-and-path-facts
tags: [default]
scope:
  - crates/acdd-core/src/
  - crates/acdd-index/src/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/reference/
  - crates/acdd-index/AGENTS.md
status: planned
```

- **Wave**: `2` | **Budget**: `~450` net prod LOC. Rust value-flow signature and parameter collection detect typed receivers (`self: Box<Self>`) through the same receiver fact as the params extractor (blackboard #1163); the Python receiver index names what it holds (declared or assigned members) (blackboard #1198); and place resolution skips profile-declared comment trivia when it unwraps transparent nodes, so `(/* c */ reference)` keeps its write (blackboard #1219). Also filter `!c.is_extra()` in `crates/acdd-index/src/ast/literals.rs` (`StringRole::DocAttribute`) so a leading comment inside an attribute does not bypass doc-attribute skipping (LN-005 blackboard #1410). Replace the remaining signature-prefix visibility checks outside the Rust profile with the persisted `is_public` and `restricted_visibility` facts: `db/lint/duplicates/mod.rs` and the host context-ranking export heuristic in `src/state_bridge/code_domain/context.rs` (LS-005 wave 6, blackboard #1270).

### task: profile-owned-grammar-tables

```yaml
task_ref: profile-owned-grammar-tables
target: "Move the grammar node-kind tables of ast/syntax, fingerprints, visitor, relations, mod, and parse and the language-id branches in the visitor, delta frontiers, writer, and arch rules behind profile capabilities, decide per Rust-only TypeExpr variant whether it becomes a language-neutral node or a profile extension payload, and turn on the LN-005 language-hardcode rule for the shared zones with zero findings"
contract_revision: 1
depends_on:
  - receiver-attribute-and-marker-facts
tags: [default]
scope:
  - crates/acdd-index/src/
  - .acdd/lint/
  - tests/
  - docs/architecture/
  - docs/adr/
  - docs/reference/languages.md
  - crates/acdd-index/AGENTS.md
status: planned
```

- **Wave**: `3` | **Budget**: `~500` net prod LOC, mostly moved code. Split into a follow-up task rather than exceeding the budget; any touched file above 1000 lines must end smaller. Fold the crate-private profile-id switches (`languages::mutation_shape` and `ProfileLinker::linker`) into one id-to-owner table (blackboard #1198) and promote `languages/mod.rs::emits_visibility` to a `LanguageProfile` trait method or profile metadata (LN-005 blackboard #1421); derive `callable_scope_kind` from per-spec scope data so a callable kind is declared once, keep pattern wrappers and expression wrappers in separate profile lists, and make the routing test assert each vocabulary kind exists in its own profile's grammar (blackboard #1212); move the per-language profile modules into a profiles subdirectory (with the build-script digest scan following them) so `crates/acdd-index/src/languages` passes `wide_directory` and its owner-accepted `allow.yaml` entry is removed (blackboard #1182, owner decision #1171). When turning on `arch.language_hardcode` for the shared zones, validate usage context for precision without weakening exact-value equality or using `allow.yaml` to suppress mixed JSON/data-key hits (LN-005 blackboard #1399), and consider adding `crates/acdd-index/src/languages/support/**` to `shared_indexer` in `.acdd/lint/zones.yaml` when remediating shared support helpers (LN-005 blackboard #1402). In `ast/string_literal.rs`, expand exotic escapes (Python `\N{NAME}`, implicit adjacent string concat, JS/TS legacy octal/`\0<digit>`, CRLF continuations) only if live `arch.language_hardcode` hits a concrete defect (LN-005 blackboard #1365), and cover parenthesized or computed `String.raw` tag spellings in fixtures or boundary docs (LN-005 blackboard #1409). In the string-test extractor, short-circuit `StringTestCollector::receive` in `ast/string_test_facts.rs` before `error_text::rendered_name` on rejected literals, decide whether grouped conversion callees in `ast/error_text.rs` (e.g., `(String)((err))`, `((err.toString))()`) are admitted with fixtures, and retain the `arm_subject.is_none() || arm.is_some()` check in `languages/types/grammar.rs` (LN-005 blackboard #1388, #1390).

### task: typed-mutation-binding-gaps

```yaml
task_ref: typed-mutation-binding-gaps
target: "Use the profile type and receiver facts to close the Mutates gaps LS-005 deferred: Rust mutable payload and iterator bindings (Some(mut row)) and stores through typed Option::as_mut and HashMap::get_mut results reach the destination field, typed closure parameters that restate the outer parameter type link to it, user types that mimic the Entry API with &self stay quiet, a captured alias written inside an inner callable that shadows the origin root is attributed without misattribution, TypeScript class static blocks own the writes inside them, and the owned-copy no-leak guarantee holds at extraction instead of relying on the linker leaving copies untyped"
contract_revision: 1
depends_on:
  - profile-owned-grammar-tables
tags: [default]
scope:
  - crates/acdd-index/src/ast/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - tests/languages/
  - tests/linker/
  - tests/query_context/
  - docs/architecture/indexing.md
status: planned
```

- **Wave**: `4` | **Budget**: `~300` net prod LOC. Each gap gets a persisted `Mutates` row in the existing extractor and persisted matrices with a mutation check (blackboard #1209 and owner decision #1213; #1185, #1189 and its deferrals d1 and d2 from #1188; #1193 e7; #1210).

### task: tier2-signature-and-visibility-facts

```yaml
task_ref: tier2-signature-and-visibility-facts
target: "Emit params, return types, explicit visibility, annotations or attributes as decorators, and test roles for Go, Java, C#, Kotlin, PHP, and Ruby through their profiles, put TypeScript decorators into decorator metadata, and list each built-in rule's unsupported languages in its catalog entry"
contract_revision: 1
depends_on:
  - typed-mutation-binding-gaps
tags: [default]
scope:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/db/lint/catalog/
  - tests/languages/
  - tests/query_context/
  - docs/reference/languages.md
  - docs/reference/
  - website/
status: planned
```

- **Wave**: `5` | **Budget**: `~500` net prod LOC. Split per language family if the honest estimate exceeds the budget. Keep Tier-2 profiles focused on core structural facts (params, return types, visibility, decorators, test roles) and do not duplicate optional `LN-005` heuristic string-form/error-text boilerplate across Tier-2 languages unless a rule explicitly requires it.

### task: unresolved-import-and-parallel-helper-rules

```yaml
task_ref: unresolved-import-and-parallel-helper-rules
target: "Add the unresolved-import rule (imports resolving to no workspace symbol and naming no dependency of the nearest manifest, standard libraries excluded through profile facts) and the parallel-helper rule (new callables whose callee set strongly overlaps an existing owner), with catalog entries, fix hints, and pass/fail examples in at least two languages"
contract_revision: 1
depends_on:
  - tier2-signature-and-visibility-facts
tags: [default]
scope:
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/db/lint/
  - .acdd/lint/
  - tests/
  - docs/reference/
status: planned
```

- **Wave**: `6` | **Budget**: `~400` net prod LOC.
